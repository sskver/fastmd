//! the block loop and paragraphs

use super::*;

pub(crate) fn emit_code_line(out: &mut String, line: &[u8], cols: usize) {
    let (b, sp) = dedent(line, 0, cols);
    for _ in 0..sp {
        out.push(' ');
    }
    escape_html_to(&line[b..], out, Esc::Raw);
    out.push('\n');
}

impl Converter<'_> {
    pub(crate) fn blocks(&mut self, src: &[u8]) {
        let n = src.len();
        let mut pos = 0;
        let shared_first = std::mem::take(&mut self.task.line_shared);
        // only the document itself maps line positions to document positions:
        // nested calls work on a synthesized buffer (a blockquote's stripped
        // lines, a list item's dedented copy) whose offsets mean nothing to the
        // definition dry run, so `consumed` keeps the enclosing document line
        let top = std::ptr::eq(src, self.doc);
        // where the definition just consumed ended: the paragraph it came from
        // was still open when the next line was read, so a line that cannot
        // interrupt a paragraph continues it as text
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
                self.indented_code(src, &mut pos, line);
                continue;
            }

            // fenced code
            if (rest[0] == b'`' || rest[0] == b'~') && self.fenced_code(src, &mut pos, indent, rest) {
                continue;
            }

            // ATX heading
            if rest[0] == b'#' && self.atx_heading(rest) {
                continue;
            }

            // blockquote (at the depth cap the marker is just text)
            if rest[0] == b'>' && self.depth < MAX_DEPTH {
                self.blockquote(src, &mut pos, line, indent, rest);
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
                    self.task.list_shared = shared_first && ls == 0;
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
            // link reference definition: consumed, renders as nothing,
            // and feeds the reference map for any later use
            if indent < 4 && rest[0] == b'[' {
                // with footnotes on, a `[^` line tries the footnote scanner
                // first; a candidate it rejects (whitespace, empty, over-long
                // label) still gets its chance as a link definition
                let mut consumed = false;
                if self.opt.footnotes && rest.get(1) == Some(&b'^') && self.depth < MAX_DEPTH {
                    if let Some(end) = self.footnote_def(src, ls) {
                        pos = end;
                        // a footnote definition is a container, not a
                        // paragraph fragment: unlike a link definition it
                        // leaves no open paragraph behind, so the next line
                        // gets its normal block dispatch (cmark-gfm: `[^a]:t`
                        // followed by `-` starts an empty list)
                        def_end = usize::MAX;
                        consumed = true;
                    }
                }
                if !consumed {
                    if let Some((label, def, end)) = refs::parse_def_at(src, ls) {
                        let key = refs::normalize(&label);
                        self.refs.entry(key).or_insert(std::rc::Rc::new(def));
                        pos = end;
                        def_end = end;
                        consumed = true;
                    }
                }
                if consumed {
                    continue;
                }
            }

            // paragraph
            self.paragraph(src, &mut pos, line);
        }
    }

    /// an indented code block starting at `line`
    fn indented_code(&mut self, src: &[u8], pos: &mut usize, line: &[u8]) {
        let n = src.len();
        self.cr();
        self.out.push_str("<pre><code>");
        let floor = self.out.len();
        if !self.collect {
            emit_code_line(&mut self.out, line, 4);
        }
        while *pos < n {
            let le2 = line_end(src, *pos);
            let l2 = &src[*pos..le2];
            let after = if le2 < n { le2 + 1 } else { le2 };
            let (i2, k2) = lead(l2);
            if k2 >= l2.len() {
                // blank line: whitespace past the code indent is
                // content, anything less renders as an empty line
                if self.collect {
                } else if i2 >= 4 {
                    emit_code_line(&mut self.out, l2, 4);
                } else {
                    self.out.push('\n');
                }
                *pos = after;
                continue;
            }
            if i2 < 4 {
                break;
            }
            if !self.collect {
                emit_code_line(&mut self.out, l2, 4);
            }
            *pos = after;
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
    }

    /// a fenced code block opening at `rest` (`indent` columns in); false if
    /// the line is not a fence
    fn fenced_code(&mut self, src: &[u8], pos: &mut usize, indent: usize, rest: &[u8]) -> bool {
        let n = src.len();
        let fc = rest[0];
        let flen = byte_run(rest, fc);
        if flen < 3 {
            return false;
        }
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
            while *pos < n {
                let le2 = line_end(src, *pos);
                let l2 = &src[*pos..le2];
                *pos = if le2 < n { le2 + 1 } else { le2 };
                let (i2, k2) = lead(l2);
                if i2 < find + 4 && l2.len() - k2 >= flen && l2[k2] == fc {
                    let r2 = byte_run(&l2[k2..], fc);
                    if r2 >= flen && l2[k2 + r2..].trim_ascii().is_empty() {
                        break;
                    }
                }
                // strip up to the fence's own indent (whitespace only)
                if self.collect {
                    continue;
                }
                let (b, sp) = dedent(l2, 0, find.min(i2));
                for _ in 0..sp {
                    self.out.push(' ');
                }
                escape_html_to(&l2[b..], &mut self.out, Esc::Raw);
                self.out.push('\n');
            }
            self.out.push_str("</code></pre>\n");
            return true;
        }
        false
    }

    /// an ATX heading line; false if `rest` is not one
    fn atx_heading(&mut self, rest: &[u8]) -> bool {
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
            return true;
        }
        false
    }

    /// a blockquote opening at `rest`: gathers its lines (plus lazy
    /// continuations), parses them as a nested document and renders it
    #[inline(never)]
    fn blockquote(&mut self, src: &[u8], pos: &mut usize, line: &[u8], indent: usize, rest: &[u8]) {
        let n = src.len();
        let mark = self.scratch.len();
        let (first_at, first_added) = bq_strip(line, indent, self.base, &mut self.scratch);
        self.scratch.push(b'\n');
        // where the first line's text sits in `src`: a quote that is that one line alone is parsed from
        // `src` itself, as an item is (see lists::BORROWED)
        let first_src = offset_in(src, &line[first_at..]);
        let text_len = line.len() - first_at;
        let mut in_table = tables::NO_TABLE;
        // a fence or html block inside the quote is no paragraph: an
        // unmarked line after it ends the quote instead of continuing it
        let mut leaf = leaf::Leaf::new();
        let mut last_was_para = {
            let content = &self.scratch[mark..self.scratch.len() - 1];
            !leaf.line(content, false) && opens_paragraph(content, false)
        };
        loop {
            if *pos >= n {
                break;
            }
            let le2 = line_end(src, *pos);
            let l2 = &src[*pos..le2];
            let after = if le2 < n { le2 + 1 } else { le2 };
            let (i2, k2) = lead(l2);
            if k2 >= l2.len() {
                break; // blank
            }
            // '>' at 4+ spaces can't open a quote: with a paragraph
            // open it is lazy text, otherwise the quote ends
            if i2 < 4 && l2.get(k2) == Some(&b'>') {
                *pos = after;
                let m2 = self.scratch.len();
                bq_strip(l2, i2, self.base, &mut self.scratch);
                self.scratch.push(b'\n');
                let content = &self.scratch[m2..self.scratch.len() - 1];
                last_was_para = if is_blank(content) {
                    leaf.blank();
                    self.para_state(content, &self.scratch[mark..m2], last_was_para, &mut in_table)
                } else if leaf.line(content, last_was_para) {
                    in_table = tables::NO_TABLE;
                    false
                } else {
                    self.para_state(content, &self.scratch[mark..m2], last_was_para, &mut in_table)
                };
            } else if last_was_para
                && (i2 >= 4
                    || (!starts_block(&l2[k2..])
                        && !(self.opt.footnotes
                            && footnotes::fn_def_label(&l2[k2..]).is_some())))
            {
                // lazy continuation: plain text keeps the quote open
                // (an open paragraph beats indented code); a footnote
                // definition line is claimed by the extension, not lazy;
                // the lazy marker marks it - lazy lines can't be setext
                // underlines. a line already marked deeper keeps one marker
                *pos = after;
                let (ltext, _) = strip_lazy_marker(&l2[k2..]);
                self.lazy_used = true;
                self.scratch.push(LAZY);
                self.scratch.extend_from_slice(ltext);
                self.scratch.push(b'\n');
            } else {
                break;
            }
        }
        self.cr();
        self.out.push_str("<blockquote>\n");
        let end = self.scratch.len();
        // a quote of one line, nothing re-indented in front of it and a newline after it in `src`, is
        // that line's text and the newline: the bytes `src` already holds. a copy on the buffer stack
        // lives as long as the quote renders, which is the nesting depth times the line
        let borrowed = match first_src {
            Some(a)
                if first_added == 0
                    && text_len > 0
                    && end - mark == text_len + 1
                    && n < (1 << 31)
                    && a + text_len < n
                    && src[a + text_len] == b'\n' =>
            {
                Some(a)
            }
            _ => None,
        };
        if borrowed.is_some() {
            self.scratch.truncate(mark);
            // the gather grew the buffer for a copy nobody needs: nested quotes would each keep one
            if self.scratch.is_empty() && self.scratch.capacity() > 16384 {
                self.scratch = Vec::new();
            }
        }
        let buf = std::mem::take(&mut self.scratch);
        let tight = std::mem::replace(&mut self.in_tight, false);
        self.depth += 1;
        // the columns the first line's prefix took (indent, `>` and the
        // space after it): the buffer starts that far into the line
        let base = self.base;
        self.base = base + indent + 1 + usize::from(matches!(rest.get(1), Some(b' ' | b'\t')));
        self.task.in_quote += 1;
        let content: &[u8] = match borrowed {
            Some(a) => &src[a..a + text_len + 1],
            None => &buf[mark..end],
        };
        self.blocks(content);
        self.task.in_quote -= 1;
        self.base = base;
        self.depth -= 1;
        self.in_tight = tight;
        self.scratch = buf;
        self.scratch.truncate(mark);
        self.out.push_str("</blockquote>\n");
    }

    pub(crate) fn paragraph(&mut self, src: &[u8], pos: &mut usize, first_line: &[u8]) {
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
        // where the header of a table starts in the scratch buffer (the delimiter
        // row that proves it was just read); usize::MAX when there is none
        let mut table_hs = usize::MAX;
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
                // a marked lazy line is paragraph text by definition:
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
                // a footnote definition interrupts a paragraph (cmark-gfm);
                // a link definition may not
                if self.opt.footnotes
                    && self.depth < MAX_DEPTH
                    && footnotes::fn_def_label(rest).is_some()
                {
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
                if self.opt.tables {
                    if let Some(hs) = self.table_header(mark, rest) {
                        *pos = if le < n { le + 1 } else { le };
                        table_hs = hs;
                        break;
                    }
                }
            }
            self.scratch.push(b'\n');
            self.scratch.extend_from_slice(&line[k..]);
            *pos = if le < n { le + 1 } else { le };
        }
        if table_hs != usize::MAX {
            return self.paragraph_then_table(src, pos, mark, table_hs);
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
