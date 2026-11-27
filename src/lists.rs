//! lists and list items, and the questions the item gatherer asks about their content

use super::*;

/// is the block at `pos` a link reference definition with nothing but
/// blank lines after it within this item? when the item is parsed the
/// definition is consumed and renders as nothing, so the item is left
/// with a single block and the blank line before it separated no two
/// blocks (cmark's looseness rule)
pub(crate) fn def_ends_item(src: &[u8], pos: usize, content_indent: usize) -> bool {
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
pub(crate) fn opens_with_def(content: &[u8]) -> bool {
    let i = skip_blank_lines(content, 0);
    if content.get(i) == Some(&1) {
        // a marked (or escaped-control) first line is paragraph text by
        // definition, never a definition
        return false;
    }
    content.get(i) == Some(&b'[') && refs::parse_def_at(content, i).is_some()
}

/// is the item content exactly one paragraph (leading/trailing blanks ok)?
pub(crate) fn is_single_paragraph(content: &[u8]) -> bool {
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
pub(crate) fn starts_with_paragraph(content: &[u8]) -> bool {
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
impl Converter<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn list(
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
                // first block is indented code, which takes no lazy
                // continuation, so the unindented line under it ends the item
                first_para = rel < 4 && opens_paragraph(&rest_line[i..], false);
                item.push(b'\n');
            }
            let mut fence: Option<(u8, usize)> = None;
            let mut html_open: Option<html::OpenEnd> = None;
            let first = &self.itembuf[istart..self.itembuf.len() - 1];
            fence_transition(&mut fence, first);
            if fence.is_none() {
                html_transition(&mut html_open, first);
            }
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
                    // blank lines inside a fenced block or an open html block
                    // (types 1-5) are just content and do not make the list loose
                    if fence.is_some() || html_open.is_some() {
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
                            // a blank before a definition that is the item's
                            // last block does not loosen the list: the
                            // definition renders as nothing, so the item still
                            // holds one block (cmark agrees); one with more
                            // content after it does. the blanks and the
                            // definition still go in the item buffer, since
                            // dedented they are a definition rather than code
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
                    if html_open.is_none() {
                        fence_transition(&mut fence, content);
                    }
                    if fence.is_none() {
                        html_transition(&mut html_open, content);
                    }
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
                    item.extend_from_slice(r);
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
            // item's content (else it nests inside it) - except for an empty
            // item, which holds no content to nest in, so `-\n\n  -` is one
            // list with two empty items in cmark, not two lists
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

    pub(crate) fn list_item(&mut self, content: &[u8], loose: bool, content_indent: usize) {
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
            // the definition dry run needs no suppression here: it latches
            // `scanned`, so it runs once per document, and `consumed` is the
            // enclosing document line, behind everything this item holds
            self.blocks(content);
            self.base = base;
            self.depth -= 1;
            self.in_tight = saved;
        }
        self.out.push_str("</li>\n");
    }
}

/// track an open html block (types 1-5) across item lines, the way
/// `fence_transition` tracks a fence: the line that opens it, and the line
/// that closes it, both belong to it
fn html_transition(open: &mut Option<html::OpenEnd>, content: &[u8]) {
    if let Some(end) = open {
        if html::open_end_hit(end, content) {
            *open = None;
        }
        return;
    }
    let mut rest = content;
    // a few levels of inner list marker are enough: the cheap strip below keeps
    // each level O(1), where list_marker's thematic-break scan would walk the
    // whole line and make a deep chain of `- ` quadratic
    for _ in 0..4 {
        let (ind, k) = lead(rest);
        if ind >= 4 || k >= rest.len() {
            return;
        }
        let t = &rest[k..];
        if t[0] == b'<' {
            if let Some(end) = html::open_end(t) {
                if !html::open_end_hit(&end, t) {
                    *open = Some(end);
                }
            }
            return;
        }
        let skip = match t[0] {
            b'-' | b'*' | b'+' if matches!(t.get(1), Some(b' ' | b'\t')) => 1,
            b'0'..=b'9' => {
                let d = byte_run_digits(t);
                if d <= 9
                    && matches!(t.get(d), Some(b'.' | b')'))
                    && matches!(t.get(d + 1), Some(b' ' | b'\t'))
                {
                    d + 1
                } else {
                    return;
                }
            }
            _ => return,
        };
        rest = &t[skip..];
    }
}
