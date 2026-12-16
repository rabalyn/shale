-- Shale's Word export filter (DOCX-004 to DOCX-006): turns the Markdown of a note, as pandoc's commonmark reader
-- sees it, back into the Word formatting the docx import (IMP-037 to IMP-046) made Markdown of.
-- Shale prepares the text first (DOCX-003): the front matter is gone and every embed names its file by its
-- vault path. What the docx writer cannot say itself is left as marks that Shale finishes after pandoc
-- (DOCX-009): a zero-length bookmark `_shale_jc_<align>` in an aligned paragraph, and character styles named
-- `Shale colour RRGGBB`, `Shale colour RRGGBB on RRGGBB` and `Shale on RRGGBB` for text and highlight colours.

-- the width of the editor's text column an embed's size is a share of (PDF-005, embed_size::DEFAULT_COLUMN)
local COLUMN = 720
-- the width of the Word page's text in inches, which Shale gives with `-M shale-text-width=<inches>`: pandoc's docx
-- writer takes no share of the page, so a size is a width in inches (without it, a share of the page)
local text_width
-- the files outside the vault that Shale itself wrote into the text (the pictures downloaded for the box "Include images
-- from the web"), as the exact addresses it wrote: no other picture of the note may come from outside the vault (DOCX-023)
local allowed = {}
local PICTURES = {png = true, jpg = true, jpeg = true, gif = true, bmp = true, tif = true, tiff = true, svg = true, emf = true, wmf = true}

local function lower(s) return s:lower() end

-- ---- shared by the filters of the inline tags and of the HTML blocks (DOCX-028) ----
local WARNINGS_FILE = 'shale-html-warnings.txt'

-- A loss the filter could not keep is told to Shale by a fixed key, once, as a line of a file of the work folder (never text of the
-- note). When the line cannot be written the filter stops with an error, so that a loss is never unreported: the Word file is written
-- to the same folder, so this does not happen when pandoc itself can write.
local told = {}
local function warn(key)
  if told[key] then return end
  told[key] = true
  local f, err = io.open(WARNINGS_FILE, 'a')
  if not f then error('shale: the warnings of the HTML blocks cannot be written to ' .. WARNINGS_FILE .. ': ' .. tostring(err)) end
  f:write(key, '\n')
  f:close()
end

local function set(list)
  local t = {}
  for _, v in ipairs(list) do t[v] = true end
  return t
end

local function ascii_lower(s) return (s:gsub('[A-Z]', function(c) return string.char(c:byte() + 32) end)) end

-- the tags that end a paragraph (CommonMark's block names, `ul`, `ol`, `li`, `table` parts and `h1`–`h6` are handled one by one)
local BLOCK = set{'address', 'article', 'aside', 'blockquote', 'body', 'caption', 'center', 'colgroup', 'dd', 'details', 'dialog', 'dir', 'div', 'dl', 'dt',
  'fieldset', 'figcaption', 'figure', 'footer', 'form', 'frameset', 'head', 'header', 'html', 'legend', 'main', 'menu', 'nav', 'noframes',
  'noscript', 'optgroup', 'option', 'p', 'picture', 'search', 'section', 'summary', 'tbody', 'tfoot', 'thead', 'title', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6'}
-- the tags of formatting that the filter reads from the text of a paragraph (`tag_of`, `tags`): they stay
local KEEP = set{'span', 'mark', 'u', 'ins', 'sub', 'sup', 's', 'del', 'strike', 'b', 'strong', 'i', 'em'}
-- nothing of these is loaded; a web address in them is a link
local MEDIA = set{'iframe', 'video', 'audio', 'object', 'embed', 'svg', 'applet', 'canvas', 'source', 'img'}
-- tags of a layout that is lost (the words stay)
local LAYOUT = set{'blockquote', 'dl', 'dt', 'dd', 'details', 'summary'}
local ALIGNS = set{'left', 'center', 'right', 'justify'}

-- the value of the attribute `name` in the text of a tag after its name
local function attr(raw, name)
  local a, b = ascii_lower(raw):find('%f[%w%-]' .. name .. '%s*=%s*')
  if not a then return nil end
  local c = raw:sub(b + 1, b + 1)
  if c == '"' or c == "'" then
    local e = raw:find(c, b + 2, true)
    return e and raw:sub(b + 2, e - 1) or nil
  end
  return raw:match('^[^%s>]+', b + 1)
end

local function esc(s) return (s:gsub('%p', '\\%0')) end
local function address(s) return (s:gsub('[%s%(%)<>\\]', function(c) return string.format('%%%02X', c:byte()) end)) end
local function is_web(src)
  local l = ascii_lower(src)
  return l:find('^https?://') ~= nil or l:find('^//') ~= nil
end


-- the width of a picture that is `size` pixels wide in the editor (the editor's column is COLUMN pixels): the same share of the
-- page's text, for `![[x.png|300]]` and for the `<img width>` tag that Shale writes as a picture with the title `shale-size=300`
local function set_width(attributes, size)
  local share = math.min(1, tonumber(size) / COLUMN)
  if text_width then
    attributes.width = string.format('%.4fin', share * text_width)
  else
    attributes.width = string.format('%d%%', math.floor(share * 100 + 0.5))
  end
end

-- an embed `![[path|size]]`: pandoc reads `!` and a wikilink. A picture becomes an image as wide as the
-- editor shows it; anything else (a note, a PDF, a sound) its name
local function embed(link)
  local target = link.target
  local path = target:gsub('#.*$', '')
  local ext = lower(path:match('%.([%w]+)$') or '')
  local label = pandoc.utils.stringify(link.content)
  if not PICTURES[ext] then
    local name = path:match('([^/]+)$') or path
    return pandoc.Emph({pandoc.Str(name:gsub('%.md$', ''))})
  end
  local attr = pandoc.Attr()
  -- `alt|360`: the words, then the size (what the Word import writes, IMP-037)
  local words, size = label:match('^(.*)|(%d+)$')
  if not words then words, size = label:match('^(.*)|(%d+)x%d+$') end
  local width = size or label:match('^(%d+)$') or label:match('^(%d+)x%d+$')
  local alt = {}
  if width then set_width(attr.attributes, width) end
  if size and words ~= '' then
    alt = {pandoc.Str(words)}
  elseif not width and label ~= target then
    alt = {pandoc.Str(label)}
  end
  return pandoc.Image(alt, path, '', attr)
end

-- a link `[[note|alias]]`: its words (a note of the vault is no place in the Word file)
local function wikilink(link)
  local words = pandoc.utils.stringify(link.content)
  if words == link.target then words = words:gsub('%.md$', ''):gsub('#', ' > ') end
  return pandoc.Str(words)
end

local function is_wikilink(i) return i and i.t == 'Link' and i.classes:includes('wikilink') end

-- the sixteen highlight colours of Word that pandoc writes itself: only yellow (a `.mark` span)
local YELLOW = 'FFFF00'

local function hex(s)
  local h = s:match('#(%x%x%x%x%x%x)%f[^%x]') or s:match('#(%x%x%x)%f[^%x]')
  if not h then return nil end
  if #h == 3 then h = h:sub(1, 1):rep(2) .. h:sub(2, 2):rep(2) .. h:sub(3, 3):rep(2) end
  return h:upper()
end

-- the character style of a colour and a background (one style holds both: a run has one style)
local function colour_style(fg, bg)
  if fg and bg then return 'Shale colour ' .. fg .. ' on ' .. bg end
  if fg then return 'Shale colour ' .. fg end
  return 'Shale on ' .. bg
end

-- the HTML tags of a note's text that are Word formatting, and what they become
local function tag_of(raw)
  if raw.t ~= 'RawInline' or raw.format ~= 'html' then return nil end
  local s = raw.text
  local close = s:match('^</%s*(%a+)%s*>$')
  if close then return {name = lower(close), close = true} end
  local name, rest = s:match('^<%s*(%a+)(.-)/?>$')
  if not name then return nil end
  name = lower(name)
  local t = {name = name, rest = rest}
  if name == 'a' then t.href = rest:match('href%s*=%s*"([^"]*)"') or rest:match("href%s*=%s*'([^']*)'") end
  local style = rest:match('style%s*=%s*"([^"]*)"') or rest:match("style%s*=%s*'([^']*)'") or ''
  if name == 'span' then t.fg = hex(style:match('[^-]color%s*:%s*([^;]+)') or style:match('^color%s*:%s*([^;]+)') or '') end
  if name == 'mark' then t.bg = hex(style:match('background[%w-]*%s*:%s*([^;]+)') or '') or YELLOW end
  return t
end

-- `==text==` in one list of inlines becomes a highlight (pandoc's commonmark has no `mark` extension)
local function marks(list)
  local out = pandoc.Inlines({})
  local i = 1
  while i <= #list do
    local el = list[i]
    local opened = el.t == 'Str' and el.text:match('^==(.+)$')
    local stop
    if opened then
      for j = i, #list do
        local s = list[j]
        if s.t == 'Str' and s.text:match('.==$') and (j > i or #s.text > 4) then stop = j; break end
      end
    end
    if stop then
      local inner = pandoc.Inlines({})
      for j = i, stop do inner:insert(list[j]:clone()) end
      inner[1].text = inner[1].text:sub(3)
      inner[#inner].text = inner[#inner].text:sub(1, -3)
      out:insert(pandoc.Span(inner, {class = 'mark'}))
      i = stop + 1
    else
      out:insert(el); i = i + 1
    end
  end
  return out
end

-- pair the tags of one list and wrap what lies between; `fg` and `bg` are the colours around it
local function tags(list, fg, bg)
  local out = pandoc.Inlines({})
  local i = 1
  while i <= #list do
    local el = list[i]
    local t = tag_of(el)
    if t and t.name == 'br' and not t.close then
      out:insert(pandoc.LineBreak()); i = i + 1
    elseif t and MEDIA[t.name] then
      -- a frame, a video, an object or a picture that is still a tag loads nothing: a web address is a link, the words inside stay (DOCX-028)
      warn('media')
      local src = not t.close and (attr(t.rest, 'src') or attr(t.rest, 'data'))
      if src and is_web(src) then
        local addr = src:find('^//') and ('https:' .. src) or src
        out:insert(pandoc.Link({pandoc.Str(attr(t.rest, 'title') or addr)}, addr))
      end
      i = i + 1
    elseif t and not t.close then
      local depth, stop = 0, nil
      for j = i + 1, #list do
        local u = tag_of(list[j])
        if u and u.name == t.name then
          if not u.close then depth = depth + 1
          elseif depth == 0 then stop = j; break
          else depth = depth - 1 end
        end
      end
      if stop then
        local middle = pandoc.Inlines({})
        for j = i + 1, stop - 1 do middle:insert(list[j]) end
        local nfg, nbg = fg, bg
        if t.name == 'span' and t.fg then nfg = t.fg end
        if t.name == 'mark' then nbg = t.bg end
        middle = tags(middle, nfg, nbg)
        if t.name == 'script' or t.name == 'style' then
          -- what is between the tags is no text (DOCX-028)
        elseif t.name == 'a' and t.href then out:insert(pandoc.Link(middle, t.href))
        elseif t.name == 'u' or t.name == 'ins' then out:insert(pandoc.Underline(middle))
        elseif t.name == 'sub' then out:insert(pandoc.Subscript(middle))
        elseif t.name == 'sup' then out:insert(pandoc.Superscript(middle))
        elseif t.name == 's' or t.name == 'del' or t.name == 'strike' then out:insert(pandoc.Strikeout(middle))
        elseif t.name == 'b' or t.name == 'strong' then out:insert(pandoc.Strong(middle))
        elseif t.name == 'i' or t.name == 'em' then out:insert(pandoc.Emph(middle))
        elseif nfg ~= fg or (nbg ~= bg and nbg ~= YELLOW) then
          -- a colour of its own: the style of both colours (a yellow background stays Word's highlight)
          local sbg = nbg ~= YELLOW and nbg or nil
          local span = pandoc.Span(middle, {['custom-style'] = colour_style(nfg, sbg)})
          if nbg == YELLOW and bg ~= YELLOW then span = pandoc.Span({span}, {class = 'mark'}) end
          out:insert(span)
        elseif nbg == YELLOW and bg ~= YELLOW then
          out:insert(pandoc.Span(middle, {class = 'mark'}))
        else
          out:extend(middle)
        end
        i = stop + 1
      else
        i = i + 1 -- a tag without its end is left out, like any HTML Word cannot show
      end
    elseif t then
      i = i + 1 -- a stray closing tag
    else
      out:insert(el); i = i + 1
    end
  end
  return out
end

local function inlines(list)
  local out = pandoc.Inlines({})
  local i = 1
  while i <= #list do
    local el = list[i]
    if el.t == 'Str' and el.text:sub(-1) == '!' and is_wikilink(list[i + 1]) then
      if #el.text > 1 then out:insert(pandoc.Str(el.text:sub(1, -2))) end
      out:insert(embed(list[i + 1])); i = i + 2
    elseif is_wikilink(el) then
      out:insert(wikilink(el)); i = i + 1
    elseif el.t == 'SoftBreak' then
      -- a new line inside a paragraph is a line of its own in Word too (IMP-037)
      out:insert(pandoc.LineBreak()); i = i + 1
    else
      out:insert(el); i = i + 1
    end
  end
  return tags(marks(out))
end

-- the wrapper lines of an alignment (PDF-028) and a page-break marker (PDF-020)
local function align_open(b)
  if b.t ~= 'RawBlock' or b.format ~= 'html' then return nil end
  local a = b.text:match('^%s*<[dD][iI][vV]%s+[aA][lL][iI][gG][nN]%s*=%s*["\'](%a+)["\']%s*>%s*$')
  a = a and lower(a)
  if a == 'center' or a == 'right' or a == 'justify' or a == 'left' then return a end
  return nil
end
local function align_close(b)
  return b.t == 'RawBlock' and b.format == 'html' and b.text:match('^%s*</%s*[dD][iI][vV]%s*>%s*$') ~= nil
end
local function page_break(b)
  if b.t ~= 'RawBlock' or b.format ~= 'html' then return false end
  local style = b.text:match('^%s*<[dD][iI][vV]%s+[sS][tT][yY][lL][eE]%s*=%s*["\']([^"\']*)["\']%s*>%s*</[dD][iI][vV]>%s*$')
  if not style then return false end
  style = lower(style):gsub('%s', '')
  for _, p in ipairs({'page-break-after:always', 'page-break-before:always', 'break-after:page', 'break-before:page'}) do
    if style:find(p, 1, true) then return true end
  end
  return false
end
local BREAK = '<w:p><w:r><w:br w:type="page"/></w:r></w:p>'
-- Word's `w:jc` for an alignment of the wrapper
local JC = {center = 'center', right = 'right', justify = 'both', left = 'left'}
local function mark_align(b, a)
  if b.t == 'Para' or b.t == 'Plain' or b.t == 'Header' then
    b.content:insert(1, pandoc.RawInline('openxml', '<w:bookmarkStart w:id="0" w:name="_shale_jc_' .. JC[a] .. '"/><w:bookmarkEnd w:id="0"/>'))
  end
  return b
end

-- a picture alone in its paragraph
local function lone_image(b)
  return b and (b.t == 'Para' or b.t == 'Plain') and #b.content == 1 and b.content[1].t == 'Image'
end
-- an italic paragraph: the caption the import writes below a picture
local function caption(b)
  if not b or b.t ~= 'Para' then return nil end
  local c = pandoc.Inlines({})
  for _, i in ipairs(b.content) do
    if i.t == 'Emph' then c:extend(i.content)
    elseif i.t == 'Space' and #c > 0 then c:insert(i)
    else return nil end
  end
  if #c == 0 then return nil end
  return c
end

-- the comment line the Word import writes above a list that Word numbers with letters or roman numerals
-- (IMP-077, DOCX-024): `<!-- shale-list lower-alpha -->`, then the ordered list, whose style it is
local LIST_STYLES = {['lower-alpha'] = 'LowerAlpha', ['upper-alpha'] = 'UpperAlpha', ['lower-roman'] = 'LowerRoman', ['upper-roman'] = 'UpperRoman'}
local function list_style(b)
  if b.t ~= 'RawBlock' or b.format ~= 'html' then return nil end
  return LIST_STYLES[b.text:match('^<!%-%-%s*shale%-list%s+([%a%-]+)%s*%-%->%s*$') or '']
end

-- HTML blocks (DOCX-028, #1453). CommonMark reads a line that starts with a block tag (`<p>`, `<div>`, `<center>`, `<table>`,
-- `<h1>` …), or a tag alone on its line, and everything below it up to the next blank line as one raw HTML block, which
-- pandoc's docx writer drops with all the words in it. Each such block is written again as Markdown here, with the tags taken
-- off, and read by pandoc's Markdown reader (never its HTML reader: that one fetches the address of an `<iframe>`), so that
-- every later step (the pictures and links of DOCX-023 and SEC-095, the marks of the filter) sees the result. What Shale
-- writes itself stays as it is: the wrapper lines of an alignment, the page break, the markers of a list.
-- What could not be kept is told to Shale by fixed keys (one line each) in a file of the work folder; no text of the note goes in it.

-- the reader of the note (`docx_export::READER`, a test keeps the two the same)
local READER = 'commonmark+pipe_tables+strikeout+footnotes+tex_math_dollars+fenced_divs+wikilinks_title_after_pipe+autolink_bare_uris+task_lists'
-- The pieces of a text: text, and tags. A tag is `<name …>` or `</name>`: its `>` is the first one that is not in a quoted value; a `<`
-- that starts no tag (`a < b`) is text. Comments, `<?…?>` and declarations are pieces of their own. The scan goes from the left once: a
-- tag is looked for from its `<` to its `>`, and when that fails (no closing quote, no `>`) it is remembered, so that text full of `<` and
-- quotes is not searched again and again.
local function scan(s, ticks_are_text)
  local out, n = {}, #s
  local lower = ascii_lower(s)
  local i, tstart = 1, 1
  -- what was looked for to the end of the text and not found, never again: `no_end['-->']`, a quote, `</script`
  local no_gt, no_quote, no_end = false, {}, {}
  local function find_end(mark, from, haystack)
    if no_end[mark] then return nil end
    local a, b = (haystack or s):find(mark, from, true)
    if not a then no_end[mark] = true end
    return a, b
  end
  local function text_to(j)
    if j >= tstart then out[#out + 1] = {text = s:sub(tstart, j)} end
  end
  -- the end of the code span that a run of `len` backticks opens: the next run of as many. With none, the backticks are text.
  local function code_end(from, len)
    local key = '`' .. len
    if no_end[key] then return nil end
    local p = from
    while true do
      local a, b = s:find('`+', p)
      if not a then no_end[key] = true; return nil end
      if b - a + 1 == len then return b end
      p = b + 1
    end
  end
  while i <= n and not no_gt do
    local lt = s:find(ticks_are_text and '<' or '[<`]', i)
    if not lt then break end
    if s:byte(lt) == 96 then
      -- a code span is written as it is: no tag in it is one
      local len = #s:match('^`+', lt)
      local e = code_end(lt + len, len)
      i = e and e + 1 or lt + len
      goto continue
    end
    local tok, last
    if s:sub(lt, lt + 3) == '<!--' then
      local _, e = find_end('-->', lt + 4)
      if e then tok, last = {kind = 'skip'}, e else tok, last = {kind = 'skip', unclosed = true}, lt + 3 end
    elseif s:sub(lt + 1, lt + 1) == '?' then
      local _, e = find_end('?>', lt + 2)
      if e then tok, last = {kind = 'skip'}, e else tok, last = {kind = 'skip', unclosed = true}, lt + 1 end
    elseif s:sub(lt + 1, lt + 1) == '!' then
      local e = s:find('>', lt + 2, true)
      if e then tok, last = {kind = 'skip'}, e end
    else
      local slash = s:sub(lt + 1, lt + 1) == '/'
      local ns = lt + (slash and 2 or 1)
      local name = s:match('^%a[%w%-]*', ns)
      if name then
        local p = ns + #name
        while true do
          local q = s:find('[>"\']', p)
          if not q then no_gt = true; break end
          local c = s:sub(q, q)
          if c == '>' then
            local raw = s:sub(lt, q)
            tok = {kind = 'tag', name = ascii_lower(name), close = slash, raw = raw, attrs = s:sub(ns + #name, q - 1), selfclosing = s:sub(q - 1, q - 1) == '/'}
            last = q
            break
          end
          if no_quote[c] then break end
          local e = s:find(c, q + 1, true)
          if not e then no_quote[c] = true; break end
          p = e + 1
        end
      end
    end
    if tok and tok.kind == 'tag' and not tok.close and (tok.name == 'script' or tok.name == 'style') and not tok.selfclosing then
      -- what is between the tags is no text: gone with them; with no end tag, the part before the first blank line
      local c = find_end('</' .. tok.name, last + 1, lower)
      local e = c and lower:find('>', c, true)
      if e then
        tok, last = {kind = 'skip'}, e
      else
        local b = s:find('\n[ \t]*\n', last + 1)
        tok, last = {kind = 'skip', unclosed = true}, b or n
      end
    elseif tok and tok.kind == 'tag' and not tok.close and tok.name == 'pre' then
      local c = find_end('</pre', last + 1, lower)
      local e = c and lower:find('>', c, true)
      tok.code = s:sub(last + 1, (c or n + 1) - 1)
      tok.unclosed = not e
      last = e or n
    end
    if tok then
      text_to(lt - 1)
      out[#out + 1] = tok
      i, tstart = last + 1, last + 1
    else
      i = lt + 1
    end
    ::continue::
  end
  text_to(n)
  return out
end

-- the alignment a tag asks for: `<center>`, `align="…"` or `style="text-align: …"`
local function alignment(tok)
  if tok.name == 'center' then return 'center' end
  local a = attr(tok.attrs, 'align')
  a = a and ascii_lower(a)
  if not a then
    local st = attr(tok.attrs, 'style')
    a = st and ascii_lower(st):match('text%-align%s*:%s*(%a+)')
  end
  if a and ALIGNS[a] then return a end
  if a then warn('layout') end
  return nil
end

local function new_state()
  return {out = {}, stack = {}, lists = {}, cells = 0, heading = false, anchors = {}, structural = true, fresh_item = false, pending_br = 0, in_text = false}
end

local function emit(st, s)
  st.out[#st.out + 1] = s
  if s:find('%S') then st.fresh_item = false end
end

-- the indentation of what follows inside the item of the lists that are open: the width of their markers
local function cont(st)
  local n = 0
  for _, w in ipairs(st.lists) do n = n + w end
  return string.rep(' ', n)
end

-- the break between two blocks; in an item it is followed by the indentation of the item's text, and right after the marker of an
-- item there is none (an item that starts with a blank line is empty)
local function para(st)
  if st.fresh_item then return '' end
  return '\n\n' .. cont(st)
end

-- The `<br>` that were seen since the last words are kept back: they are written before the next words (a break at the end of a
-- paragraph, before a block tag or alone in one is none: a backslash at the end of a paragraph would be text). In a heading a break is a blank.
local function flush_br(st)
  local n = st.pending_br
  st.pending_br = 0
  st.in_text = true
  if n == 0 then return end
  if st.heading then
    emit(st, ' ')
  else
    -- as the tag, which `inlines` reads: after a line break, words such as `- x`, `1. x` or `# x` would start a block of their own
    emit(st, string.rep('<br>', n))
  end
end

-- `text` with every line after the first indented as the text of the item is
local function indented(st, text) return (text:gsub('\n', '\n' .. cont(st))) end

-- the end of the block tags that are open: the wrappers of an alignment are closed
local function close_to(st, name)
  for j = #st.stack, 1, -1 do
    if st.stack[j].name == name then
      for k = #st.stack, j, -1 do
        if st.stack[k].aligned then emit(st, para(st) .. '</div>' .. para(st)) end
        st.stack[k] = nil
      end
      return
    end
  end
end

local function media(st, tok)
  warn('media')
  if tok.close then return end
  local src = attr(tok.attrs, 'src') or attr(tok.attrs, 'data')
  if src and is_web(src) then
    local addr = src:find('^//') and ('https:' .. src) or src
    flush_br(st)
    emit(st, '[' .. esc(attr(tok.attrs, 'title') or addr) .. '](' .. address(addr) .. ')')
  end
end

local function anchor(st, tok)
  if tok.close then
    local href = table.remove(st.anchors)
    if href then emit(st, '](' .. address(href) .. ')') end
  elseif not tok.selfclosing then
    local href = attr(tok.attrs, 'href')
    st.anchors[#st.anchors + 1] = href or false
    if href then
      flush_br(st)
      emit(st, '[')
    end
  end
end

local function list_tag(st, tok)
  local name = tok.name
  if name == 'li' then
    if tok.close then return end
    local indent = 0
    for k = 1, #st.lists - 1 do indent = indent + st.lists[k] end
    local width = st.lists[#st.lists]
    emit(st, '\n' .. string.rep(' ', indent) .. (width == 3 and '1. ' or '- '))
    st.fresh_item = true
  elseif tok.close then
    if #st.lists > 0 then st.lists[#st.lists] = nil end
    st.fresh_item = false
    emit(st, para(st))
  else
    emit(st, #st.lists == 0 and '\n\n' or '\n')
    st.lists[#st.lists + 1] = name == 'ol' and 3 or 2
  end
end

local function table_tag(st, tok)
  warn('table')
  local name = tok.name
  if name == 'td' or name == 'th' then
    if not tok.close then
      if st.cells > 0 then emit(st, ' | ') end
      st.cells = st.cells + 1
    end
  else
    st.cells = 0
    emit(st, para(st))
  end
end

local function block_tag(st, tok)
  local name = tok.name
  if tok.close then
    if name:find('^h%d$') then st.heading = false end
    close_to(st, name)
    emit(st, para(st))
    return
  end
  if LAYOUT[name] then warn('layout') end
  local a = alignment(tok)
  if a then emit(st, para(st) .. '<div align="' .. a .. '">') end
  emit(st, para(st))
  local level = tonumber(name:match('^h(%d)$') or '')
  if level then
    emit(st, string.rep('#', level) .. ' ')
    st.heading = true
  end
  if not tok.selfclosing then st.stack[#st.stack + 1] = {name = name, aligned = a ~= nil} end
end

-- one tag written; true when it is one that ends a paragraph or a line (the blanks after it are no text)
local function tag(st, tok)
  local name = tok.name
  if KEEP[name] then
    flush_br(st)
    emit(st, tok.raw)
  elseif name == 'br' then
    -- a break before any words of the paragraph is none
    if st.in_text then st.pending_br = st.pending_br + 1 end
  elseif name == 'hr' then
    st.pending_br, st.in_text = 0, false
    emit(st, para(st) .. '* * *' .. para(st))
    return true
  elseif MEDIA[name] then
    media(st, tok)
  elseif name == 'a' then
    anchor(st, tok)
  elseif name == 'ul' or name == 'ol' or name == 'li' then
    st.pending_br, st.in_text = 0, false
    list_tag(st, tok)
    return true
  elseif name == 'table' or name == 'tr' or name == 'td' or name == 'th' then
    st.pending_br, st.in_text = 0, false
    table_tag(st, tok)
    return true
  elseif BLOCK[name] then
    st.pending_br, st.in_text = 0, false
    block_tag(st, tok)
    return true
  end
  -- any other tag (`font`, `small`, `code`, `label` …) is left out; its words stay
  return false
end

local function fence_of(code)
  local longest = 0
  for run in code:gmatch('`+') do longest = math.max(longest, #run) end
  return string.rep('`', math.max(3, longest + 1))
end

-- the characters that the entities in `s` stand for (`&lt;`, `&#233;`), as pandoc's Markdown reader reads each one; an entity it does
-- not know stays as written
local entities = {}
local function decode(s)
  return (s:gsub('&#?%w+;', function(e)
    if entities[e] == nil then
      local text = pandoc.utils.stringify(pandoc.read(e, 'commonmark'))
      entities[e] = text ~= '' and text or e
    end
    return entities[e]
  end))
end

-- the text of `s` with its tags off, as written
local function plain(s)
  local t = {}
  for _, tok in ipairs(scan(s, true)) do
    if tok.text then
      t[#t + 1] = tok.text
    elseif tok.kind == 'skip' and tok.unclosed then
      warn('unclosed')
    end
  end
  return table.concat(t)
end

-- the lines of `s` in runs: fenced code (kept as written, no tag in it is one) and the rest
local function segments(s)
  local out, cur, fence = {}, {}, nil
  local function flush(fenced)
    if #cur > 0 then out[#out + 1] = {fenced = fenced, text = table.concat(cur, '\n')} end
    cur = {}
  end
  for line in (s .. '\n'):gmatch('([^\n]*)\n') do
    if fence then
      cur[#cur + 1] = line
      local closing = line:match('^ ? ? ?([`~]+)%s*$')
      if closing and closing:sub(1, 1) == fence:sub(1, 1) and #closing >= #fence then
        flush(true)
        fence = nil
      end
    else
      local mark = line:match('^ ? ? ?([`~][`~][`~]+)')
      if mark then
        flush(false)
        fence = mark
      end
      cur[#cur + 1] = line
    end
  end
  flush(fence ~= nil)
  return out
end

-- one piece of text or tag of a run written
local function piece(st, tok)
  if tok.text then
    local t = tok.text
    if not t:find('%S') and (st.structural or st.pending_br > 0) then
      -- the blanks between two structural tags, or after a break, are no text
    else
      -- the blanks and the one newline after a break are no text either
      if st.pending_br > 0 then t = t:gsub('^[ \t]*\r?\n?[ \t]*', '') end
      if st.heading then t = t:gsub('%s*\n%s*', ' ') end
      if t:find('%S') then
        flush_br(st)
        st.structural = false
      end
      emit(st, t)
    end
  elseif tok.kind == 'skip' then
    if tok.unclosed then warn('unclosed') end
  elseif tok.code then
    -- `<pre>`: a code block with its text as written, the tags off
    local code = decode(plain(tok.code)):gsub('^\n', ''):gsub('\n$', '')
    if tok.unclosed then warn('unclosed') end
    local f = fence_of(code)
    st.pending_br, st.in_text = 0, false
    emit(st, para(st) .. f .. '\n' .. cont(st) .. indented(st, code) .. '\n' .. cont(st) .. f .. para(st))
    st.structural = true
  else
    st.structural = tag(st, tok)
  end
end

-- the Markdown of a text with its tags
local function markdown(s)
  local st = new_state()
  for _, run in ipairs(segments(s)) do
    if run.fenced then
      st.pending_br, st.in_text = 0, false
      emit(st, '\n' .. cont(st) .. indented(st, run.text) .. '\n')
      st.structural = true
    else
      for _, tok in ipairs(scan(run.text)) do piece(st, tok) end
    end
  end
  for _ = 1, #st.anchors do
    local href = table.remove(st.anchors)
    if href then emit(st, '](' .. address(href) .. ')') end
  end
  -- a tag with an alignment that the block ends before it is closed: the alignment is lost for what follows (a block ends at a blank line)
  for k = #st.stack, 1, -1 do
    if st.stack[k].aligned then
      warn('layout')
      emit(st, para(st) .. '</div>' .. para(st))
    end
  end
  return table.concat(st.out)
end

-- The indentation of the lines of a block must not make code of text (four columns do): it is taken off, except for the lines of a
-- list (a marker, and what is indented below one), and fenced code keeps every line as it is.
local function dedent(s)
  local out, fence, in_list = {}, nil, false
  for raw in (s .. '\n'):gmatch('([^\n]*)\n') do
    local line = raw
    -- a fence may stand after the marker of a list item, and indented as the item's text is
    local mark = line:match('^ ? ? ?([`~][`~][`~]+)') or (in_list and line:match('^%s*([`~][`~][`~]+)'))
      or line:match('^%s*[-*+]%s+([`~][`~][`~]+)') or line:match('^%s*%d+[.)]%s+([`~][`~][`~]+)')
    if fence then
      out[#out + 1] = line
      local closing = line:match('^%s*([`~]+)%s*$')
      if closing and closing:sub(1, 1) == fence:sub(1, 1) and #closing >= #fence then fence = nil end
    elseif mark then
      fence = mark
      out[#out + 1] = in_list and line or (line:gsub('^%s+', ''))
    elseif not line:find('%S') then
      out[#out + 1] = ''
    else
      local marker = line:find('^%s*[-*+]%s') or line:find('^%s*%d+[.)]%s')
      local columns = #line:match('^%s*'):gsub('\t', '    ')
      if columns == 0 then
        in_list = marker ~= nil
      elseif not in_list then
        line = line:gsub('^%s+', '')
        in_list = (line:find('^[-*+]%s') or line:find('^%d+[.)]%s')) ~= nil
      end
      out[#out + 1] = line
    end
  end
  return table.concat(out, '\n')
end

-- the label of a link reference as pandoc compares it: no case, one blank for any run of blanks
local function ref_key(label) return (ascii_lower(label):gsub('%s+', ' '):gsub('^ ', ''):gsub(' $', '')) end

-- the lines of the note itself: where a footnote or a link reference that a block uses is defined (a block is read apart, and
-- pandoc drops a definition that nothing uses, silently). A footnote is its line and everything that belongs to it as pandoc reads it:
-- the lines below it up to a blank line (a line that is not indented is a lazy continuation), and after a blank line the indented
-- lines, as paragraphs of the footnote. What is in fenced code is no definition.
local definitions
local function source_definitions()
  if definitions then return definitions end
  definitions = {notes = {}, refs = {}}
  local ok, text = pcall(function()
    local name = PANDOC_STATE and PANDOC_STATE.input_files and PANDOC_STATE.input_files[1]
    local f = name and io.open(name, 'r')
    if not f then return nil end
    local all = f:read('a')
    f:close()
    return all
  end)
  if not (ok and text) then return definitions end
  local lines = {}
  for line in (text .. '\n'):gmatch('([^\n]*)\n') do lines[#lines + 1] = (line:gsub('\r$', '')) end
  local fence, i, n = nil, 1, #lines
  while i <= n do
    local line = lines[i]
    local label = not fence and line:match('^%[%^([^%]%s]+)%]:')
    if fence then
      local closing = line:match('^ ? ? ?([`~]+)%s*$')
      if closing and closing:sub(1, 1) == fence:sub(1, 1) and #closing >= #fence then fence = nil end
      i = i + 1
    elseif line:match('^ ? ? ?[`~][`~][`~]+') then
      fence = line:match('^ ? ? ?([`~][`~][`~]+)')
      i = i + 1
    elseif label then
      local def, j = {line}, i + 1
      while j <= n do
        local l = lines[j]
        if not l:find('%S') then
          -- blank lines belong to the footnote when an indented line follows them
          local k = j + 1
          while k <= n and not lines[k]:find('%S') do k = k + 1 end
          if k > n or not (lines[k]:find('^    ') or lines[k]:find('^\t')) then break end
          for m = j, k do def[#def + 1] = lines[m] end
          j = k + 1
        elseif l:find('^%[%^[^%]%s]+%]:') or l:find('^ ? ? ?%[[^%]]+%]:%s*%S') or l:find('^ ? ? ?[`~][`~][`~]') then
          break
        else
          def[#def + 1] = l
          j = j + 1
        end
      end
      if not definitions.notes[label] then definitions.notes[label] = table.concat(def, '\n') end
      i = j
    else
      local ref = line:match('^ ? ? ?%[([^%]^][^%]]*)%]:%s*%S')
      if ref and not definitions.refs[ref_key(ref)] then definitions.refs[ref_key(ref)] = line end
      i = i + 1
    end
  end
  return definitions
end

-- The text of the definition of the footnote `label`. Word has no footnote in a footnote, and pandoc's reader makes a mark inside a
-- definition an empty text, so the text of a footnote that another one uses is written into the definition of that one, in parentheses
-- (a label that is being written, a cycle, stays as it is).
local function note_text(defs, label, active)
  local def = defs.notes[label]
  active[label] = true
  local text = def:gsub('%[%^([^%]%s]+)%]', function(inner)
    if active[inner] or not defs.notes[inner] then return nil end
    local body = note_text(defs, inner, active):gsub('^%[%^[^%]%s]+%]:%s*', ''):gsub('%s+', ' ')
    return ' (' .. body .. ')'
  end, 1000)
  active[label] = nil
  return text
end

-- `s` with the definitions of the footnotes and link references that it uses after it, to be read with it; a mark with no definition
-- is a warning
local function with_definitions(s)
  if not s:find('[', 1, true) then return s end
  local defs, extra = source_definitions(), {}
  local seen_notes, seen_refs = {}, {}
  for label in s:gmatch('%[%^([^%]%s]+)%]') do
    if not seen_notes[label] then
      seen_notes[label] = true
      if defs.notes[label] then
        extra[#extra + 1] = note_text(defs, label, {})
      elseif not s:find('[^' .. label .. ']:', 1, true) then
        warn('footnote')
      end
    end
  end
  for label in s:gmatch('%[([^%]%[]+)%]') do
    local key = ref_key(label)
    if label:sub(1, 1) ~= '^' and not seen_refs[key] then
      seen_refs[key] = true
      if defs.refs[key] then extra[#extra + 1] = defs.refs[key] end
    end
  end
  if #extra == 0 then return s end
  return s .. '\n\n' .. table.concat(extra, '\n\n')
end

-- what Shale writes itself into the text, and the filter reads: it is no HTML of the person
local function shale_line(b)
  return align_open(b) ~= nil or align_close(b) or page_break(b) or list_style(b) ~= nil
    or b.text:match('^%s*<!%-%-%s*shale%-list%s*%-%->%s*$') ~= nil
end

-- the last resort: the words of a raw block that came back from the second read, as paragraphs
local function words_only(b)
  local out = pandoc.Blocks({})
  for chunk in (decode(plain(b.text)) .. '\n\n'):gmatch('(.-)\n%s*\n') do
    local para = chunk:gsub('%s+', ' '):gsub('^ ', ''):gsub(' $', '')
    if para ~= '' then out:insert(pandoc.Para({pandoc.Str(para)})) end
  end
  warn('layout')
  return out
end

local function html_block(b)
  if b.format ~= 'html' or shale_line(b) then return nil end
  local text = b.text
  if text:find('<![CDATA[', 1, true) then text = text:gsub('<!%[CDATA%[', ''):gsub('%]%]>', '') end
  text = with_definitions(dedent(markdown(text)))
  if not text:find('%S') then return pandoc.Blocks({}) end
  local doc = pandoc.read(text, READER)
  -- the invariant: no HTML of the person is left; what comes back as a raw block again is only its words
  doc = doc:walk{RawBlock = function(r)
    if r.format == 'html' and not shale_line(r) then return words_only(r) end
    return nil
  end}
  return doc.blocks
end

local function blocks(list)
  local out = pandoc.Blocks({})
  -- the alignments that are open: the last one is the alignment of what follows, and a wrapper inside another one goes back to the
  -- outer one at its closing line
  local aligns = {}
  local i = 1
  while i <= #list do
    local b = list[i]
    local a = align_open(b)
    if a then
      -- an opening line counts when its closing line follows (PDF-028); another opening line before it must be closed first
      local depth, closed = 0, false
      for j = i + 1, #list do
        if align_open(list[j]) then
          depth = depth + 1
        elseif align_close(list[j]) then
          if depth == 0 then closed = true; break end
          depth = depth - 1
        end
      end
      if closed then aligns[#aligns + 1] = a else warn('layout') end
      i = i + 1
    elseif #aligns > 0 and align_close(b) then
      aligns[#aligns] = nil; i = i + 1
    elseif list_style(b) and list[i + 1] and list[i + 1].t == 'OrderedList' then
      local l = list[i + 1]
      l.listAttributes = pandoc.ListAttributes(l.listAttributes.start, list_style(b), l.listAttributes.delimiter)
      out:insert(l); i = i + 2
    elseif page_break(b) then
      out:insert(pandoc.RawBlock('openxml', BREAK)); i = i + 1
    elseif lone_image(b) and caption(list[i + 1]) then
      local img = b.content[1]
      local words = caption(list[i + 1])
      img.caption = words -- the caption is the picture's alternative text too
      out:insert(pandoc.Figure({pandoc.Plain({img})}, {long = {pandoc.Plain(words)}}))
      i = i + 2
    else
      if #aligns > 0 then b = mark_align(b, aligns[#aligns]) end
      out:insert(b); i = i + 1
    end
  end
  return out
end

-- the thesis syntax (DOCX-014 to DOCX-016, ADR-0041): Shale wrote marks into the text, a private-use character
-- (U+E010 citation, U+E012 text, U+E013 figure caption, U+E014 bibliography, U+E015 table caption), the number of
-- an item of the data file that `-M shale-thesis=<file>` names, and U+E011. Here they become pandoc's own things.
local thesis = nil
local MARK = '(\238\128[\144\146\147\148\149])(%d*)\238\128\145'

local function words(s)
  local out = pandoc.Inlines({})
  for w in s:gmatch('%S+') do
    if #out > 0 then out:insert(pandoc.Space()) end
    out:insert(pandoc.Str(w))
  end
  return out
end

-- a group of citations: pandoc's Cite, which `--citeproc` formats (it replaces the words that stand in it)
local function cite(group)
  local cs, shown = {}, pandoc.Inlines({})
  for _, c in ipairs(group) do
    cs[#cs + 1] = pandoc.Citation(c.id, c.mode, words(c.prefix), words(c.suffix), 0, 0)
    if #shown > 0 then shown:insert(pandoc.Str(';')) end
    shown:insert(pandoc.Str('@' .. c.id))
  end
  return pandoc.Cite(shown, cs)
end

local function thesis_str(s)
  if not thesis or not s.text:find('\238\128', 1, true) then return nil end
  local out, at = pandoc.Inlines({}), 1
  while true do
    local a, b, open, n = s.text:find(MARK, at)
    if not a then break end
    if a > at then out:insert(pandoc.Str(s.text:sub(at, a - 1))) end
    if open == '\238\128\144' and thesis.cites[tonumber(n)] then
      out:insert(cite(thesis.cites[tonumber(n)]))
    elseif open == '\238\128\146' and thesis.texts[tonumber(n)] then
      out:extend(words(thesis.texts[tonumber(n)]))
    end
    at = b + 1
  end
  if at == 1 then return nil end
  if at <= #s.text then out:insert(pandoc.Str(s.text:sub(at))) end
  return out
end

local CAPTION = {['\238\128\147'] = 'Image Caption', ['\238\128\149'] = 'Table Caption'}
-- a paragraph that is only the mark of a caption (a paragraph of Word's caption style) or of the bibliography (pandoc's `refs`)
local function thesis_blocks(list)
  if not thesis then return nil end
  local out = pandoc.Blocks({})
  for _, b in ipairs(list) do
    local only = (b.t == 'Para' or b.t == 'Plain') and #b.content == 1 and b.content[1].t == 'Str' and b.content[1].text
    local a, e, open, n
    if only then a, e, open, n = only:find('^' .. MARK .. '$') end
    if a and CAPTION[open] and thesis.texts[tonumber(n)] then
      out:insert(pandoc.Div({pandoc.Para(words(thesis.texts[tonumber(n)]))}, pandoc.Attr('', {}, {['custom-style'] = CAPTION[open]})))
    elseif a and open == '\238\128\148' then
      out:insert(pandoc.Div({}, pandoc.Attr('refs')))
    else
      out:insert(b)
    end
  end
  return out
end

-- DOCX-023: a picture is a file of the vault (a path below it, no folder up, no address, no drive) or one of the
-- addresses Shale wrote itself; a picture of any other place (a local file, a web address) is only its words, so
-- pandoc never reads or fetches it
local function inside_vault(src)
  local s = src:gsub('%%(%x%x)', function(h) return string.char(tonumber(h, 16)) end):gsub('\\', '/')
  if s == '' or s:find('\0', 1, true) or s:find('^/') or s:find('^%a[%w+.%-]*:') then return false end
  for part in s:gmatch('[^/]+') do
    if part == '..' then return false end
  end
  return true
end

local function vet_image(img)
  if allowed[img.src] then
    -- a diagram's picture (MERM-013): Shale wrote its width, in inches, as the title of the image
    local w = img.title:match('^shale%-width=([%d.]+in)$')
    if w then
      img.attributes.width = w
      img.title = ''
      return img
    end
    return nil
  end
  if inside_vault(img.src) then
    -- DOCX-027: the width of an `<img>` tag, which Shale writes as the title of the picture; typed by a person, it can only set a width
    local size = img.title:match('^shale%-size=(%d+)$')
    if size then
      set_width(img.attributes, size)
      img.title = ''
      return img
    end
    return nil
  end
  local words = pandoc.utils.stringify(img.caption)
  if words == '' then words = img.src:match('([^/\\]+)$') or '' end
  return pandoc.Str(words)
end

-- SEC-095: a link goes to a web, mail or phone address or to a place in the file (`#…`); a link to a file, a share, a
-- script or any other scheme is only its words, so the Word file holds no hyperlink that Word would open as such
local function vet_link(link)
  -- control characters and spaces are no part of a scheme (a tab inside `javascript:` is ignored by the reader)
  local t = (link.target:gsub('[%c%s]', '')):lower()
  if t:find('^https?:') or t:find('^mailto:') or t:find('^tel:') or t:find('^#') then return nil end
  return link.content
end

-- the title block the import writes (IMP-042, IMP-046): a centred `#` heading at the very top, with an
-- italic line below it, becomes Word's Title and Subtitle
local function title(doc)
  local w = doc.meta['shale-text-width']
  text_width = w and tonumber(pandoc.utils.stringify(w)) or nil
  allowed = {}
  local list = doc.meta['shale-media']
  if list and list.t == 'MetaList' then
    for _, item in ipairs(list) do allowed[pandoc.utils.stringify(item)] = true end
  elseif list then
    allowed[pandoc.utils.stringify(list)] = true
  end
  local data = doc.meta['shale-thesis']
  thesis = data and dofile(pandoc.utils.stringify(data)) or nil
  local b = doc.blocks
  if not (b[1] and align_open(b[1]) == 'center' and b[2] and b[2].t == 'Header' and b[2].level == 1) then return nil end
  local sub = caption(b[3])
  local stop = sub and 4 or 3
  if not (b[stop] and align_close(b[stop])) then return nil end
  doc.meta.title = b[2].content
  if sub then doc.meta.subtitle = sub end
  local rest = pandoc.Blocks({})
  for i = stop + 1, #b do rest:insert(b[i]) end
  doc.blocks = rest
  return doc
end

return {
  {Pandoc = title},
  {RawBlock = html_block},
  {Blocks = thesis_blocks},
  {Str = thesis_str},
  {Inlines = inlines},
  {Blocks = blocks},
  {Image = vet_image},
  {Link = vet_link},
}
