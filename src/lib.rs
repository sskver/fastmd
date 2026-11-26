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
    // SAFETY: `body` borrows `src`, which outlives the converter and the
    // owned output, so extending the lifetime to 'static is sound here
    let doc: &'static [u8] = unsafe { std::mem::transmute(body) };
    let mut c = Converter::new(src.len() + src.len() / 2, refs::Map::default(), doc);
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

struct Converter {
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
    doc: &'static [u8],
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
        // a control byte is neither whitespace nor punctuation: cmark's ASCII
        // ispunct is exactly the four printable ranges, and a `_` run may only
        // close when what follows is whitespace or one of them. `_>_\x01`
        // stayed emphasized while c_punct counted every non-alphanumeric
        // non-space char as punctuation
        check("_>_\u{1}", "<p>_&gt;_\u{1}</p>");
        check("_a_\u{1}", "<p>_a_\u{1}</p>");
        // `*` carries no such extra condition, and a real punctuation byte
        // still closes an underscore run
        check("*a*\u{1}", "<p><em>a</em>\u{1}</p>");
        check("_a_!", "<p><em>a</em>!</p>");
    }

    #[test]
    fn links() {
        check("[text](url)", "<p><a href=\"url\">text</a></p>");
        check("![alt](img.png)", "<p><img src=\"img.png\" alt=\"alt\" /></p>");
        check("[t](u \"title\")", "<p><a href=\"u\" title=\"title\">t</a></p>");
        check("<https://x.com>", "<p><a href=\"https://x.com\">https://x.com</a></p>");
        // cmark's URL encoder percent-encodes both pointy brackets. a bare
        // destination may hold a `>` - the definition `[d]:>` and `[a](x>y)` -
        // and a wrapped one a `<` behind a backslash. the round-6 review
        // called `[d]:>` a harmless difference and left it open; it is closed
        check("[d]\n\n[d]:>", "<p><a href=\"%3E\">d</a></p>");
        check("[a](x>y)", "<p><a href=\"x%3Ey\">a</a></p>");
        check("[a](<a\\<b>)", "<p><a href=\"a%3Cb\">a</a></p>");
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
        // the break needs two SPACES right before the newline: trailing
        // tabs are trimmed like trailing spaces, but a tab next to the
        // newline breaks the space run and keeps it a soft break (R3-4)
        check("a\t  \nb", "<p>a<br />\nb</p>");
        check("a  \t\nb", "<p>a\nb</p>");
        check("a \t \nb", "<p>a\nb</p>");
        check("a\t\t\nb", "<p>a\nb</p>");
        check("a\tx\t\nb", "<p>a\tx\nb</p>");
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
        // but a one-line html block is *closed* by its own line: the
        // terminator may sit on the line that opens the block, so the
        // definitions under it are definitions. the scan used to keep the
        // block open and swallow them, which is the common README shape
        // "See [docs]." + "<!-- links -->" + "[docs]: /u" (R5-1)
        check(
            "See [docs] and [api].\n\n<!-- links -->\n[docs]: https://e.com/d\n[api]: https://e.com/a\n",
            "<p>See <a href=\"https://e.com/d\">docs</a> and <a href=\"https://e.com/a\">api</a>.</p>\n<!-- links -->",
        );
        // every html block type that can close on its opening line
        check("[y]\n\n<script>x</script>\n[y]: /u", "<p><a href=\"/u\">y</a></p>\n<script>x</script>");
        check("[y]\n\n<?php ?>\n[y]: /u", "<p><a href=\"/u\">y</a></p>\n<?php ?>");
        check("[y]\n\n<!A>\n[y]: /u", "<p><a href=\"/u\">y</a></p>\n<!A>");
        check(
            "[y]\n\n<![CDATA[x]]>\n[y]: /u",
            "<p><a href=\"/u\">y</a></p>\n<![CDATA[x]]>",
        );
        // a bare open tag is type 6, which runs to the next blank line, so
        // it keeps hiding the definition under it
        check("[y]\n\n<x y=1>\n[y]: /u", "<p>[y]</p>\n<x y=1>\n[y]: /u");
        // and the ones that stay open still hide what follows them
        check(
            "[y]\n\n<div>\n[y]: /u\n</div>",
            "<p>[y]</p>\n<div>\n[y]: /u\n</div>",
        );
        // raw html is passed through as written, unclosed and all, exactly
        // as cmark renders it
        check(
            "[y]\n\n> <div>\n> [y]: /u",
            "<p>[y]</p>\n<blockquote>\n<div>\n[y]: /u\n</blockquote>",
        );
        // a comment that opens and closes inside a container, too
        check(
            "[y]\n\n> <!-- x -->\n> [y]: /u",
            "<p><a href=\"/u\">y</a></p>\n<blockquote>\n<!-- x -->\n</blockquote>",
        );
        // an html block interrupts the paragraph above it, so a definition
        // right after the closing line is one
        check(
            "a\n<!-- x -->\n[y]: /u\n\n[y]",
            "<p>a</p>\n<!-- x -->\n<p><a href=\"/u\">y</a></p>",
        );
        // a comment that does not close on its own line keeps hiding the
        // definition, and a definition on the same line as the comment is
        // paragraph text
        check("[y]\n\n<!-- x\n[y]: /u\n-->", "<p>[y]</p>\n<!-- x\n[y]: /u\n-->");
        check("[y]\n\n<!-- x --> [y]: /u", "<p>[y]</p>\n<!-- x --> [y]: /u");
        // the other html block types: the scan tested `rest.first()` for
        // `?` and `!` while rest always starts with `<`, so those branches
        // were dead and the scan saw no PI, CDATA or declaration block at
        // all - it collected the definitions *inside* them (R5-1 again)
        check("[x]\n\n<?\n[x]: /u\n?>", "<p>[x]</p>\n<?\n[x]: /u\n?>");
        check(
            "[x]\n\n<![CDATA[\n[x]: /u\n]]>",
            "<p>[x]</p>\n<![CDATA[\n[x]: /u\n]]>",
        );
        // a declaration ends at its `>`, so `<!DOCTYPE html>` is complete
        // on its own line and the definition under it counts
        check(
            "[x]\n\n<!DOCTYPE html>\n[x]: /u",
            "<p><a href=\"/u\">x</a></p>\n<!DOCTYPE html>",
        );
        // and a one-line PI or declaration closes itself, so the definition
        // after it is a definition
        check("[x]\n\n<? x ?>\n[x]: /u", "<p><a href=\"/u\">x</a></p>\n<? x ?>");
        check("[x]\n\n<!A>\n[x]: /u", "<p><a href=\"/u\">x</a></p>\n<!A>");
        check(
            "[x]\n\n<![CDATA[x]]>\n[x]: /u",
            "<p><a href=\"/u\">x</a></p>\n<![CDATA[x]]>",
        );
        // a type-1 block closes on its own line too, and an html block
        // interrupts the paragraph above it inside a container as well
        check(
            "[x]\n\n<script>y</script>\n[x]: /u",
            "<p><a href=\"/u\">x</a></p>\n<script>y</script>",
        );
        check(
            "[x]\n\n> <?\n> [x]: /u\n> ?>",
            "<p>[x]</p>\n<blockquote>\n<?\n[x]: /u\n?>\n</blockquote>",
        );
        // a real definition still resolves, forward included
        check("[foo]\n\n[foo]: /u\n", "<p><a href=\"/u\">foo</a></p>");
        // a definition inside a list item is consumed like any other: the
        // item keeps no text for it, and a one-line item that is only a
        // definition renders empty (the inline fast path must not print it)
        check(
            "- [y]: /u\n\n[y]",
            "<ul>\n<li></li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
        );
        check(
            "- a\n\n  [y]: /u\n\n[y]",
            "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
        );
        check(
            "- [y]: /u\n- b\n\n[y]",
            "<ul>\n<li></li>\n<li>b</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
        );
    }

    #[test]
    fn definitions_on_continuation_lines_are_not_definitions() {
        // a definition cannot interrupt a paragraph, and the line under a
        // list marker or a blockquote marker continues the paragraph the
        // marker opened. the lazy reference scan used to reset its
        // paragraph state every time it stripped a container prefix, so it
        // registered these and resolved a later `[y]` that cmark leaves
        // literal (R4-4)
        check(
            "- a\n  [y]: /u\n\n[y]",
            "<ul>\n<li>a\n[y]: /u</li>\n</ul>\n<p>[y]</p>",
        );
        check(
            "- a\n[y]: /u\n\n[y]",
            "<ul>\n<li>a\n[y]: /u</li>\n</ul>\n<p>[y]</p>",
        );
        check(
            "1. a\n   [y]: /u\n\n[y]",
            "<ol>\n<li>a\n[y]: /u</li>\n</ol>\n<p>[y]</p>",
        );
        check(
            "> a\n> [y]: /u\n\n[y]",
            "<blockquote>\n<p>a\n[y]: /u</p>\n</blockquote>\n<p>[y]</p>",
        );
        check(
            "> > a\n> > [y]: /u\n\n[y]",
            "<blockquote>\n<blockquote>\n<p>a\n[y]: /u</p>\n</blockquote>\n\
             </blockquote>\n<p>[y]</p>",
        );
        check(
            "- - a\n  [y]: /u\n\n[y]",
            "<ul>\n<li>\n<ul>\n<li>a\n[y]: /u</li>\n</ul>\n</li>\n</ul>\n<p>[y]</p>",
        );
        check(
            "- a\n  [y]: /u\n  [z]: /v\n\n[y][z]",
            "<ul>\n<li>a\n[y]: /u\n[z]: /v</li>\n</ul>\n<p>[y][z]</p>",
        );
        // four spaces of indent in front of a block marker makes it a lazy
        // continuation line, not a block start: the paragraph above it stays
        // open and the definition under it is paragraph text. round 5 found
        // this by way of the html fix - once a one-line `<!-- x -->` stopped
        // swallowing the lines after it, an *indented* one started leaking
        // definitions it should have hidden
        check(
            "p\n    > q\n[y]: /u\n\n[y]",
            "<p>p\n&gt; q\n[y]: /u</p>\n<p>[y]</p>",
        );
        check(
            "p\n    - x\n[y]: /u\n\n[y]",
            "<p>p\n- x\n[y]: /u</p>\n<p>[y]</p>",
        );
        // a whitespace-only line is not a lazy continuation: it ends the
        // paragraph, and the definition under it is a definition. the scan
        // used to run its lazy test on the blank line too and keep the
        // paragraph open past it
        check("[y]\n    \n[y]:*", "<p><a href=\"*\">y</a></p>");
        // the lazy test measures *visual* columns: a tab is four columns of
        // indent in one byte, and testing the byte offset instead let a
        // tab-indented `>` line start a block the spec says it cannot
        check(
            "\x03- \n\t> <!-- x -->\n[y]: /u#\n",
            "<p>\x03-\n&gt; <!-- x -->\n[y]: /u#</p>",
        );
        // and a container's content column is what the lazy test measures
        // against: four spaces inside an item whose content starts at
        // column 2 is still item content, so the `>` there is a real
        // blockquote with a real definition in it
        check(
            "- [y]\n    >[y]:*",
            "<ul>\n<li><a href=\"*\">y</a>\n<blockquote>\n</blockquote>\n</li>\n</ul>",
        );
        // three levels deep, where a missed forward reference is most
        // visible: the definition is a lazy continuation of the innermost
        // item's paragraph, so `[x]` never resolves
        check(
            "- * - c\n[x]:]",
            "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>c\n[x]:]</li>\n</ul>\n</li>\n\
             </ul>\n</li>\n</ul>",
        );
        // and the lines that really are definitions still are
        check(
            "- a\n\n  [y]: /u\n\n[y]",
            "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
        );
        // a quote whose only content is a definition renders as an empty
        // blockquote, which is what cmark does with it too
        check(
            "> a\n\n> [y]: /u\n\n[y]",
            "<blockquote>\n<p>a</p>\n</blockquote>\n<blockquote>\n</blockquote>\n\
             <p><a href=\"/u\">y</a></p>",
        );
        check(
            "> - a\n>\n>   [y]: /u\n\n[y]",
            "<blockquote>\n<ul>\n<li>a</li>\n</ul>\n</blockquote>\n\
             <p><a href=\"/u\">y</a></p>",
        );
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
        // the same opacity, for the case round 4 found: it only held for the
        // first closer that searched back past the child. the child-range
        // pointer was shared between searches and the first walk popped it,
        // so the next closer reached inside the image and paired across the
        // boundary - eating alt text and closing an <em> that never opened
        check(
            "[![_a](i) b*_](u)",
            "<p><a href=\"u\"><img src=\"i\" alt=\"_a\" /> b*_</a></p>",
        );
        check(
            "[*![*]()***]()",
            "<p><a href=\"\"><em><img src=\"\" alt=\"*\" /></em>**</a></p>",
        );
        check("![[*]()_*]()", "<p><img src=\"\" alt=\"*_*\" /></p>");
        // a mixed `*_` run is what made the stray tag show up: the closer
        // has to be one character type while the alt holds the other
        check(
            "[![a_](i) b*_](u)",
            "<p><a href=\"u\"><img src=\"i\" alt=\"a_\" /> b*_</a></p>",
        );
        check(
            "[*[_a](i)* b_](u)",
            "<p>[<em><a href=\"i\">_a</a></em> b_](u)</p>",
        );
    }

    #[test]
    fn definitions_at_the_end_of_an_item_do_not_loosen_the_list() {
        // a definition is consumed, so a blank line in front of one did not
        // separate two blocks of the item: the list stays tight. it loosens
        // when the blank line separates two items, or when real content
        // (even indented code) follows the definition inside the item.
        check(
            "- a\n\n  [y]: /u\n\n[y]",
            "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
        );
        check(
            "- a\n\n  [y]: /u\n\n- b",
            "<ul>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>",
        );
        check(
            "- a\n\n  [y]: /u\n  text\n\n[y]",
            "<ul>\n<li>\n<p>a</p>\n<p>text</p>\n</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
        );
        // no blank line between the definition and the line under it: that
        // line is a lazy continuation, so the item does hold two blocks
        check(
            "- a\n\n  [y]: /u\ntext\n\n[y]",
            "<ul>\n<li>\n<p>a</p>\n<p>text</p>\n</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
        );
        // four columns past the content column is indented code, not a
        // definition, so the item really does have a second block
        check(
            "- a\n\n      [y]: /u\n\n[y]",
            "<ul>\n<li>\n<p>a</p>\n<pre><code>[y]: /u\n</code></pre>\n</li>\n</ul>\n<p>[y]</p>",
        );
        // a definition whose destination is on the next line counts too,
        // and so do several definitions in a row
        check(
            "- a\n\n  [y]:\n  /u\n\n[y]",
            "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
        );
        check(
            "- a\n\n  [y]: /u\n\n  [z]: /v\n\n[y][z]",
            "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/v\">y</a></p>",
        );
        // an ordered marker's wider content column is still the content
        // column, not four spaces of code
        check(
            "1.  a\n\n    [y]: /u\n\n[y]",
            "<ol>\n<li>a</li>\n</ol>\n<p><a href=\"/u\">y</a></p>",
        );
    }

    #[test]
    fn emphasis_pairs_never_cross_a_matched_pair() {
        // once a pair matches, its opener and everything between it and
        // the closer leave the parent's delimiter stack (cmark moves those
        // nodes into the new emphasis node). a run that closes one pair
        // and opens another must keep its hop target, or a later closer
        // reaches inside the captured range and the tags misnest (R3-3)
        check("*__***]*__", "<p><em>__</em>*<em>]</em>__</p>");
        check(
            "***>**__**!**__",
            "<p><em><strong>&gt;</strong>__</em><em>!</em>*__</p>",
        );
        check("_*___(_*", "<p><em>*</em>_<em>(</em>*</p>");
        check("**a*)*a**a**", "<p><em><em>a</em>)*a</em><em>a</em>*</p>");
        // the plain shape of the same rule, and a closer that finds no
        // opener once the pair to its left ate the run it needed
        check("*a***b*__", "<p><em>a</em>*<em>b</em>__</p>");
        check("**a*b**c*", "<p><strong>a*b</strong>c*</p>");
    }

    #[test]
    fn forward_references_resolve_in_deeply_nested_lists() {
        // the lazy definition scan latches once per document, so descending
        // into a copied item buffer must not suppress it: a definition at
        // the bottom of a README resolves from any depth of list (R3-2)
        check(
            "- a\n  - b\n    - c [y]\n\n[y]: /u",
            "<ul>\n<li>a\n<ul>\n<li>b\n<ul>\n<li>c <a href=\"/u\">y</a></li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>",
        );
        check(
            "- - - [y]\n\n[y]: /u",
            "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li><a href=\"/u\">y</a></li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>",
        );
        check(
            "1. 1. 1. [y]\n\n[y]: /u",
            "<ol>\n<li>\n<ol>\n<li>\n<ol>\n<li><a href=\"/u\">y</a></li>\n</ol>\n</li>\n</ol>\n</li>\n</ol>",
        );
        check(
            "> > - [y]\n\n[y]: /u",
            "<blockquote>\n<blockquote>\n<ul>\n<li><a href=\"/u\">y</a></li>\n</ul>\n</blockquote>\n</blockquote>",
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
        // `<!-->` and `<!--->` are complete (empty) comments on their own,
        // the two special cases cmark's scanner takes before the search
        check("a <!--> b", "<p>a <!--> b</p>");
        check("a <!---> b", "<p>a <!---> b</p>");
        // a cached terminator behind the opener is stale: an earlier
        // construct already passed it, so it must not close this one (the
        // cursor once returned it and the node ended before it started)
        check(
            "a <!-- one --> b --> c <!-- two",
            "<p>a <!-- one --> b --&gt; c &lt;!-- two</p>",
        );
        check("a <?x?> b ?> c <?y", "<p>a <?x?> b ?&gt; c &lt;?y</p>");
        // a declaration's terminator is the first `>` in the span and a
        // line break is just another character before it: an earlier round
        // rejected a declaration whose `>` sat on a later line, which
        // cmark and the spec both accept (R4-3)
        check("a <!X b\nc>", "<p>a <!X b\nc></p>");
        check("a <!X \nb>", "<p>a <!X \nb></p>");
        check("a <!X \nb\nc> d", "<p>a <!X \nb\nc> d</p>");
        check("_*<!X \n?>", "<p>_*<!X \n?></p>");
        // the blank line still ends the span, so nothing reaches the `>`
        check("a <!X b\n\nc > d", "<p>a &lt;!X b</p>\n<p>c &gt; d</p>");
        check(
            "a<![CDATA[x]]>y]]>b<![CDATA[",
            "<p>a<![CDATA[x]]>y]]&gt;b&lt;![CDATA[</p>",
        );
        check("a<??>?>a<??", "<p>a<??>?&gt;a&lt;??</p>");
        // the cached positions belong to one inline span: a comment in the
        // second paragraph must not inherit the first paragraph's scan
        check(
            "a <!-- x --> b\n\nc <!-- d --> e",
            "<p>a <!-- x --> b</p>\n<p>c <!-- d --> e</p>",
        );
        // and the repeated-unclosed shape must not go quadratic: none of
        // these spans holds a terminator at all, so every later opener has
        // to be answered from the "nothing left" cache
        for shape in [
            "a <!-- ".repeat(12500),
            "a <?".repeat(25000),
            "a <![CDATA[".repeat(12500),
            "a <!X ".repeat(25000),
        ] {
            let t = std::time::Instant::now();
            let _ = to_html(&shape);
            assert!(
                t.elapsed().as_millis() < 500,
                "{} scan went quadratic ({:?})",
                shape[..6].escape_debug(),
                t.elapsed()
            );
        }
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
        // the lazy marker is the two-byte pair \x01\x00, so a lazy
        // continuation line that itself begins with a raw control byte no
        // longer reads as an escape pair (R2-6, R3-7): the marker strips
        // and the byte survives, exactly as cmark renders it
        check("> a\n\x03b", "<blockquote>\n<p>a\n\u{3}b</p>\n</blockquote>");
        check("> a\n\x01b", "<blockquote>\n<p>a\n\u{1}b</p>\n</blockquote>");
        check("> a\n\x02b", "<blockquote>\n<p>a\n\u{2}b</p>\n</blockquote>");
        // a lazy line that starts a block (so it carries a marker) inside a
        // single-paragraph list item reaches the output with the marker
        // still on it: unmark strips it there too
        check("- a\n  > b\n- c", "<ul>\n<li>a\n<blockquote>\n<p>b</p>\n</blockquote>\n</li>\n<li>c</li>\n</ul>");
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
    fn custom_element_names_still_open_html_blocks() {
        // R6-4: the type-6 check returned 0 as soon as a block-tag *prefix*
        // (header, table, li, p) was not followed by a delimiter, and never
        // tried type 7 - so every custom element whose name begins with a block
        // tag name rendered as paragraph text. `<custom-el>` worked from the
        // start, and `<table-of-contents>` is a name real documents use
        check("<header-nav>\nx", "<header-nav>\nx");
        check("<table-of-contents>\n\nx", "<table-of-contents>\n<p>x</p>");
        check("<pe>\nx", "<pe>\nx");
        check("<p->\nx", "<p->\nx");
        // a type-7 block still cannot interrupt an open paragraph
        check("a\n<header-nav>\nb", "<p>a\n<header-nav>\nb</p>");
        // and cmark's type-1 start condition takes a space, a tab, `>` or end
        // of line after the tag name - never a `/`. `<pre/>` is a self-closing
        // tag, which makes it type 7: a block with no paragraph open, plain
        // text inside one, while `<pre/` and `<pre/ >` are no block at all
        check("<pre/>\nx", "<pre/>\nx");
        check("a\n<pre/>\nb", "<p>a\n<pre/>\nb</p>");
        check("<pre/\nx", "<p>&lt;pre/\nx</p>");
        check("<pre/ >\nx", "<p>&lt;pre/ &gt;\nx</p>");
    }

    #[test]
    fn fence_info_strings_may_not_hold_backticks() {
        // spec 4.5: a backtick fence's info string may not contain a backtick,
        // so "``` t`" is paragraph text. blocks() and the fence closer already
        // knew that; starts_block() did not, and a list item opening with such
        // a line took the block path and rendered `<li>\n` where cmark keeps
        // the item tight - the shape that made this file's own round-6 review
        // text differ from cmark
        check("- ``` t`", "<ul>\n<li>``` t`</li>\n</ul>");
        check("``` t`\nx", "<p>``` t`\nx</p>");
        // a tilde fence's info string may hold backticks, and a real fence
        // still opens
        check(
            "- ~~~ a`\nx",
            "<ul>\n<li>\n<pre><code class=\"language-a`\"></code></pre>\n</li>\n</ul>\n<p>x</p>",
        );
    }

    #[test]
    fn reference_definitions_in_containers_match_cmark() {
        // R6-5: a definition that is an item's whole content. round 3 made
        // blocks() consume it and left the pre-scan blind to it, so the
        // forward reference above stayed text
        check("[d]\n- [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li></li>\n</ul>");
        check("[d]\n\n1. [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ol>\n<li></li>\n</ol>");
        // the wrapped form, whose destination is on the next line
        check("[d]\n- [d]:\n  /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li></li>\n</ul>");
        // R5-1's remaining gaps. a definition inside a comment inside an item
        // is inside the comment, and the scan used to collect it
        check(
            "[d]\n- <!--\n  [d]: /u\n  -->",
            "<p>[d]</p>\n<ul>\n<li>\n<!--\n[d]: /u\n-->\n</li>\n</ul>",
        );
        // the other direction: an unmarked line has left the container, so the
        // block opened inside it no longer hides the definition - only a
        // paragraph pulls a lazy line down into a container
        check(
            "[d]\n> ```\n[d]: /u",
            "<p><a href=\"/u\">d</a></p>\n<blockquote>\n<pre><code></code></pre>\n</blockquote>",
        );
        check(
            "[d]\n><![CDATA[\n[d]:-",
            "<p><a href=\"-\">d</a></p>\n<blockquote>\n<![CDATA[\n</blockquote>",
        );
        // and a definition two columns into an item is item content, not the
        // four-space indented code the scan used to assume
        check("[d]\n- a\n\n    [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li>a</li>\n</ul>");
        check(
            "[d]\n- a\n\n      [d]: /u",
            "<p>[d]</p>\n<ul>\n<li>\n<p>a</p>\n<pre><code>[d]: /u\n</code></pre>\n</li>\n</ul>",
        );
    }

    #[test]
    fn type1_block_ends_at_any_of_the_four_closing_tags() {
        // cmark's type-1 end condition is `</` plus *any* of script, pre,
        // textarea or style - not only the name that opened the block, which
        // is what we required. `<style` opened and `</pre>` closes it, and the
        // shape round 7 hit was `<pre </script>`: the block ends on its own
        // opening line, so the blank line after it renders as nothing, while
        // holding the block open past the line emitted an extra newline
        check("<pre </script>", "<pre </script>");
        check("<pre\n</script>\nx", "<pre\n</script>\n<p>x</p>");
        check("<style\n</pre>\nx", "<style\n</pre>\n<p>x</p>");
        // with none of the four present the block still runs to the end of the
        // document
        check("<pre\nzzz", "<pre\nzzz");
    }

    #[test]
    fn an_empty_item_takes_an_indented_marker_as_a_sibling() {
        // an item whose marker line was empty holds no content, so nothing can
        // nest inside it and a marker at its content column is the next item
        // of the same list. we closed the list there and started a second one
        // (round 7: `-\n\n  -` is one list with two empty items)
        check("-\n\n  -", "<ul>\n<li></li>\n<li></li>\n</ul>");
        // the blank line between them makes the list loose, as for any
        // multi-block list
        check("-\n\n  - a", "<ul>\n<li></li>\n<li>\n<p>a</p>\n</li>\n</ul>");
        // a non-empty item keeps that column for a nested list instead
        check(
            "- a\n\n  - b",
            "<ul>\n<li>\n<p>a</p>\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>",
        );
        // and four columns past the list's own column is out of the list
        // whatever the item held
        check("-\n\n    - a", "<ul>\n<li></li>\n</ul>\n<pre><code>- a\n</code></pre>");
        check("-\n\n  x", "<ul>\n<li></li>\n</ul>\n<p>x</p>");
    }

    #[test]
    fn tabs_after_the_code_indent_inside_a_container_stay_tabs() {
        // cmark keeps whatever whitespace follows the four columns of code
        // indent as written, so a tab there survives into the code content;
        // the container strippers used to rewrite all of it as spaces, and
        // counted tab stops from the stripped copy instead of the line
        // (round 8: the tab columns in `> > \t]` and `1. >\t ]` are what make
        // them code)
        check(">     \t]", "<blockquote>\n<pre><code>\t]\n</code></pre>\n</blockquote>");
        check("-     \ty", "<ul>\n<li>\n<pre><code>\ty\n</code></pre>\n</li>\n</ul>");
        check(
            "> > \t]",
            "<blockquote>\n<blockquote>\n<pre><code>]\n</code></pre>\n</blockquote>\n</blockquote>",
        );
        check(
            "1. >\t ]",
            "<ol>\n<li>\n<blockquote>\n<pre><code>]\n</code></pre>\n</blockquote>\n</li>\n</ol>",
        );
        // a tab that ends inside the four columns is consumed, as at the top
        check("-\t  \tx", "<ul>\n<li>\n<pre><code>\tx\n</code></pre>\n</li>\n</ul>");
    }

    #[test]
    fn an_item_ending_in_indented_code_takes_no_lazy_line() {
        // `-     code` is an item whose first block is indented code - the
        // five spaces are content, not separation - and a code block takes no
        // lazy continuation line, so the unindented line under it closes the
        // item. the paragraph test was run on the raw content instead of the
        // re-indented one, so it saw a paragraph and absorbed the line
        check(
            "-     code\nx",
            "<ul>\n<li>\n<pre><code>code\n</code></pre>\n</li>\n</ul>\n<p>x</p>",
        );
        // an empty container line (`>` or `1. ` with nothing after the marker)
        // opens no content either, so the next unmarked line is at the root and
        // its definition resolves
        check(">\n[d]: /u\n\n[d]", "<blockquote>\n</blockquote>\n<p><a href=\"/u\">d</a></p>");
        check("1. \n[d]: /u\n\n[d]", "<ol>\n<li></li>\n</ol>\n<p><a href=\"/u\">d</a></p>");
    }

    #[test]
    fn tab_after_a_list_marker_counts_as_columns() {
        // the separator run between a list marker and its content is measured
        // in columns, with a tab advancing to the next four-column stop. the
        // block stage used list_marker's *byte* offset as the column, so every
        // block inside such an item rendered two spaces deeper than cmark, and
        // a definition at the end of one was not recognized
        check("-\ta\n\tb", "<ul>\n<li>a\nb</li>\n</ul>");
        check("-\t<!-- x -->", "<ul>\n<li>\n<!-- x -->\n</li>\n</ul>");
        check("[d]\n-\t[d]: /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li></li>\n</ul>");
        // more than four columns of separator is content, not separation: the
        // content column is one past the marker (spec example 7)
        check("-\t\tfoo", "<ul>\n<li>\n<pre><code>  foo\n</code></pre>\n</li>\n</ul>");
        check(
            "<!-- x -->\n- \t  [d]: /u\n\t[d]<div>",
            "<!-- x -->\n<ul>\n<li>\n<pre><code>[d]: /u\n</code></pre>\n[d]<div></li>\n</ul>",
        );
        // still open, and pinned as open: one tab shared by two container
        // levels (`-\t- a` with `\t\tb` under it) keeps two spaces of indent
        // where cmark spends the same tab on both levels and drops them
        check(
            "-\t- a\n\t\tb",
            "<ul>\n<li>\n<ul>\n<li>a\n  b</li>\n</ul>\n</li>\n</ul>",
        );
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
            // R6-1: this aborted the process (a stack overflow, not a panic)
            // past ~50000 levels on a 2 MB thread and ~150000 on the main one
            ("![".repeat(150000) + "a" + &"](u)".repeat(150000)),
            // R6-2: the shapes round 6 found quadratic. the first two were
            // 3.7s at 300 KB and 2.8s at 160 KB, and the badge flood had been
            // quadratic and unpinned since round 2 (5.3s at 260 KB here)
            ("*a ".repeat(50000) + "b" + &" a*".repeat(50000)),
            ("_".repeat(32001) + "a" + &"*\\(_".repeat(32001)),
            ("**".repeat(36000) + "a" + &"!`***".repeat(36000)),
            ("***".repeat(29000) + "a" + &"]<a@b.c*".repeat(29000)),
            ("*[_a".repeat(26000) + &"_](u)*".repeat(26000)),
            // the two shapes round 3 found by sweeping 600 patterns: both
            // are harmless below ~10000 tokens and quadratic above
            (")\\````".repeat(13000)),
            ("**".repeat(20001) + "a" + &"`**".repeat(20001)),
        ];
        for c in &cases {
            let t = std::time::Instant::now();
            // two of these nest to MAX_DEPTH, and a debug build's stack
            // frames are several times the release ones (release needs
            // ~0.5 MB, debug would blow the test thread's stack), so each
            // conversion runs on a thread with room for either
            let (c, len) = (c.clone(), c.len());
            let out = std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || to_html(&c))
                .expect("spawn")
                .join()
                .unwrap_or_else(|e| std::panic::resume_unwind(e));
            assert!(!out.is_empty());
            // release gets a bound tight enough that a shape losing an
            // exponent trips the test (the slowest case here is ~320ms,
            // so this is ~6x of it, with room for a loaded machine);
            // debug builds are ~30x slower, so they keep a loose
            // termination/panic bound instead
            let bound = if cfg!(debug_assertions) { 120 } else { 2 };
            assert!(
                t.elapsed().as_secs() < bound,
                "slow: {} bytes ({:?})",
                len,
                t.elapsed()
            );
        }
    }

    /// R6-1, the availability blocker: no input may need more stack than a
    /// plain conversion does. The payload walk (inline::recycle) took one call
    /// frame per nesting level of a link/image chain, so
    /// `"!["*n + "a" + "](u)"*n` aborted the process at 50000 levels on a 2 MB
    /// thread and at 150000 on the 8 MB main one. An abort is not a panic:
    /// `catch_unwind` cannot recover a stack overflow, so one comment-sized
    /// payload took down every request sharing the process. The walk is
    /// iterative now and every recursion left in the crate is bounded by
    /// MAX_DEPTH, so these chains run on a 64 KB stack - a 400000-level chain
    /// fits in less stack than a paragraph of prose needs.
    #[test]
    fn deep_inline_nesting_needs_no_stack() {
        for n in [50_000usize, 150_000, 400_000] {
            let shapes = [
                ("image chain", "![".repeat(n) + "a" + &"](u)".repeat(n)),
                ("link/image chain", "[![".repeat(n) + "a" + &"](u)".repeat(n)),
            ];
            for (label, src) in shapes {
                let out = std::thread::Builder::new()
                    .stack_size(64 << 10)
                    .spawn(move || to_html(&src))
                    .expect("spawn")
                    .join()
                    .unwrap_or_else(|e| std::panic::resume_unwind(e));
                if label == "image chain" {
                    assert_eq!(out, "<p><img src=\"u\" alt=\"a\" /></p>\n", "{label} n={n}");
                } else {
                    // only the innermost image survives: the link it closes
                    // deactivates every `[` before it, so the rest is text
                    assert_eq!(out.matches("<img").count(), 1, "{label} n={n}");
                    assert_eq!(out.matches("<a href").count(), 0, "{label} n={n}");
                    assert!(
                        out.starts_with("<p>[![") && out.ends_with("](u)</p>\n"),
                        "{label} n={n}"
                    );
                }
            }
        }
    }

    /// what the inline depth cap actually costs: past MAX_DEPTH the emphasis
    /// pass stops descending into a container's children, so delimiters at the
    /// bottom of a deeper chain stay literal where cmark resolves them. the
    /// nesting itself is exact at any depth (see the test above); this is the
    /// one place inline depth and cmark part company, and it is 1000 levels
    /// deep, so it is pinned rather than fixed
    #[test]
    fn inline_depth_cap_keeps_deep_delimiters_literal() {
        let chain = |n: usize, inner: &str| {
            "![".repeat(n) + inner + &"](u)".repeat(n) + "\n"
        };
        // 999 levels of image around an emphasis pair still resolves it
        assert_eq!(
            to_html(&chain(999, "*a*")),
            "<p><img src=\"u\" alt=\"a\" /></p>\n"
        );
        // 1000 is one level past the cap: the pair stays literal
        assert_eq!(
            to_html(&chain(1000, "*a*")),
            "<p><img src=\"u\" alt=\"*a*\" /></p>\n"
        );
        // and a chain with nothing to resolve inside it is exact at any depth
        assert_eq!(
            to_html(&chain(100_000, "a")),
            "<p><img src=\"u\" alt=\"a\" /></p>\n"
        );
    }

    /// the best (shortest) of `reps` conversions of `s`, in nanoseconds.
    /// a timing guard runs on a busy machine, and scheduler interference
    /// only ever *adds* time to a run, so the shortest sample is the
    /// stable estimate; a median still carries the noise of the worst half
    /// the reps run on a thread with room for the deep-nesting shapes: the
    /// test harness thread's stack is smaller than a process main thread's,
    /// and while no input needs much of it any more (R6-1), the block-stage
    /// recursion still wants more than a page for a 1000-level container
    /// chain. the spawn is outside the timed region, so it costs the
    /// measurement nothing
    fn best(s: &str, reps: usize) -> u128 {
        timed(s, reps).0
    }

    /// the same timings as `best`, plus their median. the gap between the
    /// shortest sample and the median is the load signal: idle, the samples
    /// agree to a few percent; under contention some get preempted and the
    /// median runs away from the minimum. the minimum on its own cannot see
    /// load - the prose control measured 479us under four busy loops
    /// against 468us idle, because with enough samples one of them lands in
    /// a gap - and unlike a growth ratio, this signal only ever measures the
    /// machine, never the code under test
    fn timed(s: &str, reps: usize) -> (u128, u128) {
        std::thread::scope(|sc| {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(sc, move || {
                    let mut v = Vec::with_capacity(reps);
                    for _ in 0..reps {
                        let t0 = std::time::Instant::now();
                        let _ = to_html(s);
                        v.push(t0.elapsed().as_nanos());
                    }
                    v.sort_unstable();
                    (v[0], v[v.len() / 2])
                })
                .expect("spawn")
                .join()
                .unwrap_or_else(|e| std::panic::resume_unwind(e))
        })
    }

    /// the run lengths the machine reference is timed at, in copies of a 4 MB
    /// buffer: 0.5, 1, 2, 4, 8 and 16ms on the box these bounds were set on,
    /// which is the whole range the shapes in the table live in
    const RUNGS: [usize; 6] = [1, 2, 4, 8, 16, 32];

    /// the machine reference: `passes` copies of a 4 MB buffer, each followed
    /// by a checksum over the copy, timed at every rung above. no fastmd code
    /// runs here, so no build of this crate can make it faster or slower: it
    /// measures the machine and nothing else. returns (best, median) per rung.
    ///
    /// round 5 used prose as the reference and round 6 found two holes in that
    /// (R6-3). prose is the thing under test, so scaling every bound by its
    /// time hides a uniform slowdown, and past 2.2x turns one into a skip
    /// instead of a failure. and one run length cannot see the other hole:
    /// contention inflates a run in proportion to how long it is exposed, so
    /// on a busy box a 1ms sample still finds a gap while the 2ms sample next
    /// to it does not, and the guard reads that as 3.5x growth on a linear
    /// shape. measured with four busy loops on four pinned cores: `emphasis
    /// pairs` reported 1048us -> 3718us while a single 12ms reference measured
    /// spread 1.01 and growth 1.99, perfectly clean, because both of its runs
    /// were long enough to be inflated *equally*. a ladder of doubling rungs
    /// sees it: each rung is exactly twice the work of the one before, so a
    /// ratio over ~2.6 says runs of that length are losing time the shorter
    /// ones are not, which is the machine talking, not the shape.
    fn machine(reps: usize) -> Vec<(u128, u128)> {
        let mut buf = vec![0u8; 4 << 20];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (i.wrapping_mul(7) ^ (i >> 9)) as u8;
        }
        let mut dst = vec![0u8; 4 << 20];
        let mut out = Vec::with_capacity(RUNGS.len());
        for &p in RUNGS.iter() {
            let mut v = Vec::with_capacity(reps);
            for _ in 0..reps {
                let t0 = std::time::Instant::now();
                for _ in 0..p {
                    dst.copy_from_slice(&buf);
                    let mut sum: u64 = 0;
                    for x in dst.iter() {
                        sum = sum.wrapping_add(*x as u64);
                    }
                    std::hint::black_box(sum);
                }
                v.push(t0.elapsed().as_nanos());
            }
            v.sort_unstable();
            out.push((v[0], v[v.len() / 2]));
        }
        out
    }

    /// the largest n -> 2n ratio across the ladder: the load signal. 2.0 means
    /// every rung doubled its time when it doubled its work, which is what a
    /// machine with the scheduler out of the way does
    fn ladder_growth(rungs: &[(u128, u128)]) -> f64 {
        rungs
            .windows(2)
            .map(|w| w[1].0 as f64 / w[0].0 as f64)
            .fold(0.0f64, f64::max)
    }

    #[test]
    fn shapes_scale_linearly() {
        // timing guard. what round 3 caught this test doing wrong, fixed:
        // every size comes from the shape's own generator (small.repeat(2)
        // doubles the *text* of a nested shape, not its depth, so it timed
        // a linear thing and called that a pass), each timing is the best
        // of several runs (interference only ever adds time, so the
        // shortest sample is the stable one), and n is big enough that the
        // smaller input costs milliseconds rather than timer noise. the
        // growth cap is what a shape may show when its parameter doubles:
        // 3.0 for anything that should be linear (quadratic would be 4.0),
        // higher for the shapes that are knowingly not linear, with why
        // they are not noted next to them.
        //
        // what round 4 caught still missing, also fixed now: a growth cap
        // alone cannot see a constant factor, so round 2's badge-flood
        // slowdown (131ms -> 472ms on an already quadratic shape) sailed
        // through - hence the absolute bound per shape. absolute bounds
        // are machine dependent, so they are scaled by a machine reference
        // measured in the same run.
        //
        // what the bounds are *not*: they are calibrated to this build, so
        // they catch a constant factor that appears from here on, not one
        // that is already in the baseline. round 2's badge slowdown was
        // 3.2x at this size, and the current baseline is the *slow* side of
        // it - a bound tight enough to fail e9e8d13 would fail today's build
        // too. the bound is a ratchet, not a memory.
        //
        // and on a fully loaded machine the guard can still report failures
        // it cannot attribute: contention makes individual timings inflate
        // unevenly, so a row can trip twice in a row on a busy core. the
        // printed reference spread and growth are the tell - if several
        // unrelated shapes move at once and either is over its bound, re-run
        // pinned to an idle core before believing it.
        if cfg!(debug_assertions) {
            return; // debug timings are dominated by unoptimized scanning
        }
        // the machine reference (see `machine`): its best sample says how fast
        // this box is, and its spread and its growth for a doubled pass count
        // say whether anything measured here can be trusted at all. prose,
        // which used to do this job, is a row in the table instead - so a
        // constant factor on the most common path fails the guard rather than
        // rescaling every other bound out of sight (R6-3)
        // the longest rung took 15.5ms on the box these bounds were set on;
        // twice that time doubles every bound here, and half of it halves them
        const MREF: f64 = 15_700_000.0;
        // the reference's own samples: idle they agree to ~1.05, and 1.5 skips
        // the run rather than reporting failures the machine caused
        const SPREAD: f64 = 1.5;
        // each rung is exactly twice the work of the one before, so growth past
        // this is runs of that length losing time to the scheduler that the
        // shorter ones are not
        const MGROW: f64 = 2.6;
        let rungs = machine(9);
        let (m1, mmed) = rungs[rungs.len() - 1];
        let scale = m1 as f64 / MREF;
        let spread = mmed as f64 / m1 as f64;
        let mgrowth = ladder_growth(&rungs);
        if scale > 2.2 || spread > SPREAD || mgrowth > MGROW {
            println!(
                "shape scaling: SKIPPED, the machine reference took {}us at its \
                 best and {}us at its median on its longest rung against a \
                 {MREF:.0}us reference (scale {scale:.2}x, spread {spread:.2}x, \
                 worst rung growth {mgrowth:.2}x: {}), so this machine is too \
                 busy to time anything",
                m1 / 1000,
                mmed / 1000,
                rungs
                    .windows(2)
                    .map(|w| format!("{:.2}", w[1].0 as f64 / w[0].0 as f64))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            return;
        }
        // (what it is, how to make it, n to time at, allowed growth at 2n,
        //  allowed time at 2n in microseconds)
        type Case = (&'static str, fn(usize) -> String, usize, f64, u128);
        let cases: &[Case] = &[
            // the raw-HTML floods: one unclosed construct per token, so a
            // span-local terminator cache is what keeps these linear
            ("unclosed comment flood", |n| "a <!-- ".repeat(n), 20000, 3.0, 5000),
            ("unclosed PI flood", |n| "a <?".repeat(n), 25000, 3.0, 4000),
            ("unclosed CDATA flood", |n| "a <![CDATA[".repeat(n), 12500, 3.0, 7000),
            ("unclosed declaration flood", |n| "a <!X ".repeat(n), 25000, 3.0, 4000),
            // inline floods that used to be quadratic before the arena
            ("emphasis pairs", |n| "*a* ".repeat(n), 25000, 3.0, 11000),
            ("emphasis openers", |n| "*a".repeat(n), 25000, 3.0, 7000),
            ("link tail flood", |n| "[](".repeat(n), 25000, 3.0, 6000),
            ("autolink flood", |n| "<http://".repeat(n), 25000, 3.0, 4000),
            ("bracket flood", |n| "[".to_string() + &"][[".repeat(n), 12500, 3.0, 60000),
            // emphasis runs broken by an escape: each `***` pairs with the
            // run after it, so the closer search hops through the earlier
            // pairs. it has to stop at the class floor on every hop, or the
            // walk is O(n) per closer (R4-2, 1.36s -> 5ms at n=40000)
            ("escaped-star emphasis flood", |n| "***\\".repeat(n), 20000, 3.0, 8000),
            ("star-bracket emphasis flood", |n| "***]***".repeat(n), 10000, 3.0, 6000),
            // `<` openers with a `>` far behind: each one is an autolink
            // candidate that must die at the next `<` rather than after a
            // full scan of the rest of the span (R4-6, 0.28s -> 10ms)
            ("autolink candidate flood", |n| {
                "__<?".repeat(n) + "a" + &"]]>".repeat(n)
            }, 20000, 3.0, 16000),
            // the round 5 link-tail family: a destination whose parens
            // never balance used to scan to the end of the span per
            // candidate (cmark bounds the depth at 32), and a resolved
            // link used to re-walk the whole opener stack to deactivate
            // earlier ones
            ("unbalanced link tail flood", |n| "(](u)[x]".repeat(n), 10000, 3.0, 19000),
            ("dead opener link flood", |n| "[]()[".repeat(n), 10000, 3.0, 4000),
            // container chains: past MAX_DEPTH the markers become text, so
            // the growth is linear in size again - but each level still
            // re-copies the rest of the buffer through the scratch, and
            // that allocator-bound work measures 2.1-3.0x here. the cap
            // sits under the quadratic 4.0 so a real quadratic growth in
            // one of these still fails (round 4: a 4.0 cap is exactly the
            // number it is supposed to catch)
            ("deep list chain", |n| "- ".repeat(n) + "a", 2000, 3.5, 40000),
            ("deep blockquote chain", |n| "> ".repeat(n) + "a", 4000, 3.8, 85000),
            ("deep quote-list chain", |n| "> - ".repeat(n) + "a", 2500, 3.5, 150000),
            ("ordered chain (one line)", |n| "1. ".repeat(n), 2000, 3.8, 75000),
            // the two shapes that were quadratic and unpinned until round 6
            // fixed the cause: a chain of nested emphasis pairs, and the
            // `_`/`*\(` shape whose cost switched on at particular n. both
            // were the captured-range post-pass in process_emphasis re-walking
            // every matched pair's interior, O(n) per level
            ("nested emphasis chain", |n| {
                "*a ".repeat(n) + "b" + &" a*".repeat(n)
            }, 25000, 3.0, 10000),
            ("underscore paren flood", |n| {
                "_".repeat(n) + "a" + &"*\\(_".repeat(n)
            }, 32001, 3.0, 14000),
            // the R6-1 shape: a chain of nested images. it is in the table so
            // its cost cannot creep back up, and in
            // `deep_inline_nesting_needs_no_stack` so its stack cannot
            ("deep image chain", |n| {
                "![".repeat(n) + "a" + &"](u)".repeat(n)
            }, 25000, 3.0, 12000),
            // plain prose, the shape the bounds used to be scaled by. it is a
            // row now (R6-3): scaling every bound by prose time meant a
            // constant factor on the most common path in the world could not
            // fail the guard, it just moved the goalposts
            ("prose", |n| "the quick brown fox jumps over the lazy dog ".repeat(n), 50000, 3.0, 5000),
            // the two shapes still superlinear, pinned so a fix shows up here
            // and a worse shape cannot silently return. they carry about 3x
            // absolute slack rather than the 4x of the linear rows because the
            // thing they are held against is a constant factor on top of a
            // growth that already passes: round 2's badge slowdown was
            // 131ms -> 472ms, a 3.6x that no growth cap can see
            // an escaped backtick leaves an unmatched run of 2 behind, and
            // every later run is 3 long, so each code span search walks to the
            // end of the span for a closer that never comes. cmark gives up on
            // a run once and steps past it, so it is linear here and we are
            // not; this is the shape that was quadratic from round 2 through
            // round 6 and still is
            ("escaped backtick flood", |n| ")\\````".repeat(n), 3000, 5.5, 195000),
            // linear in size times linear in container depth: doubling the
            // depth doubles the size as well, so 8x is the expected growth.
            // the indented shape measures 7.9-8.7x and the marker shape
            // 15.9-16.6x (its per-column markers cost more than the
            // size x depth model predicts), and round 4's complaint about
            // the old caps was that they sat on top of the measurement, so
            // these two carry about 25% of slack rather than 10%
            ("indented nested list", |n| {
                (0..n).map(|i| " ".repeat(2 * i) + "- a\n").collect()
            }, 200, 11.0, 220000),
            // same, with a marker per column instead of per level
            ("marker nested list", |n| format!("{}a", "  - ".repeat(n)).repeat(n), 200, 11.0, 500000),
            // two shapes from round 4's sweep that round 5's link-tail
            // fixes made linear: the destination depth bound and the
            // deactivation watermark. they stay in the table, now under
            // the linear cap, so the fix cannot quietly walk back
            ("def-line bracket flood", |n| {
                "  [x]: /u\n[".repeat(n)
            }, 4000, 3.0, 3500),
            ("cdata tail flood", |n| "](u)<?<![CDATA[".repeat(n), 4000, 3.0, 5000),
            // the third shape of that sweep: a chain of nested images. the
            // alt used to be rendered by recursing per level and the link
            // pass re-marked the node tail per link, both quadratic; it is
            // linear now, so it sits under the linear cap with a bigger n
            ("image tail flood", |n| {
                "![ \n".repeat(n) + "a" + &"](u)".repeat(n)
            }, 20000, 3.0, 12000),
            // the rest of the round-5 link-tail family, all linear now
            ("def-line bracket flood bare", |n| "[x]: /u\n[".repeat(n), 10000, 3.0, 8000),
            ("def-line paren flood", |n| {
                "[x]: /u\n([".repeat(n) + "a" + &"-->[x]".repeat(n)
            }, 8000, 3.0, 14000),
            ("def-line image flood", |n| "[x]: /u\n__![".repeat(n), 10000, 3.0, 10000),
            ("comment tail link flood", |n| {
                "([x]".repeat(n) + "a" + &"<!-- c -->\n](u)<".repeat(n)
            }, 10000, 3.0, 15000),
            ("autolink bracket flood", |n| "<http://](u)[[".repeat(n), 10000, 3.0, 8000),
            // three shapes from round 5's sweep that were *not* in the
            // link-tail family: emphasis runs either side of a marker,
            // quadratic for the same reason the badge flood was. round 6's
            // post-pass removal made two of them linear (0.67s -> 1.0ms and
            // 0.87s -> 1.8ms at ~300 KB) and left the third at 3.7x
            ("star backtick tail flood", |n| {
                "**".repeat(n) + "a" + &"!`***".repeat(n)
            }, 20000, 3.0, 6000),
            ("autolink star flood", |n| {
                "***".repeat(n) + "a" + &"]<a@b.c*".repeat(n)
            }, 20000, 3.0, 10000),
            ("quote-list star flood", |n| {
                "__1. <http://".repeat(n) + "a" + &"__".repeat(n)
            }, 3000, 5.5, 190000),
            // the badge flood (`*[_a` + `_](u)*` repeated) had been quadratic
            // since round 2, unpinned by a 5.5x cap because a growth cap on a
            // known-quadratic shape cannot see a constant factor. it is
            // linear now - the same post-pass was the cause - so it moves
            // under the linear cap at 20x the size, where a constant factor
            // has nowhere to hide either
            ("badge emphasis flood", |n| {
                "*[_a".repeat(n) + &"_](u)*".repeat(n)
            }, 20000, 3.0, 20000),
        ];
        // every shape is measured even when one fails, and the whole table
        // prints with `cargo test --release -- --nocapture`, so a cap that
        // is too tight (or a fix that made room to tighten one) is visible
        let mut rows = Vec::with_capacity(cases.len());
        let mut fails = Vec::new();
        // the growth of the rows that must be linear, printed as the reader's
        // own tell: a single regressed shape cannot move a median of
        // twenty-odd, while a busy machine inflates all of them at once. the
        // guard no longer *decides* on it (the machine reference above does),
        // because on the round-1 build most of these shapes are quadratic, so
        // the median sits at 4x and a median-based skip would skip the build
        // with the most regressions
        let mut linear = Vec::new();
        // what a row failed on, so a second timing can confirm it
        let mut tripped: Vec<usize> = Vec::new();
        // one pass over the table: measure, then say what (if anything) the
        // row failed on. the verdict is a string rather than a push into
        // `fails` so a row can be re-timed below before it counts
        let mut verdict: Vec<Option<String>> = Vec::with_capacity(cases.len());
        for (what, gen, n, cap, abs_us) in cases {
            let (a, b) = (gen(*n), gen(n * 2));
            // the same number of reps at both sizes: with 5 at n and 3 at
            // 2n, the 2n minimum is the noisier of the two, and on a busy
            // machine that asymmetry alone pushed linear shapes to 3-4x
            // (round 4: 30/30 runs failed with four cores loaded). equal
            // reps is what makes the ratios mean the same thing idle and
            // loaded, so no shape-dependent skip is needed
            let (t1, t2) = (best(&a, 5), best(&b, 5));
            let ratio = t2 as f64 / t1 as f64;
            if *cap <= 3.0 {
                linear.push(ratio);
            }
            let budget = *abs_us as f64 * 1000.0 * scale;
            rows.push(format!(
                "  {what}: {}us -> {}us = {:.2}x (cap {cap:.1}, abs {}us)",
                t1 / 1000,
                t2 / 1000,
                ratio,
                (budget / 1000.0) as u128
            ));
            if t1 <= 300_000 {
                // not a load question, and a re-timing cannot fix it: the row
                // is mis-sized, so it counts at once rather than going through
                // the retry below (round 6 saw a row that was too small to
                // time come back as "clean on a re-timing")
                fails.push(format!("{what}: n={n} is too small to time ({t1}ns)"));
                verdict.push(None);
                continue;
            }
            let bad = if ratio > *cap {
                Some(format!(
                    "{what}: {}us -> {}us is {:.1}x growth for a 2x input, over the {:.1}x cap",
                    t1 / 1000,
                    t2 / 1000,
                    ratio,
                    cap
                ))
            } else if t2 as f64 > budget {
                Some(format!(
                    "{what}: {}us at 2n is over the {}us absolute bound: the \
                     shape still grows {:.2}x, so this is a constant-factor \
                     regression, not a complexity one",
                    t2 / 1000,
                    (budget / 1000.0) as u128,
                    ratio
                ))
            } else {
                None
            };
            if bad.is_some() {
                tripped.push(verdict.len());
            }
            verdict.push(bad);
        }
        // a row that trips is timed again before it counts. on a shared
        // machine one unlucky sample can push a single row over its cap
        // while the rest of the table stays clean (the median below can be
        // a fair signal and one row still catch a scheduler hiccup), and a
        // real regression trips twice. the retry is the same shape with
        // more reps, so it is the more optimistic of the two readings
        for k in tripped {
            let (what, gen, n, cap, abs_us) = cases[k];
            let (a, b) = (gen(n), gen(n * 2));
            let (t1, t2) = (best(&a, 7), best(&b, 7));
            let ratio = t2 as f64 / t1 as f64;
            let budget = abs_us as f64 * 1000.0 * scale;
            let again = if ratio > cap || t2 as f64 > budget {
                format!(
                    "{what}: {}us -> {}us = {:.2}x on a second timing (cap \
                     {cap:.1}, abs bound {}us)",
                    t1 / 1000,
                    t2 / 1000,
                    ratio,
                    (budget / 1000.0) as u128
                )
            } else {
                String::new()
            };
            if !again.is_empty() {
                let first = verdict[k].take().unwrap();
                fails.push(format!("{first}\n  confirmed: {again}"));
            } else {
                rows[k] = format!("{}  [tripped once, clean on a re-timing]", rows[k]);
            }
        }
        // the reference again now the table is measured: contention that
        // starts partway through, or that happened to miss the first
        // window, still shows up as samples spreading out or as the longer
        // run losing more time to the scheduler than the shorter one
        let rungs2 = machine(9);
        let (d1, dmed) = rungs2[rungs2.len() - 1];
        let spread2 = dmed as f64 / d1 as f64;
        let mgrowth2 = ladder_growth(&rungs2);
        linear.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = linear[linear.len() / 2];
        println!(
            "shape scaling (machine reference {}us best / {}us median on its \
             longest rung against a {MREF:.0}us reference, scale {scale:.2}x, \
             spread {spread:.2}x, worst rung growth {mgrowth:.2}x; median \
             growth of the {} linear rows {median:.2}x):\n{}",
            m1 / 1000,
            mmed / 1000,
            linear.len(),
            rows.join("\n")
        );
        if spread2 > SPREAD || mgrowth2 > MGROW {
            println!(
                "reference after the table: {}us best, {}us median (spread \
                 {spread2:.2}x, worst rung growth {mgrowth2:.2}x: {}), too \
                 busy to time anything, ignoring the rows above",
                d1 / 1000,
                dmed / 1000,
                rungs2
                    .windows(2)
                    .map(|w| format!("{:.2}", w[1].0 as f64 / w[0].0 as f64))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            return;
        }
        // the median growth is printed, not acted on (see the note on `linear`
        // above). what the guard does about load is read the machine reference
        // twice, before the table and after it, and re-time any row that trips.
        // under *sustained* load a busy machine and a slower shape still look
        // alike for a single row, so the guard shows its working and the reader
        // decides: a real regression leaves the median at ~2.0 and names one or
        // two shapes; contention that is heavy enough to matter moves the
        // reference's spread or growth (skipped above) or shows up as several
        // unrelated shapes tripping at once
        assert!(
            fails.is_empty(),
            "{} failures:\n{}\n(machine reference {}us against a {MREF:.0}us \
             reference, scale {scale:.2}x, spread {spread:.2}x, growth \
             {mgrowth:.2}x, median linear growth {median:.2}x - if the machine \
             was busy, re-run pinned to an idle core)",
            fails.len(),
            fails.join("\n"),
            m1 / 1000,
        );
    }

    #[test]
    fn raw_html_token_fuzz_never_panic() {
        // the round-3 panic needed a closed construct, then a stray
        // terminator, then an unclosed opener of the same kind, all in one
        // span: 31 bytes of single-character noise never builds that, so
        // this generator works in construct-sized tokens
        let alpha: [&str; 14] = [
            "<!--", "-->", "<![CDATA[", "]]>", "<?", "?>", "<!X ", "<b>",
            "</b>", "a ", "\n", "![*a](u)*", "*__", "<!---->",
        ];
        let mut st: u64 = 0x9E3779B97F4A7C15;
        for _ in 0..4000 {
            st = st
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let n = 1 + (st >> 60) as usize; // 1..16 tokens
            let mut s = String::new();
            let mut r = st;
            for _ in 0..n {
                r = r
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                s.push_str(alpha[(r >> 33) as usize % alpha.len()]);
            }
            let _ = to_html(&s);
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
