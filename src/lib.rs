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
    //   literal \x01 becomes \x01\x02, a literal \x02 \x01\x03, so the
    //   two-byte lazy-continuation marker \x01\x00 (NUL is gone by now,
    //   mapped to U+FFFD above) can never be confused with text
    let b0 = src.as_bytes();
    let needs = inline::any_cr_or_low(b0);
    // the escape bytes are a rarer subset of those, so only look for them
    // when the first pass found something
    let esc = needs && inline::simd_find(b0, 0, [1, 2]) < b0.len();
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
    let mut c = Converter::new(src.len() + src.len() / 2, refs::Map::default(), body);
    // the full definition scan is lazy: it only runs if blocks() meets a
    // reference it cannot resolve from definitions it has already consumed
    c.scanned = !may_have_defs(body);
    c.blocks(body);
    // the fold-back pass runs when the input carried bytes that need it,
    // or when a lazy marker leaked into the output (an item that is one
    // tight paragraph renders its buffer straight to inline(), markers
    // and all). finding the second case costs one SSE2 pass over the
    // output, and only when the first case did not already force the pass
    // a lazy marker can only be in the output if blocks() wrote one
    if esc || (c.lazy_marked && inline::simd_find(c.out.as_bytes(), 0, [1u8; 1]) < c.out.len()) {
        unmark(&mut c.out);
    }
    c.out
}

/// reverse the input escaping: \x01\x02 -> \x01, \x01\x03 -> \x02, and a
/// \x01\x00 lazy marker that reached the output is dropped. destinations
/// are the one place these bytes get percent-encoded before this pass
/// runs, so refs::unescape_into folds the pairs back at encoding time
/// instead - output text only ever carries the raw pairs
fn unmark(out: &mut String) {
    let bytes = std::mem::take(out).into_bytes();
    let mut v = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 1 && i + 1 < bytes.len() {
            match bytes[i + 1] {
                0 => {
                    i += 2; // leaked lazy marker
                    continue;
                }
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

/// a leading \x01\x00 marks a lazy continuation line in internal buffers.
/// the pair is unambiguous: the document has no NUL bytes left (they
/// became U+FFFD) and a literal \x01 was escaped to \x01\x02
fn strip_lazy_marker(line: &[u8]) -> (&[u8], bool) {
    if line.starts_with(b"\x01\x00") {
        (&line[2..], true)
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

struct Converter<'a> {
    out: String,
    /// scratch buffer reused for paragraph/blockquote accumulation
    scratch: Vec<u8>,
    /// shared buffer holding gathered list item contents (ranges in items)
    itembuf: Vec<u8>,
    /// item ranges into itembuf, reused across (nested) lists
    itemspans: Vec<(u32, u32, u32)>,
    /// inline node buffer, reused across paragraphs
    nodebuf: Vec<inline::N>,
    /// cached next `-->`/`]]>`/`?>`/`>`/newline positions; the buffer is
    /// reused across inline scans, and reset() clears it for each new span
    c3buf: html::Cursor3,
    /// recycled payload boxes from the node tree (the boxes themselves are
    /// the resource: reusing them avoids an allocation per link)
    #[allow(clippy::vec_box)]
    paypool: Vec<Box<inline::Pay>>,
    /// resume points for the payload-collecting walk over a link's children
    /// (inline::recycle), reused across images so the walk allocates once
    /// per document at worst rather than once per image
    spanstack: Vec<(usize, usize)>,
    /// bracket-opener index stack, reused across inline scans
    bracketbuf: Vec<usize>,
    /// stack index below which every *link* opener is already deactivated
    /// (a resolved link kills the whole prefix under its opener, so
    /// re-walking that prefix per link is quadratic); clamped on every pop
    dead_upto: usize,
    /// emphasis matches for the current inline pass
    matchbuf: Vec<inline::M>,
    /// scratch for normalized reference labels
    normbuf: Vec<u8>,
    /// inside a tight list item: paragraphs render without <p> wrappers
    in_tight: bool,
    /// link reference definitions, collected as they are consumed;
    /// refilled by a full scan on the first unresolved reference
    refs: refs::Map,
    /// whole document (for the lazy definition scan)
    doc: &'a [u8],
    /// bytes of `doc` fully processed at the top level so far
    consumed: usize,
    /// true when no full scan is needed or already done
    scanned: bool,
    /// container nesting depth of the blocks() recursion; capped so a
    /// pathological input cannot overflow the stack (see MAX_DEPTH)
    depth: u32,
    /// set when a \x01\x00 lazy marker was written to an internal buffer, so
    /// the output only gets scanned for a leaked one if that happened
    lazy_marked: bool,
    /// absolute visual column of column 0 of the buffer blocks() is working
    /// on: nested item and quote buffers are stripped copies, so a tab stop
    /// after a marker has to be computed against this, not against the copy
    base: usize,
}

/// hard limit on recursion depth for block containers and for inline
/// link/emphasis nesting. cmark nests arbitrarily deep (its frames are
/// tiny); our blocks() frame is ~450 bytes, so 1000 levels stay under
/// 0.5 MB of stack on any thread. past the cap blockquote/list markers
/// become paragraph text and deep inline wrappers render flattened
/// (links) or with an empty alt (images) instead of aborting the process
const MAX_DEPTH: u32 = 1000;

impl<'a> Converter<'a> {
    fn new(cap: usize, refs: refs::Map, doc: &'a [u8]) -> Self {
        Converter {
            out: String::with_capacity(cap),
            scratch: Vec::new(),
            itembuf: Vec::new(),
            itemspans: Vec::new(),
            nodebuf: Vec::new(),
            c3buf: html::Cursor3::new(),
            paypool: Vec::new(),
            spanstack: Vec::new(),
            bracketbuf: Vec::new(),
            dead_upto: 0,
            matchbuf: Vec::new(),
            normbuf: Vec::new(),
            in_tight: false,
            refs,
            doc,
            consumed: 0,
            scanned: false,
            depth: 0,
            lazy_marked: false,
            base: 0,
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

    fn blocks(&mut self, src: &[u8]) {
        let n = src.len();
        let mut pos = 0;
        // only the document itself maps line positions to document
        // positions: every nested call works on a synthesized buffer
        // (a blockquote's stripped lines, a list item's dedented copy),
        // whose offsets mean nothing to the lazy definition scan. it
        // keeps the watermark from the enclosing document line, so the
        // scan it triggers covers a superset of what is left to parse
        let top = std::ptr::eq(src, self.doc);
        // where the definition just consumed ended: the paragraph it came from
        // was still open when the next line was read, so a line that cannot
        // interrupt a paragraph continues it as text (R7-4)
        let mut def_end = usize::MAX;
        while pos < n {
            let ls = pos;
            if top {
                self.consumed = ls;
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

            if ls == def_end && cannot_interrupt(indent, rest) {
                self.paragraph(src, &mut pos, line);
                continue;
            }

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
                let mark = self.scratch.len();
                bq_strip(line, indent, self.base, &mut self.scratch);
                self.scratch.push(b'\n');
                let mut last_was_para = {
                    let content = &self.scratch[mark..self.scratch.len() - 1];
                    opens_paragraph(content, false)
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
                        bq_strip(l2, i2, self.base, &mut self.scratch);
                        self.scratch.push(b'\n');
                        let content = &self.scratch[m2..self.scratch.len() - 1];
                        last_was_para = opens_paragraph(content, last_was_para);
                    } else if last_was_para
                        && (i2 >= 4 || !starts_block(&l2[k2..]))
                    {
                        // lazy continuation: plain text keeps the quote open
                        // (an open paragraph beats indented code); \x01\x00
                        // marks it - lazy lines can't be setext underlines.
                        // a line already marked at a deeper level keeps one
                        // marker
                        pos = after;
                        let (ltext, _) = strip_lazy_marker(&l2[k2..]);
                        self.scratch.extend_from_slice(b"\x01\x00");
                        self.lazy_marked = true;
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
                // the columns the first line's prefix took (indent, `>` and the
                // space after it): the buffer starts that far into the line
                let base = self.base;
                self.base = base + indent + 1 + usize::from(matches!(rest.get(1), Some(b' ' | b'\t')));
                self.blocks(&buf[mark..end]);
                self.base = base;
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
                if let Some((ordered, marker_len, content_off, delim)) = list_marker(rest) {
                    let ci = item_col(indent, self.base, rest, marker_len, content_off);
                    self.list(src, &mut pos, indent, rest, ordered, delim, ci);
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
                    def_end = end;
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
            let first_empty;
            let first_para;
            {
                let item = &mut self.itembuf;
                // content after marker + separator, leading whitespace
                // expanded relative to content_indent (a tab right after the
                // marker counts as one separator column but stays as content)
                let (_, w, ci_rel, _) = list_marker(rest_line).unwrap();
                let (mut i, col) = if rest_line.get(w) == Some(&b'\t') {
                    (w, marker_indent + w)
                } else {
                    (ci_rel.min(rest_line.len()), marker_indent + ci_rel)
                };
                let mark_len = item.len();
                i = norm_ws(rest_line, i, col, content_indent, self.base, item);
                let rel = item.len() - mark_len;
                first_empty = rest_line[i..].iter().all(|b| matches!(b, b' ' | b'\t' | b'\r'));
                item.extend_from_slice(&rest_line[i..]);
                // the content is a paragraph only if the re-indent above did
                // not push it past four columns: `-     code` is an item whose
                // first block is indented code, and a code block takes no lazy
                // continuation line, so the unindented line under it ends the
                // item (cmark agrees; testing `opens_paragraph` on the raw
                // content missed the indent and absorbed the line)
                first_para = rel < 4 && opens_paragraph(&rest_line[i..], false);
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
                            // a blank line before a link reference
                            // definition that is the item's last block does
                            // not make the list loose: the definition is
                            // consumed and renders as nothing, so the item
                            // still holds one block (cmark agrees). a
                            // definition with more item content after it
                            // does loosen it. the blank lines and the
                            // definition still belong to the item buffer:
                            // dedented they are a definition, and at the
                            // enclosing level a 4-space indent would make
                            // them code.
                            if !def_ends_item(src, scan2, content_indent) {
                                loose = true;
                            }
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
                    dedented(line, content_indent, self.base, &mut self.itembuf);
                    self.itembuf.push(b'\n');
                    let content = &self.itembuf[ls..self.itembuf.len() - 1];
                    fence_transition(&mut fence, content);
                    if let Some((_, _, ci2, _)) = list_marker(&line[k..]) {
                        inner_ci = Some(ind + ci2);
                    }
                    last_was_para = opens_paragraph(content, last_was_para);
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
                        item.extend_from_slice(b"\x01\x00");
                        self.lazy_marked = true;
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
                            dedented(line, ind, self.base, &mut self.itembuf);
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
                                dedented(l3, ind, self.base, &mut self.itembuf);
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

            self.itemspans.push((istart as u32, self.itembuf.len() as u32, content_indent as u32));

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
            // item's content (else it nests inside it). the second half does
            // not apply to an item that was empty: it holds no content for
            // anything to nest in, so a marker at its content column is the
            // next item of this list - `-\n\n  -` is one list with two empty
            // items in cmark, not two lists (round 7)
            if ind.saturating_sub(list_col) >= 4 || (!first_empty && ind >= content_indent) {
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
            let (s, e, ci) = self.itemspans[i];
            self.list_item(&buf[s as usize..e as usize], loose, ci as usize);
        }
        self.itemspans.truncate(imark);
        self.itembuf = buf;
        self.itembuf.truncate(mark);
        self.out.push_str(if ordered { "</ol>\n" } else { "</ul>\n" });
    }

    fn list_item(&mut self, content: &[u8], loose: bool, content_indent: usize) {
        self.cr();
        self.out.push_str("<li>");
        if content.iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r' || b == b'\n') {
            // empty item: no children, so cmark emits no newline inside
            self.out.push_str("</li>\n");
            return;
        }
        if !loose && is_single_paragraph(content) && !opens_with_def(content) {
            self.inline(content.trim_ascii());
        } else {
            // cmark puts a newline after <li> unless the item opens with a
            // (tight) paragraph, whose text follows <li> directly
            if loose || !starts_with_paragraph(content) {
                self.out.push('\n');
            }
            let saved = std::mem::replace(&mut self.in_tight, !loose);
            self.depth += 1;
            let base = self.base;
            self.base = base + content_indent;
            // the forward-reference scan needs no suppression here: it
            // latches `scanned`, so it runs at most once per document and
            // cannot restart at every level of a deep list. `consumed` is
            // the enclosing document line, which is behind everything this
            // item (and its whole subtree) holds
            self.blocks(content);
            self.base = base;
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
                // a \x01\x00-marked lazy line is paragraph text by definition:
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

/// walk the whitespace at `line[i..]`, which starts at relative column `col`
/// (tab stops are absolute, `base` is the column the buffer itself starts at),
/// and write the part of it that lies past column `target` into `out` as
/// spaces. whitespace more than four columns past `target` is indented code
/// content: cmark keeps it as written, so the walk stops there and the caller
/// copies the rest of the line verbatim, tabs and all. returns the index of
/// the first byte left to the caller
fn norm_ws(line: &[u8], mut i: usize, mut col: usize, target: usize, base: usize, out: &mut Vec<u8>) -> usize {
    let bound = target + 4;
    while i < line.len() && matches!(line[i], b' ' | b'\t' | b'\r') && col < bound {
        col = if line[i] == b'\t' { ((base + col) / 4 + 1) * 4 - base } else { col + 1 };
        i += 1;
    }
    for _ in 0..col.saturating_sub(target) {
        out.push(b' ');
    }
    i
}

/// consume `cols` visual columns of leading whitespace from `line`,
/// expanding tabs so the result's column-0 base matches the container:
/// returns the dedented content (spaces + rest) appended to `out`
fn dedented(line: &[u8], cols: usize, base: usize, out: &mut Vec<u8>) {
    let i = norm_ws(line, 0, 0, cols, base, out);
    out.extend_from_slice(&line[i..]);
}

/// strip a blockquote marker (up to 3 spaces + '>' + one optional space),
/// expanding leading tabs relative to the content column
fn bq_strip(line: &[u8], indent: usize, base: usize, out: &mut Vec<u8>) {
    let (b1, _) = dedent(line, 0, indent + 1); // through the '>'
    // content column if one space follows '>'
    let i = norm_ws(line, b1, indent + 1, indent + 2, base, out);
    out.extend_from_slice(&line[i..]);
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

/// the visual column an item's content starts at. `list_marker`'s content
/// offset is a *byte* count, and the two part company when the separator
/// after the marker is a tab: `-\t` is two bytes but the tab advances to
/// column 4. passing the byte count as the column re-indented the item's
/// first line by the difference, so every block inside such an item rendered
/// two spaces deeper than cmark (R5-1's `-\t<!-- x -->` came out as
/// `  <!-- x -->`), and a definition at the end of one was not recognized
/// because it sat two columns past where the item said its content begins.
/// the marker width and content offset come from the caller's own
/// `list_marker` call: this runs once per marker line, and parsing the marker
/// a second time here cost 1% on the spec corpus
pub(crate) fn item_col(markcol: usize, base: usize, rest: &[u8], w: usize, content_off: usize) -> usize {
    // the separator run, walked once and stopping at the first content byte:
    // looking at the whole rest of the line instead costs a line scan per
    // marker, which is quadratic on a line that packs its markers eight hundred
    // deep (the `marker nested list` row of the scaling guard measured 12x
    // growth for a 2x input the first time this was written)
    let mut i = w;
    // tab stops are absolute: `base` is the column the buffer starts at
    let mut col = base + markcol + w;
    let mut tabs = false;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t' | b'\r') {
        if rest[i] == b'\t' {
            col = (col / 4 + 1) * 4;
            tabs = true;
        } else if rest[i] != b'\r' {
            col += 1;
        }
        i += 1;
    }
    // an empty item, and a separator with no tab in it, both take the column
    // list_marker already worked out (its content offset is the column when
    // only spaces are involved)
    if i >= rest.len() || !tabs {
        return markcol + content_off;
    }
    // more than four columns past the marker is not separation but content,
    // and the content column is then one past the marker - the same rule
    // list_marker applies to a run of five or more spaces (spec example 7:
    // `-\t\tfoo` is an item holding indented code, not an item at column 8)
    if col - (base + markcol + w) > 4 {
        markcol + w + 1
    } else {
        col - base
    }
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
fn opens_paragraph(line: &[u8], open: bool) -> bool {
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
        // `open`: a paragraph was already open above this line, and a type-7
        // tag cannot interrupt one, so the line is more paragraph text and
        // the lazy continuation under it stays valid (R7-4)
        return !t.is_empty()
            && !starts_block(t)
            && (open || !(t[0] == b'<' && html::starts_html_block(t)));
    }
}

/// can this line, read while a paragraph is open, only be that paragraph's
/// text? indented code, an ordered item that does not start at 1, an empty
/// item and a type-7 html tag all start nothing while a paragraph is open
fn cannot_interrupt(indent: usize, rest: &[u8]) -> bool {
    if indent >= 4 {
        return true;
    }
    if let Some((ordered, _, coff, _)) = list_marker(rest) {
        let empty = rest[coff.min(rest.len())..].iter().all(|b| b.is_ascii_whitespace());
        if empty {
            return true;
        }
        if ordered {
            let d = byte_run_digits(rest);
            let num = rest[..d]
                .iter()
                .fold(0u32, |a, &b| a.saturating_mul(10).saturating_add((b - b'0') as u32));
            return num != 1;
        }
        return false;
    }
    rest[0] == b'<' && html::is_type7_start(rest)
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
        Some(c @ (b'`' | b'~')) => {
            let run = byte_run(rest, *c);
            // a backtick fence's info string may not contain a backtick, so
            // "``` t`" is paragraph text and not a block start. blocks() and
            // fence_transition() already apply that; this is the same rule
            // seen from the "could a block start here" side, and without it a
            // list item opening with such a line took the block path and
            // rendered `<li>\n` where cmark keeps the item tight
            run >= 3 && (*c == b'~' || !rest[run..].contains(&b'`'))
        }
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
/// is the block at `pos` a link reference definition with nothing but
/// blank lines after it within this item? when the item is parsed the
/// definition is consumed and renders as nothing, so the item is left
/// with a single block and the blank line before it separated no two
/// blocks (cmark's looseness rule)
fn def_ends_item(src: &[u8], pos: usize, content_indent: usize) -> bool {
    // definitions sit at the item's content column, so they are tested
    // with that much leading whitespace removed: within four columns of
    // it a definition is a definition inside the item, past four it is
    // indented code, and shallower it is no longer in the item at all
    let n = src.len();
    let mut p = pos;
    let mut defs = 0;
    // the caller got here by looking over a run of blank lines
    let mut blank_seen = true;
    while p < n {
        let ls = p;
        let le = line_end(src, p);
        let line = &src[p..le];
        p = if le < n { le + 1 } else { le };
        if is_blank(line) {
            blank_seen = true;
            continue;
        }
        let (ind, k) = lead(line);
        if ind < content_indent {
            // a shallower line ends the item only when a blank line
            // separates them; without one it is a lazy continuation and
            // stays inside the item as another block
            return defs > 0 && blank_seen;
        }
        if ind >= content_indent + 4 {
            return false; // indented code: a second block in the item
        }
        // under four spaces parse_def_at can read the buffer line
        // directly, multi-line definition included; deeper means the
        // definition is only a definition relative to the item's content
        // column, and there it is a single line
        let parsed = if ind < 4 {
            refs::parse_def_at(src, ls)
        } else {
            refs::parse_def_at(&line[k..], 0).map(|(a, b, e)| (a, b, ls + k + e))
        };
        let Some((_, _, end)) = parsed else {
            return false; // real content after the blank line
        };
        defs += 1;
        blank_seen = false;
        p = p.max(end);
    }
    defs > 0
}

/// does this buffer open with a link reference definition? an item whose
/// whole content is a definition is not a single paragraph: blocks()
/// consumes the definition (it renders as nothing) and cmark is left with
/// an empty item, while the inline fast path would print the line as text
fn opens_with_def(content: &[u8]) -> bool {
    let i = skip_blank_lines(content, 0);
    if content.get(i) == Some(&1) {
        // a marked (or escaped-control) first line is paragraph text by
        // definition, never a definition
        return false;
    }
    content.get(i) == Some(&b'[') && refs::parse_def_at(content, i).is_some()
}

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
        if line.starts_with(b"\x01\x00") {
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
mod tests;
