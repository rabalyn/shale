-- Shale's docx import filter (IMP-037): turns pandoc's document into the Markdown Shale shows.
local function raw(s) return pandoc.RawInline('gfm', s) end

-- the vault-relative folder the pictures are extracted to (metadata `shale-media`, '/' separated)
local media = ''
-- the width of the text of the Word page in inches (metadata `shale-text-width`): a picture's width is a share of it
local text_width = 6.5
-- the editor's text column, in points, that the width of an embed `![[pic|360]]` is a share of (PDF-005)
local COLUMN = 720
-- the units of the sizes pandoc writes for a picture, in inches
local UNITS = {['in'] = 1, cm = 1 / 2.54, mm = 1 / 25.4, pt = 1 / 72, px = 1 / 96, pc = 1 / 6, emu = 1 / 914400}
local function inches(size)
  local n, unit = (size or ''):match('^%s*([%d.]+)%s*(%a*)%s*$')
  n = tonumber(n)
  if not n then return nil end
  local k = UNITS[unit == '' and 'px' or unit]
  return k and n * k or nil
end
-- pictures become Shale embeds with their vault-relative path, the picture's alternative text and its width as
-- the share of the text that it has in Word (IMP-037): `![[path|alt|360]]`, where 720 is the whole text
local function image(i)
  local src = i.src:gsub('^%./', '')
  if media ~= '' and not src:match('^%a+:') then src = media .. '/' .. src end
  local label = ''
  local alt = pandoc.utils.stringify(i.caption):gsub('[%[%]|%c]', ' '):gsub('%s+', ' '):gsub('^ ', ''):gsub(' $', '')
  -- words that are only digits would be read as a size
  if alt ~= '' and not alt:match('^%d+$') and not alt:match('^%d+[xX]%d+$') then label = '|' .. alt end
  local w = inches(i.attributes.width)
  if w and w > 0 and text_width > 0 then
    label = label .. '|' .. math.max(1, math.min(COLUMN, math.floor(w / text_width * COLUMN + 0.5)))
  end
  return raw('![[' .. src .. label .. ']]')
end
-- a list that Word numbers with letters or roman numerals keeps its numbering style in a comment line above it
-- (IMP-077): Markdown numbers it 1. 2. 3. and the line says how Word writes it; the Word export reads the line
local LIST_STYLES = {LowerAlpha = 'lower-alpha', UpperAlpha = 'upper-alpha', LowerRoman = 'lower-roman', UpperRoman = 'upper-roman'}
local function orderedlist(l)
  local style = LIST_STYLES[l.listAttributes.style]
  if not style then return nil end
  return {pandoc.RawBlock('html', '<!-- shale-list ' .. style .. ' -->'), l}
end
-- a picture with a caption: the picture, then the caption in italics
local function figure(f)
  local out = pandoc.Blocks(f.content)
  local cap = pandoc.utils.blocks_to_inlines(f.caption.long or {})
  if #cap > 0 then out:insert(pandoc.Para({pandoc.Emph(cap)})) end
  return out
end
-- headings that were bold in Word: plain heading text
local function header(h) h.content = h.content:walk({Strong = function(s) return s.content end}); return h end
-- highlight → Shale's ==mark==; small caps and other spans → their text
local function span(s)
  if s.classes:includes('mark') then local r = pandoc.Inlines({raw('==')}); r:extend(s.content); r:insert(raw('==')); return r end
  return s.content
end
local function div(d) return d.content end
-- a Word table of contents (IMP-043): pandoc flattens it to a short title paragraph followed by one paragraph per
-- entry, each only a link to a `#` target (a heading's id or a `_Toc…` bookmark), optionally with the page number
-- after it. Both exports make their own contents, so the run and its title go; this runs before `link` strips the links
local function toc_entry(b, ids)
  if b.t ~= 'Para' then return false end
  local first = b.content[1]
  if not first or first.t ~= 'Link' or first.target:sub(1, 1) ~= '#' then return false end
  local target = first.target:sub(2)
  if not (ids[target] or target:match('^_Toc')) then return false end
  for i = 2, #b.content do
    local t = b.content[i].t
    if t ~= 'Str' and t ~= 'Space' and t ~= 'SoftBreak' then return false end
  end
  return true
end
-- the title of a contents: a short paragraph of plain words
local function toc_title(b)
  if b.t ~= 'Para' or #pandoc.utils.stringify(b) > 60 then return false end
  for _, i in ipairs(b.content) do
    if i.t ~= 'Str' and i.t ~= 'Space' then return false end
  end
  return true
end
local function toc(doc)
  local ids = {}
  doc:walk({Header = function(h) if h.identifier ~= '' then ids[h.identifier] = true end end})
  local blocks, out, n = doc.blocks, pandoc.Blocks({}), 1
  while n <= #blocks do
    if toc_entry(blocks[n], ids) then
      local stop = n
      while blocks[stop + 1] and toc_entry(blocks[stop + 1], ids) do stop = stop + 1 end
      if stop > n then
        if #out > 0 and toc_title(out[#out]) then out:remove(#out) end
        n = stop + 1
      else out:insert(blocks[n]); n = n + 1 end
    else out:insert(blocks[n]); n = n + 1 end
  end
  doc.blocks = out
  return doc
end
-- links to places inside the Word file (table of contents, bookmarks) → their text
local function link(l) if l.target:sub(1, 1) == '#' then return l.content end end
-- math in Obsidian's form
local function math(m)
  if m.mathtype == 'DisplayMath' then return raw('$$' .. m.text .. '$$') end
  return raw('$' .. m.text .. '$')
end
-- tables with merged cells or several blocks in a cell: one line per cell, no spans, so the
-- table stays a pipe table (Shale's table editor) instead of HTML
local function flat(blocks)
  local out = pandoc.Inlines({})
  for idx, b in ipairs(blocks) do
    if idx > 1 then out:insert(raw('<br>')) end
    if b.t == 'BulletList' or b.t == 'OrderedList' then
      for j, item in ipairs(b.content) do
        if j > 1 then out:insert(raw('<br>')) end
        out:insert(pandoc.Str(b.t == 'BulletList' and '•' or (tostring(j) .. '.'))); out:insert(pandoc.Space())
        out:extend(pandoc.utils.blocks_to_inlines(item))
      end
    else out:extend(pandoc.utils.blocks_to_inlines({b}, {raw('<br>')})) end
  end
  return out
end
local function tbl(t)
  local function fix(rows)
    -- how many more rows a cell from above still covers, by column
    local covered = {}
    for _, row in ipairs(rows) do
      local cells = pandoc.List({})
      local col = 1
      local function fill()
        while (covered[col] or 0) > 0 do
          cells:insert(pandoc.Cell({})); covered[col] = covered[col] - 1; col = col + 1
        end
      end
      for _, c in ipairs(row.cells) do
        fill()
        local cols, rows_covered = c.col_span, c.row_span
        c.contents = {pandoc.Plain(flat(c.contents))}; c.col_span = 1; c.row_span = 1
        cells:insert(c)
        for k = 0, cols - 1 do
          if rows_covered > 1 then covered[col + k] = rows_covered - 1 end
        end
        col = col + 1
        for _ = 2, cols do cells:insert(pandoc.Cell({})); col = col + 1 end
      end
      fill()
      row.cells = cells
    end
  end
  fix(t.head.rows); for _, b in ipairs(t.bodies) do fix(b.body); fix(b.head) end; fix(t.foot.rows)
  t.colspecs = t.colspecs:map(function(cs) return {cs[1], nil} end)
  return t
end

-- a line break inside a paragraph: a plain new line (written with --wrap=preserve)
local function linebreak() return pandoc.SoftBreak() end
local function smallcaps(s) return s.content end
-- a definition list: the term in bold, then its definitions
local function deflist(dl)
  local out = pandoc.Blocks({})
  for _, item in ipairs(dl.content) do
    out:insert(pandoc.Para({pandoc.Strong(item[1])}))
    for _, d in ipairs(item[2]) do out:extend(d) end
  end
  return out
end
-- Word's Title and Subtitle styles end up in the metadata, which Markdown without a header drops:
-- the title becomes a `#` heading and the subtitle an italic paragraph below it (author and date are left out)
local function title(doc)
  local front = pandoc.Blocks({})
  local function inlines(m)
    if pandoc.utils.type(m) == 'Inlines' then return m end
    return pandoc.Inlines({pandoc.Str(pandoc.utils.stringify(m))})
  end
  if doc.meta.title then front:insert(pandoc.Header(1, inlines(doc.meta.title))) end
  if doc.meta.subtitle then front:insert(pandoc.Para({pandoc.Emph(inlines(doc.meta.subtitle))})) end
  if #front == 0 then return nil end
  front:extend(doc.blocks)
  doc.blocks = front
  return doc
end
return {
  {Meta = function(m)
    if m['shale-media'] then media = pandoc.utils.stringify(m['shale-media']) end
    local w = m['shale-text-width'] and tonumber(pandoc.utils.stringify(m['shale-text-width']))
    if w and w > 0 then text_width = w end
  end},
  {Pandoc = toc},
  {Figure = figure, Table = tbl, DefinitionList = deflist},
  {Image = image, OrderedList = orderedlist, Header = header, Span = span, SmallCaps = smallcaps, Div = div, Link = link, Math = math, LineBreak = linebreak},
  {Pandoc = title},
}
