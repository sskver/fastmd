//! fastmd - pragmatic markdown -> html.
//!
//! Two-stage design, no AST: a line-based block scanner dispatches to
//! handlers, and an inline pass rewrites each text span straight into the
//! output buffer.

mod entities;
mod html;
mod inline;
mod refs;

use inline::escape_html_to;
pub use inline::escape_html;

/// Convert markdown to html.
pub fn to_html(src: &str) -> String {
    to_html_opt(src, &Options::default())
}

#[derive(Default, Clone, Copy)]
pub struct Options {
    /// strip a leading `---` YAML front matter block (not CommonMark, but
    /// every static site generator uses it)
    pub front_matter: bool,
}

/// Convert markdown to html with options.
pub fn to_html_opt(src: &str, opt: &Options) -> String {
    // one pass over the input fixes up everything the rest of the pipeline
    // refuses to special-case (skipped entirely when none of it is present,
    // which is the overwhelmingly common case):
    // - CommonMark counts both \r\n and a lone \r as line endings, so
    //   normalize to \n
    // - spec 2.3 "insecure characters": NUL becomes U+FFFD
    // - the control bytes used for internal line markers are escaped: a
    //   literal \x01 at the start of a line becomes \x01\x02, a literal
    //   \x02 \x01\x03, and a lone leading \x01 in an internal buffer is
    //   then unambiguously a lazy-continuation marker (removed again by
    //   `unmark` at the end)
    let b0 = src.as_bytes();
    let needs = inline::simd_find(b0, 0, [b'\r', 0, 1, 2]) < b0.len();
    let esc = inline::simd_find(b0, 0, [1, 2]) < b0.len();
    let owned;
    let bytes = if needs {
        let mut v = Vec::with_capacity(src.len());
        let mut i = 0;
        while i < b0.len() {
            match b0[i] {
                b'\r' => {
                    v.push(b'\n');
                    i += 1;
                    if i < b0.len() && b0[i] == b'\n' {
                        i += 1;
                    }
                }
                0 => {
                    v.extend_from_slice("\u{FFFD}".as_bytes());
                    i += 1;
                }
                1 => {
                    v.push(1);
                    v.push(2);
                    i += 1;
                }
                2 => {
                    v.push(1);
                    v.push(3);
                    i += 1;
                }
                c => {
                    v.push(c);
                    i += 1;
                }
            }
        }
        owned = v;
        &owned[..]
    } else {
        b0
    };
    let body = if opt.front_matter {
        skip_front_matter(bytes).unwrap_or(bytes)
    } else {
        bytes
    };
    // SAFETY: `body` borrows `src`, which outlives the converter and the
    // owned output, so extending the lifetime to 'static is sound here
    let doc: &'static [u8] = unsafe { std::mem::transmute(body) };
    let mut c = Converter::new(src.len() + src.len() / 2, refs::Map::default(), doc);
    // the full definition scan is lazy: it only runs if blocks() meets a
    // reference it cannot resolve from definitions it has already consumed
    c.scanned = !may_have_defs(body);
    c.blocks(body, 0);
    if esc {
        unmark(&mut c.out);
    }
    c.out
}

/// reverse the input escaping: \x01\x02 -> \x01, \x01\x03 -> \x02.
/// a lone leading \x01 (a lazy marker that reached the top level) is
/// dropped. destinations are the one place these bytes get
/// percent-encoded before this pass runs, so refs::unescape_into folds
/// the pairs back at encoding time instead - output text only ever
/// carries the raw pairs
fn unmark(out: &mut String) {
    let bytes = std::mem::take(out).into_bytes();
    let mut v = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 1 && i + 1 < bytes.len() {
            match bytes[i + 1] {
                2 => {
                    v.push(1);
                    i += 2;
                    continue;
                }
                3 => {
                    v.push(2);
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        // a top-level line-start \x01 with no escape byte behind it is a
        // leaked lazy marker
        if bytes[i] == 1 && (i == 0 || bytes[i - 1] == b'\n') {
            i += 1;
            continue;
        }
        v.push(bytes[i]);
        i += 1;
    }
    *out = String::from_utf8(v).expect("output was valid utf8");
}

/// a leading lone \x01 (not \x01\x02 / \x01\x03, which are escaped literal
/// control bytes) marks a lazy continuation line in internal buffers
fn strip_lazy_marker(line: &[u8]) -> (&[u8], bool) {
    if line.first() == Some(&1) && !matches!(line.get(1), Some(&2) | Some(&3)) {
        (&line[1..], true)
    } else {
        (line, false)
    }
}

/// if the document opens with a `---` line that is later closed by another
/// `---` (or `...`), return the bytes past the closing line
fn skip_front_matter(src: &[u8]) -> Option<&[u8]> {
    if !src.starts_with(b"---\n") && !src.starts_with(b"---\r\n") && src != b"---" {
        return None;
    }
    let mut pos = line_end(src, 0);
    if pos < src.len() {
        pos += 1;
    }
    while pos < src.len() {
        let le = line_end(src, pos);
        let line = src[pos..le].trim_ascii_end();
        if line == b"---" || line == b"..." {
            return Some(if le < src.len() { &src[le + 1..] } else { &src[le..] });
        }
        pos = if le < src.len() { le + 1 } else { le };
    }
    None // unterminated: not front matter
}

/// is there a `]` followed by `:` anywhere?
fn may_have_defs(src: &[u8]) -> bool {
    let mut i = inline::simd_find(src, 0, [b']'; 1]);
    while i + 1 < src.len() {
        if src[i + 1] == b':' {
            return true;
        }
        i = inline::simd_find(src, i + 1, [b']'; 1]);
    }
    false
}

struct Converter {
    out: String,
    /// scratch buffer reused for paragraph/blockquote accumulation
    scratch: Vec<u8>,
    /// shared buffer holding gathered list item contents (ranges in items)
    itembuf: Vec<u8>,
    /// (document offset or usize::MAX, item range in itembuf),
    /// reused across (nested) lists
    itemspans: Vec<(usize, u32, u32)>,
    /// inline node buffer, reused across paragraphs
    nodebuf: Vec<inline::N>,
    /// cached next `-->`/`]]>` position, reused across inline scans
    c3buf: html::Cursor3,
    /// recycled payload boxes from the node tree (the boxes themselves are
    /// the resource: reusing them avoids an allocation per link)
    #[allow(clippy::vec_box)]
    paypool: Vec<Box<inline::Pay>>,
    /// bracket-opener index stack, reused across inline scans
    bracketbuf: Vec<usize>,
    /// emphasis matches for the current inline pass
    matchbuf: Vec<inline::M>,
    /// (delimiter node index, previous delimiter at its level)
    dlbuf: Vec<(u32, u32)>,
    /// scratch for normalized reference labels
    normbuf: Vec<u8>,
    /// inside a tight list item: paragraphs render without <p> wrappers
    in_tight: bool,
    /// link reference definitions, collected as they are consumed;
    /// refilled by a full scan on the first unresolved reference
    refs: refs::Map,
    /// whole document (for the lazy definition scan)
    doc: &'static [u8],
    /// bytes of `doc` fully processed at the top level so far
    consumed: usize,
    /// true when no full scan is needed or already done
    scanned: bool,
    /// container nesting depth of the blocks() recursion; capped so a
    /// pathological input cannot overflow the stack (see MAX_DEPTH)
    depth: u32,
}

/// hard limit on recursion depth for block containers and for inline
/// link/emphasis nesting. cmark nests arbitrarily deep (its frames are
/// tiny); our blocks() frame is ~450 bytes, so 1000 levels stay under
/// 0.5 MB of stack on any thread. past the cap blockquote/list markers
/// become paragraph text and deep inline wrappers render flattened
/// (links) or with an empty alt (images) instead of aborting the process
const MAX_DEPTH: u32 = 1000;

impl Converter {
    fn new(cap: usize, refs: refs::Map, doc: &'static [u8]) -> Self {
        Converter {
            out: String::with_capacity(cap),
            scratch: Vec::new(),
            itembuf: Vec::new(),
            itemspans: Vec::new(),
            nodebuf: Vec::new(),
            c3buf: html::Cursor3::new(),
            paypool: Vec::new(),
            bracketbuf: Vec::new(),
            matchbuf: Vec::new(),
            dlbuf: Vec::new(),
            normbuf: Vec::new(),
            in_tight: false,
            refs,
            doc,
            consumed: 0,
            scanned: false,
            depth: 0,
        }
    }

    // ------------------------------------------------------------------
    // block level
    // ------------------------------------------------------------------

    /// cmark's cr(): separate blocks with a newline, but never at the very
    /// start of the output nor twice in a row
    fn cr(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn blocks(&mut self, src: &[u8], base: usize) {
        let n = src.len();
        let mut pos = 0;
        // `base` maps buffer positions to document positions: 0 at the
        // top level, the byte offset of a blockquote's content inside the
        // document when recursing (so the lazy definition scan starts
        // after the enclosing container has been consumed). buffers that
        // are copies - list item content - pass usize::MAX: no forward
        // scan is possible from them
        let top = base == 0;
        while pos < n {
            let ls = pos;
            if top {
                self.consumed = base + ls;
            }
            let le = line_end(src, pos);
            pos = if le < n { le + 1 } else { le };
            let line = &src[ls..le];

            // one pass over the leading whitespace: blank test, visual
            // indent, and content start all come from the same walk
            let (indent, k) = lead(line);
            if k >= line.len() {
                continue; // blank
            }
            let rest = &line[k..];

            // indented code block
            if indent >= 4 {
                self.cr();
                self.out.push_str("<pre><code>");
                let floor = self.out.len();
                emit_code_line(&mut self.out, line, 4);
                while pos < n {
                    let le2 = line_end(src, pos);
                    let l2 = &src[pos..le2];
                    let after = if le2 < n { le2 + 1 } else { le2 };
                    let (i2, k2) = lead(l2);
                    if k2 >= l2.len() {
                        // blank line: whitespace past the code indent is
                        // content, anything less renders as an empty line
                        if i2 >= 4 {
                            emit_code_line(&mut self.out, l2, 4);
                        } else {
                            self.out.push('\n');
                        }
                        pos = after;
                        continue;
                    }
                    if i2 < 4 {
                        break;
                    }
                    emit_code_line(&mut self.out, l2, 4);
                    pos = after;
                }
                // trailing blank lines are stripped from code content
                while self.out.len() > floor && self.out.ends_with('\n') {
                    let body = &self.out[floor..self.out.len() - 1];
                    match body.rfind('\n') {
                        Some(i) if body[i + 1..].bytes().all(|b| b == b' ' || b == b'\t') => {
                            let t = floor + i + 1;
                            self.out.truncate(t);
                        }
                        None if body.bytes().all(|b| b == b' ' || b == b'\t') => {
                            self.out.truncate(floor);
                        }
                        _ => break,
                    }
                }
                self.out.push_str("</code></pre>\n");
                continue;
            }

            // fenced code
            if (rest[0] == b'`' || rest[0] == b'~') && byte_run(rest, rest[0]) >= 3 {
                let fc = rest[0];
                let flen = byte_run(rest, fc);
                let info = rest[flen..].trim_ascii();
                // a backtick fence's info string may not contain backticks
                let is_fence = fc != b'`' || !info.contains(&b'`');
                if is_fence {
                    let lang = info
                        .iter()
                        .position(|&b| b == b' ' || b == b'\t')
                        .map(|i| &info[..i])
                        .unwrap_or(info);
                    self.cr();
                    self.out.push_str("<pre><code");
                    if !lang.is_empty() {
                        // backslash escapes and character references apply
                        self.normbuf.clear();
                        refs::unescape_into(lang, &mut self.normbuf);
                        self.out.push_str(" class=\"language-");
                        escape_html_to(&self.normbuf, &mut self.out, Esc::Entities);
                        self.out.push('"');
                    }
                    self.out.push('>');
                    let find = indent; // the fence's own indent is stripped
                    while pos < n {
                        let le2 = line_end(src, pos);
                        let l2 = &src[pos..le2];
                        pos = if le2 < n { le2 + 1 } else { le2 };
                        let (i2, k2) = lead(l2);
                        if i2 < find + 4 && l2.len() - k2 >= flen && l2[k2] == fc {
                            let r2 = byte_run(&l2[k2..], fc);
                            if r2 >= flen && l2[k2 + r2..].trim_ascii().is_empty() {
                                break;
                            }
                        }
                        // strip up to the fence's own indent (whitespace only)
                        let (b, sp) = dedent(l2, 0, find.min(i2));
                        for _ in 0..sp {
                            self.out.push(' ');
                        }
                        escape_html_to(&l2[b..], &mut self.out, Esc::Raw);
                        self.out.push('\n');
                    }
                    self.out.push_str("</code></pre>\n");
                    continue;
                }
            }

            // ATX heading
            if rest[0] == b'#' {
                let hashes = byte_run(rest, b'#');
                if hashes <= 6
                    && (rest.len() == hashes || rest[hashes] == b' ' || rest[hashes] == b'\t')
                {
                    let mut content = rest[hashes..].trim_ascii();
                    let trimmed = content;
                    if !trimmed.is_empty() && trimmed[trimmed.len() - 1] == b'#' {
                        let r = byte_run_rev(trimmed, b'#');
                        let before = &trimmed[..trimmed.len() - r];
                        if before.is_empty() || before[before.len() - 1] == b' ' {
                            content = before.trim_ascii_end();
                        }
                    }
                    self.cr();
                    self.out.push('<');
                    self.out.push('h');
                    self.out.push((b'0' + hashes as u8) as char);
                    self.out.push('>');
                    self.inline(content);
                    self.out.push_str("</h");
                    self.out.push((b'0' + hashes as u8) as char);
                    self.out.push_str(">\n");
                    continue;
                }
            }

            // blockquote (at the depth cap the marker is just text)
            if rest[0] == b'>' && self.depth < MAX_DEPTH {
                // the quote's content buffer is a strip of `src` lines, so
                // its byte i corresponds to document byte ls + i as long
                // as every line keeps its newline (the loop below pushes
                // one per line, including lazy lines)
                let bq_base = if top { Some(ls) } else { None };
                let mark = self.scratch.len();
                bq_strip(line, indent, &mut self.scratch);
                self.scratch.push(b'\n');
                let mut last_was_para = {
                    let content = &self.scratch[mark..self.scratch.len() - 1];
                    opens_paragraph(content)
                };
                loop {
                    if pos >= n {
                        break;
                    }
                    let le2 = line_end(src, pos);
                    let l2 = &src[pos..le2];
                    let after = if le2 < n { le2 + 1 } else { le2 };
                    let (i2, k2) = lead(l2);
                    if k2 >= l2.len() {
                        break; // blank
                    }
                    // '>' at 4+ spaces can't open a quote: with a paragraph
                    // open it is lazy text, otherwise the quote ends
                    if i2 < 4 && l2.get(k2) == Some(&b'>') {
                        pos = after;
                        let m2 = self.scratch.len();
                        bq_strip(l2, i2, &mut self.scratch);
                        self.scratch.push(b'\n');
                        let content = &self.scratch[m2..self.scratch.len() - 1];
                        last_was_para = opens_paragraph(content);
                    } else if last_was_para
                        && (i2 >= 4 || !starts_block(&l2[k2..]))
                    {
                        // lazy continuation: plain text keeps the quote open
                        // (an open paragraph beats indented code); \x01 marks
                        // it - lazy lines can't be setext underlines. a line
                        // already marked at a deeper level keeps one marker
                        pos = after;
                        let (ltext, _) = strip_lazy_marker(&l2[k2..]);
                        self.scratch.push(0x01);
                        self.scratch.extend_from_slice(ltext.trim_ascii_end());
                        self.scratch.push(b'\n');
                    } else {
                        break;
                    }
                }
                self.cr();
                self.out.push_str("<blockquote>\n");
                let end = self.scratch.len();
                let buf = std::mem::take(&mut self.scratch);
                let tight = std::mem::replace(&mut self.in_tight, false);
                self.depth += 1;
                let bq_off = match bq_base {
                    Some(b) if self.scratch.len() > mark => b,
                    _ => usize::MAX,
                };
                self.blocks(&buf[mark..end], bq_off);
                self.depth -= 1;
                self.in_tight = tight;
                self.scratch = buf;
                self.scratch.truncate(mark);
                self.out.push_str("</blockquote>\n");
                continue;
            }

            // thematic break
            if is_thematic(rest) {
                self.cr();
                self.out.push_str("<hr />\n");
                continue;
            }

            // lists (at the depth cap the marker is just text)
            if self.depth < MAX_DEPTH {
                if let Some((ordered, _marker_len, content_off, delim)) = list_marker(rest) {
                    self.list(src, top, &mut pos, indent, rest, ordered, delim, indent + content_off);
                    continue;
                }
            }

            // raw HTML block
            if rest[0] == b'<' && html::html_block(self, src, &mut pos, line, rest) {
                continue;
            }

            // link reference definition: consumed, renders as nothing,
            // and feeds the reference map for any later use
            if indent < 4 && rest[0] == b'[' {
                if let Some((label, def, end)) = refs::parse_def_at(src, ls) {
                    let key = refs::normalize(&label);
                    self.refs.entry(key).or_insert(std::rc::Rc::new(def));
                    pos = end;
                    continue;
                }
            }

            // paragraph
            self.paragraph(src, &mut pos, line);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn list(
        &mut self,
        src: &[u8],
        top: bool,
        pos: &mut usize,
        mut marker_indent: usize,
        first_rest: &[u8],
        ordered: bool,
        delim: u8,
        mut content_indent: usize,
    ) {
        let n = src.len();
        if ordered {
            let digits = byte_run_digits(first_rest);
            let start = first_rest[..digits].parse_u32_lossy().unwrap_or(1);
            self.cr();
            self.out.push_str("<ol");
            if start != 1 {
                self.out.push_str(" start=\"");
                self.out.push_str(&start.to_string());
                self.out.push('"');
            }
            self.out.push_str(">\n");
        } else {
            self.cr();
            self.out.push_str("<ul>\n");
        }

        // gather all items first: blank lines anywhere make the whole list
        // loose, and that must be known before the first item is rendered
        let mut loose = false;
        let mark = self.itembuf.len();
        let imark = self.itemspans.len();
        let mut rest_line: &[u8] = first_rest;

        let list_col = marker_indent; // this list container's column
        loop {
            let istart = self.itembuf.len();
            let idoc = if top { Some(*pos) } else { None };
            let first_empty;
            let first_para;
            {
                let item = &mut self.itembuf;
                // content after marker + separator, leading whitespace
                // expanded relative to content_indent (a tab right after the
                // marker counts as one separator column but stays as content)
                let (_, w, ci_rel, _) = list_marker(rest_line).unwrap();
                let (mut i, mut col) = if rest_line.get(w) == Some(&b'\t') {
                    (w, marker_indent + w)
                } else {
                    (ci_rel.min(rest_line.len()), marker_indent + ci_rel)
                };
                while i < rest_line.len() && matches!(rest_line[i], b' ' | b'\t' | b'\r') {
                    if rest_line[i] == b'\t' {
                        col = (col / 4 + 1) * 4;
                    } else {
                        col += 1;
                    }
                    i += 1;
                }
                first_empty = i >= rest_line.len();
                let rel = col.saturating_sub(content_indent);
                for _ in 0..rel {
                    item.push(b' ');
                }
                item.extend_from_slice(&rest_line[i..]);
                first_para = opens_paragraph(&rest_line[i..]);
                item.push(b'\n');
            }
            let mut fence: Option<(u8, usize)> = None;
            fence_transition(&mut fence, &self.itembuf[istart..self.itembuf.len() - 1]);
            let mut inner_ci: Option<usize> = None;
            let mut last_was_para = first_para;

            // gather continuation lines for this item
            'cont: loop {
                if *pos >= n {
                    break;
                }
                let le = line_end(src, *pos);
                let line = &src[*pos..le];
                let after = if le < n { le + 1 } else { le };
                let (ind, k) = lead(line);
                if k >= line.len() {
                    // an item whose marker line was empty ends at a blank line
                    if first_empty {
                        break;
                    }
                    // blank lines inside a fenced block are just content and
                    // do not make the list loose
                    if fence.is_some() {
                        *pos = after;
                        self.itembuf.push(b'\n');
                        continue 'cont;
                    }
                    // skip consecutive blanks; an indented continuation after
                    // them makes the list loose - unless it belongs to a
                    // nested block, which handles its own looseness
                    let mut scan2 = after;
                    let mut blanks = 1;
                    while scan2 < n {
                        let le2 = line_end(src, scan2);
                        if !is_blank(&src[scan2..le2]) {
                            break;
                        }
                        blanks += 1;
                        scan2 = if le2 < n { le2 + 1 } else { le2 };
                    }
                    if scan2 < n {
                        let le2 = line_end(src, scan2);
                        let l2 = &src[scan2..le2];
                        let ind2 = vis_indent(l2);
                        let nested = inner_ci.is_some_and(|n_ci| ind2 >= n_ci);
                        if nested {
                            // the blank lines are inside the nested block:
                            // its looseness is decided when it is parsed
                            *pos = scan2;
                            for _ in 0..blanks {
                                self.itembuf.push(b'\n');
                            }
                            last_was_para = false;
                            continue 'cont;
                        }
                        if ind2 >= content_indent {
                            loose = true;
                            inner_ci = None;
                            *pos = scan2;
                            for _ in 0..blanks {
                                self.itembuf.push(b'\n');
                            }
                            last_was_para = false;
                            continue 'cont;
                        }
                    }
                    break;
                }
                if ind >= content_indent {
                    *pos = after;
                    if inner_ci.is_some() && ind < inner_ci.unwrap() {
                        inner_ci = None; // back at this item's own level
                    }
                    let ls = self.itembuf.len();
                    dedented(line, content_indent, &mut self.itembuf);
                    self.itembuf.push(b'\n');
                    let content = &self.itembuf[ls..self.itembuf.len() - 1];
                    fence_transition(&mut fence, content);
                    if let Some((_, _, ci2, _)) = list_marker(&line[k..]) {
                        inner_ci = Some(ind + ci2);
                    }
                    last_was_para = opens_paragraph(content);
                    continue 'cont;
                }
                let r = &line[k..];
                // lazy paragraph continuation: text that cannot start a new
                // block at this level keeps the item's paragraph open; a line
                // indented 4+ past the list column can only be lazy text
                if last_was_para && (!starts_block(r) || ind.saturating_sub(list_col) >= 4) {
                    *pos = after;
                    let item = &mut self.itembuf;
                    if starts_block(r) {
                        // too deep to be a new block: mark it as lazy text
                        // so reparsing the item keeps it in the paragraph
                        item.push(0x01);
                    }
                    item.extend_from_slice(r.trim_ascii_end());
                    item.push(b'\n');
                    continue 'cont;
                }
                // nested list at shallower indent than content, same type
                if ind >= marker_indent + 2 {
                    if let Some((o2, _, ci2, d2)) = list_marker(r) {
                        if o2 == ordered && d2 == delim {
                            *pos = after;
                            let n_ci = ind + ci2;
                            inner_ci = Some(n_ci);
                            dedented(line, ind, &mut self.itembuf);
                            self.itembuf.push(b'\n');
                            while *pos < n {
                                let le3 = line_end(src, *pos);
                                let l3 = &src[*pos..le3];
                                let after3 = if le3 < n { le3 + 1 } else { le3 };
                                if is_blank(l3) {
                                    // blanks belong to the nested list if the
                                    // next real line is indented into it
                                    let mut scan3 = after3;
                                    let mut blanks = 0;
                                    while scan3 < n {
                                        let le4 = line_end(src, scan3);
                                        if !is_blank(&src[scan3..le4]) {
                                            break;
                                        }
                                        blanks += 1;
                                        scan3 = if le4 < n { le4 + 1 } else { le4 };
                                    }
                                    if scan3 < n {
                                        let le4 = line_end(src, scan3);
                                        if vis_indent(&src[scan3..le4]) >= n_ci {
                                            *pos = after3;
                                            for _ in 0..blanks {
                                                self.itembuf.push(b'\n');
                                            }
                                            continue;
                                        }
                                    }
                                    break;
                                }
                                if vis_indent(l3) < ind {
                                    break;
                                }
                                dedented(l3, ind, &mut self.itembuf);
                                self.itembuf.push(b'\n');
                                *pos = after3;
                            }
                            last_was_para = false;
                            continue 'cont;
                        }
                    }
                }
                break;
            }

            self.itemspans.push((
                match idoc {
                    Some(d) => d,
                    None => usize::MAX,
                },
                istart as u32,
                self.itembuf.len() as u32,
            ));

            // sibling item? blank lines between items make the list loose
            let mut scan = *pos;
            while scan < n {
                let le = line_end(src, scan);
                if !is_blank(&src[scan..le]) {
                    break;
                }
                scan = if le < n { le + 1 } else { le };
            }
            if scan >= n {
                break;
            }
            let le = line_end(src, scan);
            let line = &src[scan..le];
            let (ind, k) = lead(line);
            // a sibling marker must stay within 3 columns of the list's own
            // column (else it is code/lazy text) and be shallower than this
            // item's content (else it nests inside it)
            if ind.saturating_sub(list_col) >= 4 || ind >= content_indent {
                break;
            }
            let r = &line[k..];
            match list_marker(r) {
                Some((o2, _ml2, co2, d2)) if o2 == ordered && d2 == delim => {
                    if scan != *pos {
                        loose = true;
                    }
                    *pos = if le < n { le + 1 } else { le };
                    marker_indent = ind;
                    rest_line = r;
                    content_indent = ind + co2;
                }
                _ => break,
            }
        }

        // render: take the buffer so list_item can borrow self mutably;
        // nested lists append to the (now empty) field and restore it
        let buf = std::mem::take(&mut self.itembuf);
        let end = self.itemspans.len();
        for i in imark..end {
            // copy: nested lists push more spans while we render ours
            let (b, s, e) = self.itemspans[i];
            self.list_item(&buf[s as usize..e as usize], loose, b);
        }
        self.itemspans.truncate(imark);
        self.itembuf = buf;
        self.itembuf.truncate(mark);
        self.out.push_str(if ordered { "</ol>\n" } else { "</ul>\n" });
    }

    fn list_item(&mut self, content: &[u8], loose: bool, base: usize) {
        self.cr();
        self.out.push_str("<li>");
        if content.iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r' || b == b'\n') {
            // empty item: no children, so cmark emits no newline inside
            self.out.push_str("</li>\n");
            return;
        }
        if !loose && is_single_paragraph(content) {
            self.inline(content.trim_ascii());
        } else {
            // cmark puts a newline after <li> unless the item opens with a
            // (tight) paragraph, whose text follows <li> directly
            if loose || !starts_with_paragraph(content) {
                self.out.push('\n');
            }
            let saved = std::mem::replace(&mut self.in_tight, !loose);
            self.depth += 1;
            // the item's content is a copy we just made, so its bytes are
            // already accounted for in `consumed`: suppress the
            // forward-reference scan while descending (a definition
            // defined inside a list and referenced from inside the same
            // list is a rare loss; the stack overflow was certain)
            let saved_scan = self.scanned;
            self.scanned = base == usize::MAX || self.scanned;
            self.blocks(content, base);
            self.scanned = saved_scan;
            self.depth -= 1;
            self.in_tight = saved;
        }
        self.out.push_str("</li>\n");
    }

    fn paragraph(&mut self, src: &[u8], pos: &mut usize, first_line: &[u8]) {
        let n = src.len();
        // a marker on our first line comes from an enclosing buffer; the
        // line itself is ordinary text at this level either way
        let (first_line, _) = strip_lazy_marker(first_line);
        // fast path: one-line paragraph (next line blank or EOF) - no need
        // to join anything through the scratch buffer
        if *pos >= n || is_blank(&src[*pos..line_end(src, *pos)]) {
            let content = first_line[ws_end(first_line)..].trim_ascii_end();
            if self.in_tight {
                self.inline(content);
            } else {
                self.cr();
                self.out.push_str("<p>");
                self.inline(content);
                self.out.push_str("</p>\n");
            }
            return;
        }
        let mark = self.scratch.len();
        self.scratch.extend_from_slice(&first_line[ws_end(first_line)..]);
        let mut setext = 0u8; // '=' for h1, '-' for h2 when a setext underline ends us
        loop {
            if *pos >= n {
                break;
            }
            let le = line_end(src, *pos);
            let (l0, lazy) = strip_lazy_marker(&src[*pos..le]);
            let line = l0;
            if is_blank(line) {
                break;
            }
            if lazy {
                // a \x01-marked lazy line is paragraph text by definition:
                // it can neither start a block nor be a setext underline
                self.scratch.push(b'\n');
                self.scratch.extend_from_slice(line);
                *pos = if le < n { le + 1 } else { le };
                continue;
            }
            let (ind, k) = lead(line);
            if ind < 4 {
                let rest = &line[k..];
                // setext underline beats any block start except a fence/quote,
                // but never on a lazy continuation line
                if !lazy && self.scratch.len() > mark && is_setext_underline(rest) {
                    setext = rest[0];
                    *pos = if le < n { le + 1 } else { le };
                    break;
                }
                if starts_block(rest) && !interrupts_paragraph(rest) {
                    // a list that would start here may not interrupt:
                    // empty items and non-1 ordered starts stay paragraph text
                    self.scratch.push(b'\n');
                    self.scratch.extend_from_slice(&line[k..]);
                    *pos = if le < n { le + 1 } else { le };
                    continue;
                }
                if starts_block(rest) {
                    break;
                }
            }
            self.scratch.push(b'\n');
            self.scratch.extend_from_slice(&line[k..]);
            *pos = if le < n { le + 1 } else { le };
        }
        // trailing whitespace at the very end of a paragraph is dropped
        let mut end = self.scratch.len();
        while end > mark && matches!(self.scratch[end - 1], b' ' | b'\t' | b'\r' | b'\n') {
            end -= 1;
        }
        let buf = std::mem::take(&mut self.scratch);
        if setext != 0 {
            let tag = if setext == b'=' { b'1' } else { b'2' };
            self.cr();
            self.out.push_str("<h");
            self.out.push(tag as char);
            self.out.push('>');
            self.inline(&buf[mark..end]);
            self.out.push_str("</h");
            self.out.push(tag as char);
            self.out.push('>');
        } else if self.in_tight {
            // tight list item: bare text, and cmark's cr() adds no newline
            // after it - the </li> (or the next block) follows directly
            self.inline(&buf[mark..end]);
        } else {
            self.cr();
            self.out.push_str("<p>");
            self.inline(&buf[mark..end]);
            self.out.push_str("</p>");
        }
        self.scratch = buf;
        self.scratch.truncate(mark);
        if setext != 0 || !self.in_tight {
            self.out.push('\n');
        }
    }
}

// ----------------------------------------------------------------------
// helpers
// ----------------------------------------------------------------------

/// escaping mode for text that goes into the output: `&`, `<`, `>` and
/// `"` are always escaped (cmark escapes quotes in text too, so one rule
/// covers text and attribute contexts); the modes differ only in whether
/// character references are decoded first
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Esc {
    /// escape only (already-decoded content: code spans, plain text)
    Raw,
    /// decode character references, then escape (text that is "content
    /// again": paragraph text, titles, info strings)
    Entities,
}

#[inline]
fn line_end(src: &[u8], from: usize) -> usize {
    inline::simd_find(src, from, [b'\n'; 1])
}

fn is_blank(line: &[u8]) -> bool {
    line.iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r')
}

/// (visual indent column, byte index of the first non-whitespace byte);
/// if the index is the line length the line is blank
fn lead(line: &[u8]) -> (usize, usize) {
    let mut col = 0;
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b' ' | b'\r' => {
                col += 1;
                i += 1;
            }
            b'\t' => {
                col = (col / 4 + 1) * 4;
                i += 1;
            }
            _ => break,
        }
    }
    (col, i)
}

/// visual column reached by the leading whitespace run (tabs: 4-col stops)
fn vis_indent(line: &[u8]) -> usize {
    let mut col = 0;
    for &b in line {
        match b {
            b' ' | b'\r' => col += 1,
            b'\t' => col = (col / 4 + 1) * 4,
            _ => break,
        }
    }
    col
}

/// consume `cols` visual columns from `line` starting at column `start_col`;
/// returns (bytes consumed, spaces replacing a partial tab). Non-whitespace
/// bytes (list markers) also consume a column each.
fn dedent(line: &[u8], start_col: usize, cols: usize) -> (usize, usize) {
    let target = start_col + cols;
    let mut col = start_col;
    let mut i = 0;
    while i < line.len() && col < target {
        match line[i] {
            b' ' | b'\r' => {
                col += 1;
                i += 1;
            }
            b'\t' => {
                let next = (col / 4 + 1) * 4;
                if next > target {
                    return (i + 1, next - target);
                }
                col = next;
                i += 1;
            }
            _ => {
                col += 1;
                i += 1;
            }
        }
    }
    (i, 0)
}

/// consume `cols` visual columns of leading whitespace from `line`,
/// expanding tabs so the result's column-0 base matches the container:
/// returns the dedented content (spaces + rest) appended to `out`
fn dedented(line: &[u8], cols: usize, out: &mut Vec<u8>) {
    let mut col: usize = 0;
    let mut i = 0;
    while i < line.len() && matches!(line[i], b' ' | b'\t' | b'\r') {
        if line[i] == b'\t' {
            col = (col / 4 + 1) * 4;
        } else {
            col += 1;
        }
        i += 1;
    }
    let rel = col.saturating_sub(cols);
    for _ in 0..rel {
        out.push(b' ');
    }
    out.extend_from_slice(&line[i..]);
}

/// strip a blockquote marker (up to 3 spaces + '>' + one optional space),
/// expanding leading tabs relative to the content column
fn bq_strip(line: &[u8], indent: usize, out: &mut Vec<u8>) {
    let (b1, _) = dedent(line, 0, indent + 1); // through the '>'
    let rest = &line[b1..];
    let base = indent + 2; // content column if one space follows '>'
    let mut col = indent + 1;
    let mut i = 0;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t' | b'\r') {
        if rest[i] == b'\t' {
            col = (col / 4 + 1) * 4;
        } else {
            col += 1;
        }
        i += 1;
    }
    let rel = col.saturating_sub(base);
    for _ in 0..rel {
        out.push(b' ');
    }
    out.extend_from_slice(&rest[i..]);
}

fn byte_run(s: &[u8], b: u8) -> usize {
    let mut i = 0;
    while i < s.len() && s[i] == b {
        i += 1;
    }
    i
}

fn byte_run_rev(s: &[u8], b: u8) -> usize {
    let mut i = 0;
    while i < s.len() && s[s.len() - 1 - i] == b {
        i += 1;
    }
    i
}

/// `===` or `---` (a pure run of one char, trailing whitespace ok) under a
/// paragraph line
fn is_setext_underline(rest: &[u8]) -> bool {
    let c = match rest.first() {
        Some(b'=') | Some(b'-') => rest[0],
        _ => return false,
    };
    let run = byte_run(rest, c);
    rest[run..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r')
}

fn is_thematic(rest: &[u8]) -> bool {
    let c = rest[0];
    if c != b'-' && c != b'*' && c != b'_' {
        return false;
    }
    // one SIMD pass finds the first byte that is neither the marker char
    // nor a space: any such byte kills the break
    if inline::simd_find_not(rest, 0, [c, b' ', b'\t', b'\r']) != rest.len() {
        return false;
    }
    let mut count = 0;
    for &b in rest {
        if b == c {
            count += 1;
            if count >= 3 {
                return true;
            }
        }
    }
    false
}

/// For a line's content (indent stripped): (ordered, marker width, content
/// indent relative to the line). cmark's tab rule: spaces after the marker
/// count fully (up to 4); a tab, or more than 4 spaces, leaves the excess
/// as indentation inside the item.
fn list_marker(rest: &[u8]) -> Option<(bool, usize, usize, u8)> {
    let c = rest[0];
    let (ordered, w, delim) = if c == b'-' || c == b'*' || c == b'+' {
        if is_thematic(rest) {
            return None;
        }
        (false, 1, c)
    } else if c.is_ascii_digit() {
        let d = byte_run_digits(rest);
        if d > 0 && d <= 9 && rest.len() > d && (rest[d] == b'.' || rest[d] == b')') {
            (true, d + 1, rest[d])
        } else {
            return None;
        }
    } else {
        return None;
    };
    // marker must be followed by space, tab, or end of line
    let mut i = w;
    let mut ns = 0;
    while i < rest.len() && rest[i] == b' ' {
        i += 1;
        ns += 1;
    }
    if ns == 0 {
        if i < rest.len() && rest[i] != b'\t' {
            return None;
        }
        return Some((ordered, w, w + 1, delim)); // tab or empty item
    }
    if ns >= 5 || rest[w + ns..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r') {
        // excess spaces -> code inside item; a line blank after the marker
        // means the content indent is just one past the marker
        return Some((ordered, w, w + 1, delim));
    }
    Some((ordered, w, w + ns, delim))
}

fn byte_run_digits(s: &[u8]) -> usize {
    let mut i = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    i
}

/// given starts_block(rest) is true: may this block interrupt a paragraph?
/// empty list items never can; ordered lists only with start number 1
fn interrupts_paragraph(rest: &[u8]) -> bool {
    match list_marker(rest) {
        Some((ordered, w, _ci, _d)) => {
            let after = if matches!(rest.get(w), Some(b' ') | Some(b'\t')) { w + 1 } else { w };
            if rest.len() <= after || is_blank(&rest[after..]) {
                return false;
            }
            if ordered {
                let d = byte_run_digits(rest);
                rest[..d].parse_u32_lossy() == Some(1)
            } else {
                true
            }
        }
        None => true,
    }
}

/// after stripping container prefixes (blockquote markers, list markers),
/// does this line leave an open paragraph somewhere inside? lazy
/// continuation applies to the innermost open paragraph, so a line like
/// `> Blockquote` still allows lazy text below it
fn opens_paragraph(line: &[u8]) -> bool {
    let mut r = line;
    loop {
        if vis_indent(r) >= 4 {
            return false; // indented code, not a paragraph
        }
        let t = &r[ws_end(r)..];
        if t.is_empty() {
            return false;
        }
        if t.first() == Some(&b'>') {
            r = if matches!(t.get(1), Some(b' ') | Some(b'\t')) {
                &t[2..]
            } else {
                &t[1..]
            };
            continue;
        }
        // cheap container-marker strip: full list_marker() would re-run
        // the thematic scan over the whole remainder at every level,
        // turning deeply nested lists quadratic; a thematic line simply
        // is not a container prefix, so skipping that test is safe here
        if matches!(t.first(), Some(b'-') | Some(b'*') | Some(b'+'))
            && matches!(t.get(1), Some(b' ') | Some(b'\t') | None)
        {
            r = &t[2.min(t.len())..];
            continue;
        }
        if t[0].is_ascii_digit() {
            let d = byte_run_digits(t);
            if d > 0
                && d <= 9
                && matches!(t.get(d), Some(b'.') | Some(b')'))
                && matches!(t.get(d + 1), Some(b' ') | Some(b'\t') | None)
            {
                r = &t[(d + 2).min(t.len())..];
                continue;
            }
        }
        // starts_block only knows the paragraph-interrupting html types;
        // a complete type-7 tag on its own line is still a block (an html
        // block), so it cannot open a paragraph either
        return !t.is_empty() && !starts_block(t) && !(t[0] == b'<' && html::starts_html_block(t));
    }
}

/// track fenced-code state across item lines: blank lines inside a fence
/// don't end the block and don't make lists loose
fn fence_transition(f: &mut Option<(u8, usize)>, content: &[u8]) {
    let t = content.trim_ascii_start();
    if let Some((fc, flen)) = *f {
        if t.first() == Some(&fc) {
            let r = byte_run(t, fc);
            if r >= flen && t[r..].trim_ascii().is_empty() {
                *f = None;
            }
        }
    } else if !t.is_empty() && (t[0] == b'`' || t[0] == b'~') {
        let r = byte_run(t, t[0]);
        if r >= 3 {
            let info = t[r..].trim_ascii();
            // a backtick fence's info string may not contain backticks
            if !(t[0] == b'`' && info.contains(&b'`')) {
                *f = Some((t[0], r));
            }
        }
    }
}

/// does `rest` (indent already stripped, < 4) start a block that interrupts a paragraph?
fn starts_block(rest: &[u8]) -> bool {
    match rest.first() {
        None => false,
        Some(b'#') => {
            let h = byte_run(rest, b'#');
            h <= 6 && (rest.len() == h || rest[h] == b' ')
        }
        Some(b'>') => true,
        Some(b'<') => html::is_html_block_start_1_6(rest),
        Some(c @ (b'`' | b'~')) => byte_run(rest, *c) >= 3,
        Some(b'-' | b'*' | b'+' | b'_') => is_thematic(rest) || list_marker(rest).is_some(),
        Some(b'0'..=b'9') => list_marker(rest).is_some(),
        _ => false,
    }
}

fn emit_code_line(out: &mut String, line: &[u8], cols: usize) {
    let (b, sp) = dedent(line, 0, cols);
    for _ in 0..sp {
        out.push(' ');
    }
    escape_html_to(&line[b..], out, Esc::Raw);
    out.push('\n');
}

/// byte index of the first non-whitespace character
fn ws_end(line: &[u8]) -> usize {
    let mut i = 0;
    while i < line.len() && matches!(line[i], b' ' | b'\t' | b'\r') {
        i += 1;
    }
    i
}

/// is the item content exactly one paragraph (leading/trailing blanks ok)?
fn is_single_paragraph(content: &[u8]) -> bool {
    let mut i = skip_blank_lines(content, 0);
    while i < content.len() {
        let le = line_end(content, i);
        let line = &content[i..le];
        i = if le < content.len() { le + 1 } else { le };
        if is_blank(line) {
            // only trailing blanks may remain
            return skip_blank_lines(content, i) >= content.len();
        }
        let ind = vis_indent(line);
        if line.first() == Some(&0x01) {
            // lazy text: needs paragraph() to strip the marker, so the
            // single-paragraph fast path must not inline it raw
            return false;
        }
        if ind >= 4 || starts_block(&line[ws_end(line)..]) {
            return false;
        }
    }
    true
}

/// does the first non-blank line look like paragraph text?
fn starts_with_paragraph(content: &[u8]) -> bool {
    let i = skip_blank_lines(content, 0);
    if i >= content.len() {
        return false;
    }
    let le = line_end(content, i);
    let line = &content[i..le];
    let ind = vis_indent(line);
    if ind >= 4 || starts_block(&line[ws_end(line)..]) {
        return false;
    }
    // a setext underline anywhere in the first paragraph block makes it a
    // heading, not a paragraph
    let mut i2 = if le < content.len() { le + 1 } else { return true };
    while i2 < content.len() {
        let le2 = line_end(content, i2);
        let l2 = &content[i2..le2];
        i2 = if le2 < content.len() { le2 + 1 } else { le2 };
        if is_blank(l2) {
            break;
        }
        let ind2 = vis_indent(l2);
        if ind2 >= 4 {
            continue; // indented: still paragraph text, keep scanning
        }
        let r2 = &l2[ws_end(l2)..];
        if is_setext_underline(r2) {
            return false;
        }
        if starts_block(r2) {
            break;
        }
    }
    true
}

fn skip_blank_lines(content: &[u8], mut i: usize) -> usize {
    while i < content.len() {
        let le = line_end(content, i);
        if !is_blank(&content[i..le]) {
            break;
        }
        i = if le < content.len() { le + 1 } else { le };
    }
    i
}

trait ParseU32 {
    fn parse_u32_lossy(&self) -> Option<u32>;
}
impl ParseU32 for [u8] {
    fn parse_u32_lossy(&self) -> Option<u32> {
        let mut v: u32 = 0;
        for &b in self {
            v = v.checked_mul(10)?.checked_add((b - b'0') as u32)?;
        }
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::to_html;

    #[track_caller]
    fn check(md: &str, want: &str) {
        assert_eq!(to_html(md).trim(), want.trim());
    }

    #[test]
    fn paragraphs() {
        check("hello world", "<p>hello world</p>");
        check("one\n\ntwo", "<p>one</p>\n<p>two</p>");
        check("a & b < c", "<p>a &amp; b &lt; c</p>");
    }

    #[test]
    fn headings() {
        check("# Hi", "<h1>Hi</h1>");
        check("### Deep **bold** ##", "<h3>Deep <strong>bold</strong></h3>");
    }

    #[test]
    fn code() {
        check("```\nlet x = 1 < 2;\n```", "<pre><code>let x = 1 &lt; 2;\n</code></pre>");
        check("```rust\nfn main() {}\n```",
              "<pre><code class=\"language-rust\">fn main() {}\n</code></pre>");
        check("    indented", "<pre><code>indented\n</code></pre>");
        check("use `code` here", "<p>use <code>code</code> here</p>");
    }

    #[test]
    fn emphasis() {
        check("*em*", "<p><em>em</em></p>");
        check("**strong**", "<p><strong>strong</strong></p>");
        check("***both***", "<p><em><strong>both</strong></em></p>");
        check("a * b * c", "<p>a * b * c</p>");
        check("snake_case_word", "<p>snake_case_word</p>");
    }

    #[test]
    fn links() {
        check("[text](url)", "<p><a href=\"url\">text</a></p>");
        check("![alt](img.png)", "<p><img src=\"img.png\" alt=\"alt\" /></p>");
        check("[t](u \"title\")", "<p><a href=\"u\" title=\"title\">t</a></p>");
        check("<https://x.com>", "<p><a href=\"https://x.com\">https://x.com</a></p>");
    }

    #[test]
    fn lists() {
        check("- a\n- b", "<ul>\n<li>a</li>\n<li>b</li>\n</ul>");
        check("1. a\n2. b", "<ol>\n<li>a</li>\n<li>b</li>\n</ol>");
        check("3. a", "<ol start=\"3\">\n<li>a</li>\n</ol>");
        check("- a\n  - b", "<ul>\n<li>a\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>");
        check(
            "- **x**\n\n- y",
            "<ul>\n<li>\n<p><strong>x</strong></p>\n</li>\n<li>\n<p>y</p>\n</li>\n</ul>",
        );
    }

    #[test]
    fn quotes_and_rules() {
        check("> quoted\n> more", "<blockquote>\n<p>quoted\nmore</p>\n</blockquote>");
        check("---", "<hr />");
        check("* * *", "<hr />");
    }

    #[test]
    fn hard_breaks_and_escapes() {
        check("a  \nb", "<p>a<br />\nb</p>");
        check(r"\*not em\*", "<p>*not em*</p>");
    }

    // ---- regressions found in review (REVIEW.md), kept as tests ----

    #[test]
    fn utf8_survives_the_fast_paths() {
        // a perf commit once pushed multi-byte text byte-as-char
        check("café & bar", "<p>café &amp; bar</p>");
        check("Grüße <3", "<p>Grüße &lt;3</p>");
        check("**日本** x", "<p><strong>日本</strong> x</p>");
        check("a é b\n\n*é*", "<p>a é b</p>\n<p><em>é</em></p>");
    }

    #[test]
    fn nul_becomes_replacement_char() {
        // spec 2.3 insecure characters
        check("a\0b", "<p>a\u{FFFD}b</p>");
        check("\0", "<p>\u{FFFD}</p>");
    }

    #[test]
    fn crlf_input() {
        // line endings normalize to \n, so no \r ever reaches the output
        check("---\r\n", "<hr />");
        check("a\r\nb", "<p>a\nb</p>");
        check("x\r\n\r\ny", "<p>x</p>\n<p>y</p>");
        check("```\r\na\r\n```\r\n", "<pre><code>a\n</code></pre>\n");
        check("a\\\r\nb", "<p>a<br />\nb</p>");
        check("a\rb", "<p>a\nb</p>"); // lone CR is a line ending too
    }

    #[test]
    fn strikethrough_counts() {
        // ~~ is a deliberate GFM extension; unmatched runs stay literal
        check("~~x~~", "<p><del>x</del></p>");
        check("approx ~~ 5", "<p>approx ~~ 5</p>");
        check("~one tilde~", "<p>~one tilde~</p>");
        // a tilde fence's info string may contain tildes (only backtick
        // fences forbid backticks), and ~~~ alone is a fence, not a delim
        check("~~~fence~~~\nx\n~~~", "<pre><code class=\"language-fence~~~\">x\n</code></pre>");
        check("~~~\nx\n~~~", "<pre><code>x\n</code></pre>");
    }

    #[test]
    fn lazy_marker_never_leaks_or_eats() {
        check("a\n\x01# b", "<p>a\n\u{01}# b</p>");
        // a type-7 html block inside a quote is not lazily continued: the
        // plain text line ends the quote (cmark agrees)
        check("> <span>\nfoo", "<blockquote>\n<span>\n</blockquote>\n<p>foo</p>");
        check("> a\n\n> b", "<blockquote>\n<p>a</p>\n</blockquote>\n<blockquote>\n<p>b</p>\n</blockquote>");
    }

    #[test]
    fn defs_inside_html_or_code_are_not_definitions() {
        // the lazy reference pre-scan must approximate the block structure
        // closely enough that cmark and we agree (REVIEW.md finding 9)
        check(
            "[foo]\n\n<div>\n[foo]: /x\n</div>\n",
            "<p>[foo]</p>\n<div>\n[foo]: /x\n</div>",
        );
        check(
            "[foo]\n\n<!--\n[foo]: /y\n-->\n",
            "<p>[foo]</p>\n<!--\n[foo]: /y\n-->",
        );
        check(
            "[foo]\n\n> ```\n> [foo]: /z\n> ```\n",
            "<p>[foo]</p>\n<blockquote>\n<pre><code>[foo]: /z\n</code></pre>\n</blockquote>",
        );
        // a real definition still resolves, forward included
        check("[foo]\n\n[foo]: /u\n", "<p><a href=\"/u\">foo</a></p>");
    }

    #[test]
    fn emphasis_across_image_boundaries_in_links() {
        // badge syntax: an image inside a link is opaque to the link's
        // emphasis pass; delimiters inside its alt never pair with
        // delimiters outside it (regression from the arena refactor)
        check("[![*a](i) b*](u)", "<p><a href=\"u\"><img src=\"i\" alt=\"*a\" /> b*</a></p>");
        check("**[![**a](i)**](u)", "<p>**<a href=\"u\"><img src=\"i\" alt=\"**a\" />**</a></p>");
        check("![*a![*a](u)*](u)*", "<p><img src=\"u\" alt=\"a*a\" />*</p>");
        check(
            "> [![badge *beta](b.svg) docs*](u)",
            "<blockquote>\n<p><a href=\"u\"><img src=\"b.svg\" alt=\"badge *beta\" /> docs*</a></p>\n</blockquote>",
        );
    }

    #[test]
    fn paren_titles_and_backslash_breaks() {
        // spec: a (...) title may not contain unescaped parens, so the
        // whole inline tail fails; escapes make it work (cmark agrees)
        check("[a](u (t(x)))", "<p>[a](u (t(x)))</p>");
        check(r"[a](u (t\(x\)))", "<p><a href=\"u\" title=\"t(x)\">a</a></p>");
        check("[foo]: /u (t(x))\n\n[b][foo]\n", "<p>[foo]: /u (t(x))</p>\n<p>[b][foo]</p>");
        // the space before a backslash hard break is content, unlike the
        // two-space break which trims
        check("a \\\nb", "<p>a <br />\nb</p>");
        check("a  \nb", "<p>a<br />\nb</p>");
    }

    #[test]
    fn raw_html_terminators_may_live_on_a_later_line() {
        // cmark scans these across the whole span, not just the line:
        // a soft break does not end a comment, PI or CDATA section
        check("a <!-- b\nc --> d", "<p>a <!-- b\nc --> d</p>");
        check("a <? b\nc ?> d", "<p>a <? b\nc ?> d</p>");
        check("a <![CDATA[ b\nc ]]> d", "<p>a <![CDATA[ b\nc ]]> d</p>");
        // a blank line ends the paragraph, so the construct stays literal
        check("a <!-- b\n\nc d", "<p>a &lt;!-- b</p>\n<p>c d</p>");
        // and the repeated-unclosed shape must not go quadratic
        let big = "a <!-- ".repeat(12500);
        let t = std::time::Instant::now();
        let _ = to_html(&big);
        assert!(t.elapsed().as_millis() < 500, "comment scan went quadratic");
    }

    #[test]
    fn control_bytes_in_destinations_survive() {
        // the marker-escape scheme must not leak into percent-encoded
        // URLs (R2-6): destinations fold the escape pairs back before
        // encoding, so a literal \x01 stays %01 and \x02 stays %02
        check("[a](<\x01b>)", "<p><a href=\"%01b\">a</a></p>");
        check("[c](\x02)", "<p><a href=\"%02\">c</a></p>");
        check("[d](\x01)", "<p><a href=\"%01\">d</a></p>");
        // raw control bytes in text pass through as they did
        check("a\u{3}b", "<p>a\u{3}b</p>");
        // lazy markers still strip and literal line-start control bytes
        // still survive (the round-1 guarantees, re-checked)
        check("a\n\x01# b", "<p>a\n\u{1}# b</p>");
        // known limitation (R2-6, low severity): a lazy continuation line
        // that itself begins with a raw \x02 reads as marker + escaped
        // pair and leaks one \x01 - the two encodings are byte-identical
        // in the output stream
        check("> a\n\x03b", "<blockquote>\n<p>a\n\u{1}\u{3}b</p>\n</blockquote>");
    }

    #[test]
    fn tiny_inputs_do_not_panic() {
        // the delim_class overflow needed exactly this shape
        check("*a~~b", "<p>*a~~b</p>");
        for s in ["", "\n", " ", "~", "~~", "*~~_", "_~~*", "[](", "![", ">", "\u{1}", "\u{2}"] {
            let _ = to_html(s);
        }
    }

    #[test]
    fn pathological_inputs_terminate() {
        // each of these was quadratic-to-cubic (seconds) or overflowed
        let cases = [
            ("- ".repeat(2000) + "a"),
            ("*a* ".repeat(20000)),
            ("*a".repeat(20000)),
            ("[".to_string() + &"][[".repeat(20000)),
            ("[](".repeat(20000)),
            ("<http://".repeat(20000)),
            (">".repeat(20000) + "a"),
            ("> - ".repeat(10000) + "a"),
            ("*".repeat(10000) + "a" + &"*".repeat(10000)),
            ("![".repeat(5000) + "a" + &"](i)".repeat(5000)),
        ];
        for c in &cases {
            let t = std::time::Instant::now();
            let out = to_html(c);
            assert!(!out.is_empty());
            // debug builds are ~30x slower than release; this is a
            // termination/panic guard, not a perf benchmark
            assert!(t.elapsed().as_secs() < 20, "slow: {} bytes", c.len());
        }
    }

    #[test]
    fn shapes_scale_linearly() {
        // a timing guard: doubling the input must not quadruple the time.
        // release builds only (debug timings are dominated by unoptimized
        // scanning and would false-fail)
        if cfg!(debug_assertions) {
            return;
        }
        let cases: Vec<(String, &str)> = vec![
            ("a <!-- ".repeat(2000), "unclosed comment flood"),
            ("*[_a".repeat(2000) + &"_](u)*".repeat(2000), "badge emphasis flood"),
            ("- ".repeat(2000) + "a", "deep list chain"),
            ("*a* ".repeat(2000), "emphasis pairs"),
            ("[](".repeat(2000), "link tail flood"),
            // the shapes round 2 flagged: still superlinear, pinned so a
            // fix shows up here and a regression cannot silently return
            (">".repeat(2000) + "a", "deep blockquote chain (depth-capped)"),
            ("> - ".repeat(1000) + "a", "deep quote-list chain (depth-capped)"),
            ((0..300).map(|i| " ".repeat(2 * i) + "- a\n").collect::<String>(), "indented nested list"),
            (format!("{}a\n", "  - ".repeat(300)), "marker nested list"),
        ];
        for (small, what) in cases {
            let big = small.repeat(2);
            let t0 = std::time::Instant::now();
            let _ = to_html(&small);
            let d1 = t0.elapsed().as_nanos().max(1);
            let t0 = std::time::Instant::now();
            let _ = to_html(&big);
            let d2 = t0.elapsed().as_nanos();
            // 2.6x slack on a 2x input: linear is ~2x, quadratic is ~4x
            assert!(
                d2 < d1 * 5 / 2,
                "{what}: {}ns -> {}ns looks superlinear",
                d1,
                d2
            );
        }
    }

    #[test]
    fn random_bytes_never_panic() {
        // deterministic fuzz over a markdown-heavy alphabet
        // `?` is included so the corpus produces `<!--`, `<?` and
        // `<![CDATA[` constructs whose terminators may land on a later
        // line - the case a line-local scan used to get wrong
        let alpha = b"*_~[]()<>`\\#!?\"'&;: \n\t-abz.\x01\x00/\xFF";
        let mut st: u64 = 0x243F6A8885A308D3;
        for _ in 0..20000 {
            st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let n = (st >> 59) as usize; // 0..31 bytes
            let mut s = String::new();
            let mut r = st;
            for _ in 0..n {
                r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                s.push(alpha[(r >> 33) as usize % alpha.len()] as char);
            }
            let _ = to_html(&s);
        }
    }
}
