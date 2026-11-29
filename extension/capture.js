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

  const LIMITS = { image: 10 * 1024 * 1024, clip: 40 * 1024 * 1024, images: 200, fetchMs: 10000 };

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
    return { range: selectionRange, skipped: false, images: [], visible: new WeakMap() };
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

  function walkKids(node, sink, st) {
    let kids;
    try {
      kids = kidsOf(node);
    } catch (e) {
      // a node the browser does not let this script read (Firefox: "Permission denied to access property"): left out and said (CLIP-031, #856)
      st.skipped = true;
      return;
    }
    for (const kid of kids) {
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
    if (editable(node) || DROPPED.has(name)) {
      if (SKIPPED_CONTENT.has(name) && visible(node, st) && intersects(st, node)) st.skipped = true;
      return;
    }
    // display: none hides the whole subtree; the other ways to hide (visibility) hide the element only
    if (getComputedStyle(node).display === "none") return;
    if (!intersects(st, node)) return;
    const tag = ALIAS[name] || name;
    const shown = visible(node, st);
    if (!shown) return walkKids(node, sink, st);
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
    const kind = KIND[tag];
    const child = new Sink(kind);
    walkKids(el, child, st);
    const inner = child.html();
    const part = tag === "tr" || tag === "td" || tag === "th" || tag === "thead" || tag === "tbody" || tag === "tfoot";
    if (inner.trim() === "" && !part) return;
    sink.block(`<${tag}>${inner}</${tag}>`);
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

  function captureHtml(scope) {
    const out = { html: "", skipped: false, images: [], selected: true };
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
  globalThis.shaleCapture = async function shaleCapture(scope) {
    const got = captureHtml(scope);
    if (!got.selected) return { selected: false };
    const read = await collectImages(got.images);
    return {
      selected: true,
      url: location.href,
      title: document.title || "",
      html: got.html,
      skipped: got.skipped,
      images: read.images,
      pending: read.pending,
      bytes: read.bytes,
    };
  };
})();
