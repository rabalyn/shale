// The script the extension injects into the page for ONE click (CLIP-017). It defines `shaleCapture`, which
// walks the live DOM and returns the clip's HTML made only of the allowlist (CLIP-024 to CLIP-029, CLIP-031,
// CLIP-033) and the images that the page itself lets this script read (CLIP-041). It reads no cookie, no
// storage, no header and no network response of the page (CLIP-028) and sends nothing anywhere: the background
// script gets the result and decides what is sent.
//
// What is emitted is decided by construction: an element is written only when it is on the allowlist, and
// form controls and editable content are never entered at all (CLIP-027), so there is no list of "secret"
// names to get wrong.
(() => {
  "use strict";

  const LIMITS = { image: 10 * 1024 * 1024, clip: 40 * 1024 * 1024, images: 200, fetchMs: 10000, articleElements: 60000 };

  // CLIP-027: never written and never entered; what is typed into them never leaves the browser
  const FORBIDDEN = new Set(["input", "textarea", "select", "option", "optgroup", "button", "datalist", "output"]);
  // CLIP-028: dropped with everything inside them (<head> is never walked; the title is read apart)
  const DROPPED = new Set(["script", "style", "noscript", "template", "iframe", "frame", "frameset", "object", "embed", "svg", "canvas", "head"]);
  // content of these is not captured and the clip says so (CLIP-031)
  const SKIPPED_CONTENT = new Set(["iframe", "frame", "canvas"]);
  // old names of allowlisted elements, written as the allowlisted one
  const ALIAS = { b: "strong", i: "em", s: "del", strike: "del" };
  // the container a tag makes: what text may do inside it
  //   flow: paragraphs are made around runs of inline content; cell: inline content with <br> between blocks;
  //   inline: one run (headings, paragraphs, links); pre: one run, whitespace kept; struct: only parts
  const KIND = { blockquote: "flow", li: "cell", th: "cell", td: "cell", p: "inline", pre: "pre", ul: "struct", ol: "struct", table: "struct", thead: "struct", tbody: "struct", tfoot: "struct", tr: "struct" };
  for (const h of ["h1", "h2", "h3", "h4", "h5", "h6"]) KIND[h] = "inline";
  const BLOCKS = new Set([...Object.keys(KIND), "hr", "video"]);
  const INLINES = new Set(["a", "img", "em", "strong", "del", "code", "br"]);
  const VISIBLE = { visibilityProperty: true, opacityProperty: true };

  /** Escape text or an attribute value for the HTML that is written. */
  const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

  /** One container's output while it is built. */
  class Sink {
    constructor(kind) {
      this.kind = kind;
      this.parts = [];
      this.paraOpen = false;
      this.pending = false; // a block boundary was seen since the last inline content
      this.inline = false; // inline content was written since the last block
    }
    closePara() {
      if (this.paraOpen) {
        // collapsed white space leaves at most one space at the end
        const last = this.parts.length - 1;
        this.parts[last] = this.parts[last].replace(/ $/, "");
        this.parts.push("</p>");
      }
      this.paraOpen = false;
    }
    /** Called before inline content is written: opens the paragraph or writes the break a boundary asked for. */
    start() {
      if (this.kind === "flow") {
        if (!this.paraOpen) {
          this.parts.push("<p>");
          this.paraOpen = true;
        }
      } else if (this.pending && this.inline) {
        this.parts.push(this.kind === "inline" ? " " : this.kind === "pre" ? "\n" : "<br>");
      }
      this.pending = false;
      this.inline = true;
    }
    /** A block boundary: the next inline content starts a new line or paragraph. */
    boundary() {
      if (this.kind === "flow") this.closePara();
      else this.pending = true;
    }
    /** A block element was written: nothing inline is open any more. */
    block(html) {
      this.closePara();
      this.parts.push(html);
      this.inline = false;
      this.pending = false;
    }
    html() {
      this.closePara();
      return this.parts.join("");
    }
  }

  /** The state of one capture. */
  function newState(selectionRange) {
    return {
      range: selectionRange,
      skipped: false,
      images: [],
      visible: new WeakMap(),
      article: null, // CLIP-080: which elements of the live page the article keeps
      pairs: null, // CLIP-084: trigger -> body of an aria-expanded / aria-controls pair
      bodies: null, // the bodies of those pairs
      active: null, // the body whose pair is being written
      unfolded: 0, // > 0 while the content of a closed fold is walked
      foldKid: null, // the body of a fold that is written at its trigger: its own `display: none` is the fold
      title: false, // the title of a fold is being written: aria-hidden icons stay out
    };
  }

  const closedRoot = (el) => {
    try {
      const dom = globalThis.chrome && globalThis.chrome.dom;
      if (dom && dom.openOrClosedShadowRoot) return dom.openOrClosedShadowRoot(el);
      if (el.openOrClosedShadowRoot) return el.openOrClosedShadowRoot();
    } catch (e) {
      // not a host
    }
    return null;
  };

  /** CLIP-026: the element is rendered and not hidden by visibility, opacity or content-visibility. An element
   *  without a box of its own (`display: contents`) is as visible as its parent. */
  function visible(el, st) {
    // inside a closed fold the browser's own check says "hidden" for everything: only what the page hides itself counts
    if (st.unfolded > 0) {
      const style = getComputedStyle(el);
      return style.visibility !== "hidden" && style.opacity !== "0";
    }
    if (st.visible.has(el)) return st.visible.get(el);
    let v;
    if (getComputedStyle(el).display === "contents") {
      const up = el.parentElement || (el.parentNode && el.parentNode.host) || null;
      v = up ? visible(up, st) : true;
    } else {
      v = el.checkVisibility(VISIBLE);
    }
    st.visible.set(el, v);
    return v;
  }

  /** A shadow root, told by its node type and its host, not by `instanceof` (which reads the constructor of an object
   *  that may belong to the page, #856). */
  const isShadowRoot = (root) => root.nodeType === Node.DOCUMENT_FRAGMENT_NODE && !!root.host;

  /** The element, or the host of the shadow tree it is in, that a range of the light tree can be asked about. */
  function lightNode(node) {
    for (let root = node.getRootNode(); isShadowRoot(root); root = node.getRootNode()) node = root.host;
    return node;
  }

  function intersects(st, node) {
    return !st.range || st.range.intersectsNode(lightNode(node));
  }

  /** CLIP-027, CLIP-029: a form control or editable content. */
  function editable(el) {
    return FORBIDDEN.has(el.localName) || el.hasAttribute("contenteditable") || el.isContentEditable === true;
  }

  const kidsOf = (node) => {
    if (node.localName === "slot") {
      const assigned = node.assignedNodes({ flatten: true });
      return assigned.length ? assigned : [...node.childNodes];
    }
    if (node.shadowRoot) return [...node.shadowRoot.childNodes];
    return [...node.childNodes];
  };

  function walkKids(node, sink, st, skip = null) {
    let kids;
    try {
      kids = kidsOf(node);
    } catch (e) {
      // a node the browser does not let this script read (Firefox: "Permission denied to access property"): left out and said (CLIP-031, #856)
      st.skipped = true;
      return;
    }
    for (const kid of kids) {
      if (kid === skip) continue;
      try {
        walk(kid, sink, st);
      } catch (e) {
        st.skipped = true;
      }
    }
  }

  function walkText(node, sink, st) {
    const parent = node.parentElement;
    if (!parent || !visible(parent, st)) return;
    if (st.article && !articleKeeps(st.article, parent)) return;
    if (st.range && !intersects(st, node)) return;
    let text = node.data;
    if (st.range && node.getRootNode() === document) {
      const from = node === st.range.startContainer ? st.range.startOffset : 0;
      const to = node === st.range.endContainer ? st.range.endOffset : text.length;
      text = text.slice(from, to);
    }
    if (sink.kind !== "pre") text = text.replace(/\s+/g, " ");
    if (sink.kind === "struct") return;
    if (sink.kind === "flow" && !sink.paraOpen) text = text.replace(/^\s+/, "");
    if (text === "") return;
    // white space between blocks is not content
    if (sink.kind !== "pre" && !sink.inline && /^\s*$/.test(text)) return;
    sink.start();
    sink.parts.push(esc(text));
  }

  /** The address as the page has it, resolved against the page's base; nothing is taken off it (CLIP-033). */
  const address = (el, prop) => {
    const v = el[prop];
    return typeof v === "string" ? v : "";
  };

  function walk(node, sink, st) {
    if (node.nodeType === Node.TEXT_NODE) return walkText(node, sink, st);
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const name = node.localName;
    if (!st.range || intersects(st, node)) {
      // a closed shadow root is not read; the clip says so (CLIP-031)
      if (!node.shadowRoot && closedRoot(node)) st.skipped = true;
    }
    // CLIP-084: the body of a fold is written where its trigger is, and nowhere else
    if (st.bodies && st.bodies.has(node) && st.active !== node) return;
    const trigger = st.pairs ? st.pairs.has(node) : false;
    if ((editable(node) && !trigger) || DROPPED.has(name)) {
      if (SKIPPED_CONTENT.has(name) && visible(node, st) && intersects(st, node)) st.skipped = true;
      return;
    }
    // CLIP-080: an element the article does not keep is left out
    const kept = st.article ? articleKept(st.article, node) : "in";
    if (kept === "out") return;
    // display: none hides the whole subtree; the other ways to hide (visibility) hide the element only. The body of a
    // fold may be hidden by display: none itself (CLIP-084).
    if (node !== st.foldKid && getComputedStyle(node).display === "none") return;
    if (!intersects(st, node)) return;
    // one that only holds what the article keeps is passed through
    if (kept === "holds") {
      sink.boundary();
      walkKids(node, sink, st);
      return sink.boundary();
    }
    const tag = ALIAS[name] || name;
    const shown = visible(node, st);
    if (!shown) return walkKids(node, sink, st);
    if (st.title && node.getAttribute("aria-hidden") === "true") return;
    const roomy = sink.kind === "flow" || sink.kind === "cell";
    if (trigger) {
      if (roomy) return foldPair(node, sink, st);
      if (editable(node)) return;
    }
    if (tag === "details" && roomy) return foldDetails(node, sink, st);
    if (roomy) {
      const box = boxOf(node);
      if (box) return callout(node, box, sink, st);
    }
    // CLIP-086: a row of short items on one line of the page is one line of the clip
    if (sink.kind === "flow" && !holdsTrigger(node, st)) {
      const row = rowOf(node, st);
      if (row) return writeRow(row, sink, st);
    }
    if (tag === "video") return video(node, sink, st);
    if (tag === "img") return image(node, sink, st);
    if (tag === "br") {
      if (sink.kind !== "struct" && sink.inline) sink.parts.push("<br>");
      return;
    }
    if (tag === "hr") {
      if (sink.kind === "inline" || sink.kind === "pre") return sink.boundary();
      return sink.block("<hr>");
    }
    if (INLINES.has(tag)) return inlineElement(node, tag, sink, st);
    if (BLOCKS.has(tag)) return blockElement(node, tag, sink, st);
    // every other element is skipped, its allowed descendants are still walked; a block of the page is a boundary
    const display = getComputedStyle(node).display;
    const block = !display.startsWith("inline") && display !== "contents";
    if (block) sink.boundary();
    walkKids(node, sink, st);
    if (block) sink.boundary();
  }

  function inlineElement(el, tag, sink, st) {
    if (sink.kind === "struct") return walkKids(el, sink, st);
    const link = tag === "a";
    const href = link ? (el.hasAttribute("href") ? address(el, "href") : "") : "";
    const child = new Sink(sink.kind === "pre" ? "pre" : "inline");
    walkKids(el, child, st);
    const inner = child.html();
    if (inner.trim() === "" || (link && !href)) {
      if (inner !== "") {
        sink.start();
        sink.parts.push(inner);
      }
      return;
    }
    sink.start();
    let open = "<" + tag;
    if (link) {
      open += ` href="${esc(href)}"`;
      if (el.title) open += ` title="${esc(el.title)}"`;
    }
    sink.parts.push(open + ">" + inner + "</" + tag + ">");
  }

  function blockElement(el, tag, sink, st) {
    // inside a run (a heading, a link, preformatted text) a block of the page is only a boundary
    if (sink.kind === "inline" || sink.kind === "pre") {
      sink.boundary();
      walkKids(el, sink, st);
      return sink.boundary();
    }
    // a heading or paragraph that holds the trigger of a fold ("<h3><button aria-expanded …>") is not a run: the fold is a block
    if (KIND[tag] === "inline" && holdsTrigger(el, st)) {
      sink.boundary();
      walkKids(el, sink, st);
      return sink.boundary();
    }
    const kind = KIND[tag];
    const child = new Sink(kind);
    walkKids(el, child, st);
    const inner = child.html();
    const part = tag === "tr" || tag === "td" || tag === "th" || tag === "thead" || tag === "tbody" || tag === "tfoot";
    if (inner.trim() === "" && !part) return;
    sink.block(`<${tag}>${inner}</${tag}>`);
  }

  // ------------------------------------------------------------------------------------------ folds and boxes

  const HIDDEN_BY_FOLD = (el) => getComputedStyle(el).display === "none" || !el.checkVisibility(VISIBLE);

  /** Whether `el` holds the trigger of a fold that is written as one (CLIP-084). */
  function holdsTrigger(el, st) {
    if (!st.pairs || st.pairs.size === 0) return false;
    for (const t of el.querySelectorAll("[aria-expanded][aria-controls]")) if (st.pairs.has(t)) return true;
    return false;
  }

  /** CLIP-084: a `<details>` is a fold, also when it is closed in the page: its title and all of its content. */
  function foldDetails(el, sink, st) {
    const summary = [...el.children].find((c) => c.localName === "summary") || null;
    const title = new Sink("inline");
    if (summary) walkKids(summary, title, st);
    const body = new Sink("flow");
    const closed = el.open !== true;
    if (closed) st.unfolded++;
    try {
      for (const kid of kidsOf(el)) {
        if (kid === summary) continue;
        try {
          walk(kid, body, st);
        } catch (e) {
          st.skipped = true;
        }
      }
    } finally {
      if (closed) st.unfolded--;
    }
    const head = title.html().trim();
    const inner = body.html();
    if (head === "" && inner === "") return;
    sink.block(`<details>${head ? `<summary>${head}</summary>` : ""}${inner}</details>`);
  }

  /** The pairs of a trigger (`aria-expanded` and `aria-controls`) and the element it controls (CLIP-084). Menus, tabs,
   *  popups and anything in a navigation are no accordion. */
  function foldPairs() {
    const pairs = new Map();
    const bodies = new Set();
    const NOT_A_FOLD = "nav, [role='navigation'], [role='menu'], [role='menubar'], [role='tablist'], [role='dialog']";
    for (const t of document.querySelectorAll("[aria-expanded][aria-controls]")) {
      if ((FORBIDDEN.has(t.localName) && t.localName !== "button") || t.hasAttribute("contenteditable") || t.isContentEditable === true) continue;
      const popup = t.getAttribute("aria-haspopup");
      if ((popup && popup !== "false") || /^(menuitem|menuitemcheckbox|menuitemradio|tab|combobox|option|treeitem)$/.test(t.getAttribute("role") || "")) continue;
      const id = (t.getAttribute("aria-controls") || "").trim().split(/\s+/)[0];
      const body = id ? document.getElementById(id) : null;
      if (!body || body === t || body.contains(t) || t.contains(body) || pairs.has(t) || bodies.has(body)) continue;
      if (t.closest(NOT_A_FOLD) || body.closest(NOT_A_FOLD) || body.matches(NOT_A_FOLD)) continue;
      pairs.set(t, body);
      bodies.add(body);
    }
    return { pairs, bodies };
  }

  /** CLIP-084: the trigger of a fold is its title, the element it controls is its content, hidden or not. */
  function foldPair(trigger, sink, st) {
    const body = st.pairs.get(trigger);
    const title = new Sink("inline");
    st.title = true;
    try {
      walkKids(trigger, title, st);
    } finally {
      st.title = false;
    }
    let head = title.html().trim();
    if (head === "") head = esc(trigger.getAttribute("aria-label") || "").trim();
    const inner = new Sink("flow");
    const hidden = HIDDEN_BY_FOLD(body);
    const was = st.active;
    st.active = body;
    if (hidden) {
      st.unfolded++;
      st.foldKid = body;
    }
    try {
      walk(body, inner, st);
    } finally {
      st.active = was;
      if (hidden) {
        st.unfolded--;
        st.foldKid = null;
      }
    }
    const content = inner.html();
    if (head === "" && content === "") return;
    sink.block(`<details>${head ? `<summary>${head}</summary>` : ""}${content}</details>`);
  }

  // words that make a box an info box, and the ones that make it a warning (CLIP-085)
  const BOX_WORDS = /(^|[^a-z])(note|notice|alert|warn|warning|caution|danger|disclaimer|info|information|callout|admonition|tip|hint|important|attention)([^a-z]|$)/i;
  const WARNING_WORDS = /(^|[^a-z])(warn|warning|warnings|caution|danger|alert|disclaimer|attention|important|error)([^a-z]|$)/i;
  const BOLD = "strong, b, h1, h2, h3, h4, h5, h6";
  const ICONS = "img, svg, i, [class*='icon' i]";

  const wordsOf = (el) => `${typeof el.className === "string" ? el.className : ""} ${el.id || ""}`;

  /** A box the page draws (a border or a background of its own). */
  function drawn(el) {
    const style = getComputedStyle(el);
    const border = ["Top", "Right", "Bottom", "Left"].some((side) => parseFloat(style[`border${side}Width`]) > 0 && style[`border${side}Style`] !== "none");
    const bg = style.backgroundColor;
    return border || (bg !== "transparent" && !/^rgba\(\s*\d+,\s*\d+,\s*\d+,\s*0\s*\)$/.test(bg));
  }

  /** CLIP-085: whether `el` is an info box: an `<aside>`, an element with `role="note"`, or a `div` or `section` whose first
   *  child is an icon and a bold title and that has a word of BOX_WORDS in its class or id or is drawn as a box. Not a
   *  box of links (a menu, a list of cards). Returns `{kind, titleEl, skip}`: the kind ("note" or "warning"), the element
   *  whose content is the title (or null) and the child that is left out of the body. */
  function boxOf(el) {
    const tag = el.localName;
    const declared = tag === "aside" || el.getAttribute("role") === "note";
    if (!declared && tag !== "div" && tag !== "section") return null;
    let titleEl = null;
    let skip = null;
    const first = el.firstElementChild;
    if (first && first.childElementCount <= 4) {
      const bold = first.matches(BOLD) ? first : [...first.children].find((c) => c.matches(BOLD)) || null;
      const text = bold ? bold.textContent.trim() : "";
      if (bold && text !== "" && text.length <= 120 && first.textContent.trim() === text && (declared || (first !== bold && first.querySelector(ICONS)))) {
        titleEl = bold;
        skip = first;
      }
    }
    if (!declared && (!titleEl || !(BOX_WORDS.test(wordsOf(el)) || drawn(el)))) return null;
    const total = el.textContent.trim().length;
    if (total <= (titleEl ? titleEl.textContent.trim().length : 0)) return null;
    let links = 0;
    for (const a of el.querySelectorAll("a")) links += a.textContent.trim().length;
    if (links > total / 2) return null;
    const words = `${wordsOf(el)} ${el.getAttribute("role") || ""} ${titleEl ? titleEl.textContent : ""}`;
    return { kind: WARNING_WORDS.test(words) ? "warning" : "note", titleEl, skip };
  }

  /** CLIP-085: an info box is an `aside` of the clip format: its kind in `title`, its title as a `summary`. */
  function callout(el, box, sink, st) {
    const title = new Sink("inline");
    if (box.titleEl) walkKids(box.titleEl, title, st);
    const body = new Sink("flow");
    walkKids(el, body, st, box.skip);
    const head = title.html().trim();
    const inner = body.html();
    if (head === "" && inner === "") return;
    sink.block(`<aside title="${box.kind}">${head ? `<summary>${head}</summary>` : ""}${inner}</aside>`);
  }

  // ------------------------------------------------------------------------------------------ rows of short items

  const ROW = { minItems: 2, maxItems: 12, maxChildren: 25, text: 40, crumbText: 80, tolerance: 2 };
  // what is no item of a row: block content (a paragraph of prose, a list, a table, a heading, ...)
  const NOT_SHORT = "p, ul, ol, dl, table, h1, h2, h3, h4, h5, h6, blockquote, pre, hr, video, details, aside, figure, form, input, textarea, select, button, [contenteditable]";
  // what the page puts between two items as text
  const SEPARATOR = /^[/\\|›»>→⟩⟶·•‣▸▶►‹«<]+$/;
  // a row is never made of these (a real list, a table), nor of these as its items
  const NOT_A_ROW = new Set(["ul", "ol", "li", "dl", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "pre", "blockquote", "details", "summary", "select", "body", "html"]);
  const CRUMB_CLASS = /^(breadcrumbs?|breadcrumb[-_]?(list|nav|trail)|breadcrumbs[-_]?(list|nav|trail))$/i;

  const innerText = (el) => String(el.innerText || "").trim();

  /** Whether `el` is the breadcrumbs of the page: a `nav` named so, a `BreadcrumbList`, or a list or box with a class of that name. */
  function isCrumbs(el) {
    if (el.localName === "li") return false;
    if (el.localName === "nav" && /breadcrumb/i.test(el.getAttribute("aria-label") || "")) return true;
    if (/BreadcrumbList/.test(el.getAttribute("itemtype") || "")) return true;
    return [...el.classList].some((c) => CRUMB_CLASS.test(c));
  }

  /** Splits the children of a row into items and separators: a child with only a separator character is a separator, a child
   *  with no text (an arrow icon) is an icon separator, anything else is an item. Null when one item is not short. */
  function sortRow(children, max) {
    const items = [];
    let sep = null;
    for (const c of children) {
      const text = innerText(c);
      if (text === "") continue;
      if (SEPARATOR.test(text)) {
        sep = sep || text;
        continue;
      }
      if (text.length > max || /\n/.test(text) || editable(c) || c.matches(NOT_SHORT) || c.querySelector(NOT_SHORT) || c.shadowRoot) return null;
      items.push(c);
    }
    return items.length >= ROW.minItems && items.length <= ROW.maxItems ? { items, sep } : null;
  }

  /** The children of `el` that are drawn, or null when `el` holds text of its own beside them. */
  function drawnChildren(el, st) {
    for (const n of el.childNodes) if (n.nodeType === Node.TEXT_NODE && n.data.trim() !== "") return null;
    return [...el.children].filter((c) => getComputedStyle(c).display !== "none" && visible(c, st));
  }

  /** CLIP-086: the items of a row, `{items, sep, crumbs}`, or null. Conservative: when in doubt it is no row. */
  function rowOf(el, st) {
    if (el.shadowRoot || el.childElementCount === 0) return null;
    const crumbs = isCrumbs(el);
    if (!crumbs && (NOT_A_ROW.has(el.localName) || el.childElementCount < ROW.minItems)) return null;
    let children;
    if (crumbs) {
      // a `nav` or a box around one list: the list is the row
      let holder = el;
      if (!el.matches("ol, ul")) {
        const lists = el.querySelectorAll("ol, ul");
        if (lists.length > 1) return null;
        if (lists.length === 1) {
          holder = lists[0];
          if (innerText(el) !== innerText(holder)) return null;
        }
      }
      children = drawnChildren(holder, st);
      if (children && holder.matches("ol, ul") && !children.every((c) => c.localName === "li" || SEPARATOR.test(innerText(c)))) return null;
    } else {
      const style = getComputedStyle(el);
      const flex = /^(inline-)?flex$/.test(style.display) && style.flexDirection.startsWith("row");
      if (!flex && !/^(inline-)?grid$/.test(style.display)) return null;
      children = drawnChildren(el, st);
      if (!children || children.length < ROW.minItems || children.some((c) => NOT_A_ROW.has(c.localName))) return null;
      // the first two children are side by side on the same line (a row that wraps is one whose first line has two)
      const [a, b] = [children[0].getBoundingClientRect(), children[1].getBoundingClientRect()];
      if (Math.abs(a.top - b.top) > ROW.tolerance || b.left < a.right - 1) return null;
    }
    if (!children || children.length < ROW.minItems || children.length > ROW.maxChildren) return null;
    const row = sortRow(children, crumbs ? ROW.crumbText : ROW.text);
    return row ? { ...row, crumbs } : null;
  }

  /** CLIP-086: the row is one paragraph, its items joined by the page's own separator or by ` › `. */
  function writeRow(row, sink, st) {
    const parts = [];
    for (const item of row.items) {
      const child = new Sink("inline");
      walk(item, child, st);
      let html = child.html().trim();
      // a separator that sits at the end of the item (a crumb's "/") is the join's
      if (row.crumbs) html = html.replace(/\s*[/›»→|·]\s*$/, "");
      if (html !== "") parts.push(html);
    }
    if (parts.length === 0) return;
    // a `>` or `<` would be written as an entity in the note, so the angle bracket of an arrow is the guillemet
    const sep = row.sep === ">" ? "›" : row.sep === "<" ? "‹" : row.sep || "›";
    sink.block(`<p>${parts.join(` ${esc(sep)} `)}</p>`);
  }

  // ------------------------------------------------------------------------------------------ the article

  const MARK = "data-shale-";

  /** Whether the article keeps `el` of the live page: "in", "holds" (it is not kept but something below it is) or "out".
   *  An element that is not in the light tree (it is in a shadow tree) is as kept as the host that was walked to it. */
  function articleKept(art, el) {
    const i = art.index.get(el);
    if (i === undefined || art.kept.has(i)) return "in";
    return art.holds.has(i) ? "holds" : "out";
  }

  const articleKeeps = (art, el) => articleKept(art, el) === "in";

  /** CLIP-079, CLIP-080: Mozilla's Readability runs on a COPY of the document, never on the live page. Every element of
   *  the copy is given a mark of its own (the position of its twin in the live page), and Readability is asked for
   *  the marks of what it kept, not for HTML: no markup it makes is read, the live elements it kept are walked with
   *  the allowlist (CLIP-024 to CLIP-029) like any page. Null when there is no article (or the library cannot run);
   *  `pairs` are the folds of the page (CLIP-084). */
  function findArticle(pairs) {
    const Readability = globalThis.Readability;
    if (typeof Readability !== "function") return null;
    try {
      const live = [...document.querySelectorAll("*")];
      if (live.length > LIMITS.articleElements) return null;
      const copy = document.cloneNode(true);
      const twins = [...copy.querySelectorAll("*")];
      if (twins.length !== live.length) return null;
      // an attribute of the page that looks like a mark is not one
      for (const el of twins) for (const attr of [...el.attributes]) if (attr.name.startsWith(MARK)) el.removeAttribute(attr.name);
      twins.forEach((el, i) => el.setAttribute(MARK + i, "1"));
      // a <noscript> picture would replace the one the page already shows
      for (const el of [...copy.querySelectorAll("noscript")]) el.remove();
      const marksOf = (root) => {
        const marks = new Set();
        for (const el of [root, ...root.querySelectorAll("*")]) {
          for (const attr of [...el.attributes]) if (attr.name.startsWith(MARK)) marks.add(Number(attr.name.slice(MARK.length)));
        }
        return marks;
      };
      const found = new Readability(copy, { maxElemsToParse: LIMITS.articleElements, disableJSONLD: true, serializer: marksOf }).parse();
      if (!found || !(found.content instanceof Set) || found.content.size === 0) return null;
      const art = { index: new Map(live.map((el, i) => [el, i])), kept: found.content, holds: new Set() };
      keepSpecials(art, pairs);
      for (const i of [...art.kept]) climbHolds(art, live[i]);
      return art;
    } catch (e) {
      return null;
    }
  }

  /** The ancestors of `el` that the article does not keep: they hold what it keeps below them. */
  function climbHolds(art, el) {
    for (let up = el.parentElement; up; up = up.parentElement) {
      const i = art.index.get(up);
      if (i === undefined) continue;
      if (art.kept.has(i) || art.holds.has(i)) return;
      art.holds.add(i);
    }
  }

  /** Readability removes `aside`, `button` and the like from an article. An info box and a fold (CLIP-084, CLIP-085) that
   *  lie inside what the article keeps are kept, with everything in them. */
  function keepSpecials(art, pairs) {
    const inside = (el) => {
      for (let up = el; up; up = up.parentElement) {
        const i = art.index.get(up);
        if (i !== undefined && art.kept.has(i)) return true;
      }
      return false;
    };
    const take = (el) => {
      for (const x of [el, ...el.querySelectorAll("*")]) {
        const i = art.index.get(x);
        if (i !== undefined) art.kept.add(i);
      }
    };
    const taken = [];
    for (const el of document.querySelectorAll("aside, [role='note'], div, section")) {
      const i = art.index.get(el);
      if (i === undefined || art.kept.has(i) || !el.checkVisibility(VISIBLE) || !inside(el) || !boxOf(el)) continue;
      taken.push(el);
    }
    for (const [trigger, body] of pairs) if (inside(trigger)) taken.push(trigger, body);
    for (const el of taken) {
      take(el);
      climbHolds(art, el);
    }
  }

  /** CLIP-049: a video is its title, a link and the poster, written as the clip format says. */
  function video(el, sink, st) {
    const page = location.href;
    let src = el.currentSrc || address(el, "src");
    if (!src || src.startsWith("blob:")) src = page;
    const title = el.title || el.getAttribute("aria-label") || document.title || "";
    let html = `<video src="${esc(src)}" title="${esc(title)}"`;
    if (Number.isFinite(el.duration) && el.duration > 0) html += ` alt="${Math.round(el.duration)}"`;
    html += ">";
    const poster = address(el, "poster");
    if (poster) {
      html += `<img src="${esc(poster)}">`;
      st.images.push({ src: poster, el: null });
    }
    html += "</video>";
    if (sink.kind === "inline") {
      sink.start();
      sink.parts.push(html);
    } else if (sink.kind === "pre" || sink.kind === "struct") {
      sink.boundary();
    } else {
      sink.block(html);
    }
  }

  function image(el, sink, st) {
    const src = el.currentSrc || address(el, "src");
    if (!src || sink.kind === "struct") return;
    // a one-pixel picture is a tracker, not content
    if (el.complete && el.naturalWidth === 1 && el.naturalHeight === 1) return;
    sink.start();
    let html = `<img src="${esc(src)}"`;
    if (el.alt) html += ` alt="${esc(el.alt)}"`;
    if (el.title) html += ` title="${esc(el.title)}"`;
    // CLIP-082: the size the browser draws it at, in whole CSS pixels (a spell icon in a line of text is 18 by 18)
    const box = el.getBoundingClientRect();
    const [w, h] = [Math.round(box.width), Math.round(box.height)];
    if (w > 0 && h > 0) html += ` width="${w}" height="${h}"`;
    sink.parts.push(html + ">");
    st.images.push({ src, el });
  }

  // ------------------------------------------------------------------------------------------ the roots

  /** CLIP-029: a range whose boundary is in a form field or editable content is dropped. */
  function rangeAllowed(range) {
    for (const node of [range.startContainer, range.endContainer]) {
      const el = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
      for (let up = el; up; up = up.parentElement || (isShadowRoot(up.getRootNode()) ? up.getRootNode().host : null)) {
        if (editable(up)) return false;
      }
    }
    return true;
  }

  /** `content` is "article" (the main content, CLIP-078) or "page"; a selection is always what is selected. `out.mode` says
   *  what was taken: "selection", "page", "article", or "fallback" (an article was asked for and there is none). */
  function captureHtml(scope, content) {
    const out = { html: "", skipped: false, images: [], selected: true, mode: scope === "selection" ? "selection" : "page" };
    const roots = [];
    if (scope === "selection") {
      const sel = getSelection();
      for (let i = 0; sel && i < sel.rangeCount; i++) {
        const range = sel.getRangeAt(i);
        if (range.collapsed || !rangeAllowed(range)) continue;
        roots.push(range);
      }
      if (roots.length === 0) {
        out.selected = false;
        return out;
      }
    } else {
      roots.push(null);
    }
    const parts = [];
    for (const range of roots) {
      const st = newState(range);
      if (!range) {
        const folds = foldPairs();
        st.pairs = folds.pairs;
        st.bodies = folds.bodies;
        if (content === "article") {
          st.article = findArticle(folds.pairs);
          out.mode = st.article ? "article" : "fallback";
        }
      }
      const sink = new Sink("flow");
      const start = range ? range.commonAncestorContainer : document.body || document.documentElement;
      walk(start, sink, st);
      parts.push(sink.html());
      out.skipped = out.skipped || st.skipped;
      out.images.push(...st.images);
    }
    out.html = parts.join("");
    return out;
  }

  // ------------------------------------------------------------------------------------------ images

  function base64(bytes) {
    let s = "";
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(s);
  }

  /** A blob as base64 and its size, through a FileReader: only strings and numbers cross over. Firefox hands a content
   *  script the page's own ArrayBuffer for `blob.arrayBuffer()`, and a Uint8Array made of it belongs to the page, so
   *  `subarray` (which reads `constructor`) throws "Permission denied to access property" (#856, CLIP-031). */
  function blobData(blob) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve({ mime: blob.type, size: blob.size, data: String(reader.result).replace(/^[^,]*,/, "") });
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(blob);
    });
  }

  /** The bytes of a data: address, without any request. */
  function fromDataUrl(src) {
    const m = /^data:([^,;]*)((?:;[^,]*)?),(.*)$/s.exec(src);
    if (!m) return null;
    const mime = m[1] || "text/plain";
    try {
      if (/;base64$/i.test(m[2])) {
        const bin = atob(decodeURIComponent(m[3]).replace(/\s+/g, ""));
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
        return { mime, size: bytes.length, data: base64(bytes) };
      }
      const bytes = new TextEncoder().encode(decodeURIComponent(m[3]));
      return { mime, size: bytes.length, data: base64(bytes) };
    } catch (e) {
      return null;
    }
  }

  /** CLIP-041: the picture, when this page may read it itself: same-origin, CORS-readable, data: or blob:.
   *  Null for any other (it stays a link, or the background script fetches it, CLIP-042). */
  async function readable(img) {
    const { src, el } = img;
    if (src.startsWith("data:")) return fromDataUrl(src);
    try {
      const response = await fetch(src, { cache: "force-cache", signal: AbortSignal.timeout(LIMITS.fetchMs) });
      if (response.ok) {
        return await blobData(await response.blob());
      }
    } catch (e) {
      // not readable this way
    }
    // a canvas that the picture does not taint (a blob: picture, or one the page marked crossorigin)
    if (el && el.complete && el.naturalWidth > 0) {
      try {
        const canvas = document.createElement("canvas");
        canvas.width = el.naturalWidth;
        canvas.height = el.naturalHeight;
        canvas.getContext("2d").drawImage(el, 0, 0);
        const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
        if (blob) return { ...(await blobData(blob)), mime: "image/png" };
      } catch (e) {
        // tainted: the browser refuses to hand it over
      }
    }
    return null;
  }

  /** The images the walk emitted: the ones this script can read, and the addresses that the background script
   *  may fetch when it has the all-sites permission (CLIP-042): loaded, and in the page's resource timing or the
   *  currentSrc of a loaded picture. Nothing else is ever a candidate: not a hidden <img>, not a CSS background. */
  async function collectImages(emitted) {
    const timing = new Set(performance.getEntriesByType("resource").map((e) => e.name));
    const unique = [];
    const seen = new Set();
    for (const img of emitted) {
      if (seen.has(img.src) || unique.length >= LIMITS.images) continue;
      seen.add(img.src);
      unique.push(img);
    }
    const images = [];
    const pending = [];
    let total = 0;
    // a picture that has not loaded is not asked for again, by this script or by the background script
    const loadedNow = (img) => (img.el ? img.el.complete && img.el.naturalWidth > 0 : timing.has(img.src));
    const results = [];
    for (let i = 0; i < unique.length; i += 6) {
      const batch = unique.slice(i, i + 6).map((img) => (img.src.startsWith("data:") || loadedNow(img) ? readable(img).catch(() => null) : null));
      results.push(...(await Promise.all(batch)));
    }
    unique.forEach((img, i) => {
      const got = results[i];
      if (got) {
        const type = (got.mime || "").toLowerCase();
        // the browser said what it is; Shale never takes SVG (CLIP-045) and checks the rest again
        if (!type.startsWith("image/") || type.startsWith("image/svg") || got.size > LIMITS.image || total + got.size > LIMITS.clip) return;
        total += got.size;
        images.push({ src: img.src, mime: type, data: got.data });
        return;
      }
      const current = img.el ? img.el.currentSrc === img.src : false;
      if (/^https?:/i.test(img.src) && loadedNow(img) && (timing.has(img.src) || current)) pending.push(img.src);
    });
    return { images, pending, bytes: total };
  }

  /** `scope` is "page" or "selection". Returns the page's address and title, the allowlisted HTML, whether
   *  content was skipped, the images read and the addresses that may be fetched. */
  globalThis.shaleCapture = async function shaleCapture(scope, content) {
    const got = captureHtml(scope, content);
    if (!got.selected) return { selected: false };
    const read = await collectImages(got.images);
    return {
      selected: true,
      url: location.href,
      title: document.title || "",
      html: got.html,
      mode: got.mode,
      skipped: got.skipped,
      images: read.images,
      pending: read.pending,
      bytes: read.bytes,
    };
  };
})();
