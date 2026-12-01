//! lists and list items, and the questions the item gatherer asks about their content

use super::*;

/// what the block parser knows about where it is, for cmark-gfm's rules on task
/// list items
#[derive(Default)]
pub(crate) struct TaskCtx {
    /// the first line of the buffer blocks() is about to parse is the same
    /// source line as an enclosing item's marker (cmark-gfm gives no checkbox to
    /// an item that opens there: `- - [ ] x`)
    pub(crate) line_shared: bool,
    /// the list blocks() is about to start opens on such a line
    pub(crate) list_shared: bool,
    /// blockquote nesting depth (cmark-gfm applies no task lists inside one)
    pub(crate) in_quote: u32,
}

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
    let line = &content[i.min(content.len())..];
    // the definition may be indented (up to three columns) like any block; a
    // marked first line is paragraph text by definition, never a definition
    let (indent, k) = lead(line);
    indent < 4 && line.get(k) == Some(&b'[') && refs::parse_def_at(content, i).is_some()
}

/// true if any unmarked line of the content opens a footnote definition:
/// those interrupt a paragraph, so such content is not one paragraph and
/// must go through blocks(), which consumes the definition
pub(crate) fn fn_def_inside(content: &[u8]) -> bool {
    let mut i = 0;
    while i < content.len() {
        let le = line_end(content, i);
        let line = &content[i..le];
        if line.first() != Some(&LAZY) {
            let (ind, k) = lead(line);
            if ind < 4 && footnotes::fn_def_label(&line[k..]).is_some() {
                return true;
            }
        }
        i = if le < content.len() { le + 1 } else { le };
    }
    false
}

/// is the item content exactly one paragraph (leading/trailing blanks ok)?
pub(crate) fn is_single_paragraph(content: &[u8]) -> bool {
    let mut i = skip_blank_lines(content, 0);
    let mut first_line = true;
    while i < content.len() {
        let le = line_end(content, i);
        let line = &content[i..le];
        i = if le < content.len() { le + 1 } else { le };
        if is_blank(line) {
            // only trailing blanks may remain
            return skip_blank_lines(content, i) >= content.len();
        }
        let ind = vis_indent(line);
        if line.first() == Some(&LAZY) {
            // lazy text: needs paragraph() to strip the marker, so the
            // single-paragraph fast path must not inline it raw
            return false;
        }
        let rest = &line[ws_end(line)..];
        // a setext underline under the first line makes a heading
        if ind >= 4 || (!first_line && ind > 0) || starts_block(rest) || (first_line && html::starts_html_block(rest)) || (!first_line && matches!(rest.first(), Some(b'-' | b'=')) && is_setext_underline(rest)) {
            return false;
        }
        first_line = false;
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
    let rest = &line[ws_end(line)..];
    // with no paragraph open yet, a type-7 html line opens a block too
    if ind >= 4 || starts_block(rest) || html::starts_html_block(rest) {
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
/// what list() knows about an item's first line when it gathers the rest
#[derive(Clone, Copy)]
struct ItemHead {
    /// where the item starts in the item buffer
    istart: usize,
    /// the marker line had no content
    first_empty: bool,
    /// the first line's content opens a paragraph
    first_para: bool,
    content_indent: usize,
}

/// an item span with this bit set is a range of the source the list was gathered from, not of the item
/// buffer
const BORROWED: u32 = 1 << 31;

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
        let shared = std::mem::take(&mut self.task.list_shared);
        self.open_list(ordered, first_rest);

        // gather all items first: blank lines anywhere make the whole list
        // loose, and that must be known before the first item is rendered
        let mut loose = false;
        let mark = self.itembuf.len();
        let imark = self.itemspans.len();
        let mut rest_line: &[u8] = first_rest;

        loop {
            let istart = self.itembuf.len();
            let first_empty;
            let first_para;
            // where the first line's content sits in `src`, and how many bytes the re-indent added in
            // front of it: an item that turns out to be that one line alone is parsed from `src` itself
            let src_pos;
            let text_len;
            let rel;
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
                rel = item.len() - mark_len;
                src_pos = offset_in(src, &rest_line[i..]);
                text_len = rest_line.len() - i;
                // a task item with nothing after its checkbox behaves like an item
                // that opens on a blank line
                let blank_task = self.opt.tasklists
                    && self.task.in_quote == 0
                    && !(shared && self.itemspans.len() == imark)
                    && task_prefix(&rest_line[i..]).is_some_and(|(_, skip)| is_blank(&rest_line[i + skip..]));
                first_empty = blank_task || rest_line[i..].iter().all(|b| matches!(b, b' ' | b'\t' | b'\r'));
                item.extend_from_slice(&rest_line[i..]);
                // the content is a paragraph only if the re-indent above did
                // not push it past four columns: `-     code` is an item whose
                // first block is indented code, which takes no lazy
                // continuation, so the unindented line under it ends the item
                first_para = rel < 4 && opens_paragraph(&rest_line[i..], false) && !blank_task;
                item.push(b'\n');
            }
            let head = ItemHead { istart, first_empty, first_para, content_indent };
            let (ends_in_table, first_empty) = self.gather_item(src, pos, &mut loose, &head);

            // an item that is its first line alone, with nothing added to it, is `rest_line[i..]` and a
            // newline: bytes `src` already holds. a copy of it on the buffer stack lives for as long as
            // the item renders, which is the whole nesting depth times the line, so it is parsed in
            // place instead and the copy dropped at once
            let borrowed = match src_pos {
                Some(a)
                    if rel == 0
                        && text_len > 0
                        && self.itembuf.len() - istart == text_len + 1
                        && n < BORROWED as usize
                        && a + text_len < n
                        && src[a + text_len] == b'\n' =>
                {
                    Some(a)
                }
                _ => None,
            };
            if let Some(a) = borrowed {
                self.itembuf.truncate(istart);
                // the gather above grew the buffer to hold a copy nobody needs now: a nested list takes this
                // buffer for the whole time it renders, so every level of a deep chain would keep its own
                // line-sized allocation alive. a small one is cheaper to keep for the next item
                if self.itembuf.is_empty() && self.itembuf.capacity() > 16384 {
                    self.itembuf = Vec::new();
                }
                self.itemspans.push((a as u32 | BORROWED, (a + text_len + 1) as u32, content_indent as u32));
            } else {
                self.itemspans.push((istart as u32, self.itembuf.len() as u32, content_indent as u32));
            }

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
            if ind >= 4 || (!first_empty && ind >= content_indent) {
                break;
            }
            let r = &line[k..];
            match list_marker(r) {
                Some((o2, _ml2, co2, d2)) if o2 == ordered && d2 == delim => {
                    // cmark-gfm counts a table that ends its item as a trailing
                    // blank line, which makes the list loose
                    if scan != *pos || ends_in_table {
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
            let content = if s & BORROWED != 0 { &src[(s & !BORROWED) as usize..e as usize] } else { &buf[s as usize..e as usize] };
            self.list_item(content, loose, ci as usize, shared && i == imark);
        }
        self.itemspans.truncate(imark);
        self.itembuf = buf;
        self.itembuf.truncate(mark);
        self.out.push_str(if ordered { "</ol>\n" } else { "</ul>\n" });
    }

    /// the `<ol>` / `<ul>` start tag
    #[inline(always)]
    fn open_list(&mut self, ordered: bool, first_rest: &[u8]) {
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
    }

    /// gathers the continuation lines of the item whose first line is already
    /// in the item buffer (at `h.istart`): lazy text, nested blocks, fences and
    /// blank lines, stopping at the first line that is not part of the item.
    /// sets `loose` when a blank line makes the list loose
    #[inline(always)]
    fn gather_item(&mut self, src: &[u8], pos: &mut usize, loose: &mut bool, h: &ItemHead) -> (bool, bool) {
        let ItemHead { istart, mut first_empty, first_para, content_indent } = *h;
        let n = src.len();
    let mut fence: Option<(u8, usize)> = None;
    let mut html_open: Option<html::OpenEnd> = None;
    let first = &self.itembuf[istart..self.itembuf.len() - 1];
    fence_transition(&mut fence, first);
    if fence.is_none() {
        html_transition(&mut html_open, first);
    }
    let mut inner_ci: Option<usize> = None;
    // the fence and html tracking above serves blank lines; this one serves
    // the lazy decision, which must know about html blocks of types 6 and 7
    // and about blocks inside nested containers too
    let mut leaf = leaf::Leaf::new();
    let first_in_leaf = leaf.line(first, false);
    let mut last_was_para = first_para && !first_in_leaf;
    // inside a table whose header and delimiter row this item holds
    let mut in_table = tables::NO_TABLE;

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
            leaf.blank();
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
                    in_table = tables::NO_TABLE;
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
                        *loose = true;
                    }
                    inner_ci = None;
                    *pos = scan2;
                    for _ in 0..blanks {
                        self.itembuf.push(b'\n');
                    }
                    last_was_para = false;
                    in_table = tables::NO_TABLE;
                    continue 'cont;
                }
            }
            break;
        }
        if ind >= content_indent {
            *pos = after;
            // content after an empty marker line: the item is no longer empty,
            // so a blank line no longer ends it
            first_empty = false;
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
            let was_table = in_table;
            last_was_para = if leaf.line(content, last_was_para) {
                in_table = tables::NO_TABLE;
                false
            } else {
                self.para_state(content, &self.itembuf[istart..ls], last_was_para, &mut in_table)
            };
            if was_table == tables::TABLE_HEAD_ONLY && in_table == tables::NO_TABLE {
                // something follows the table inside the item: loose, as above
                *loose = true;
            }
            continue 'cont;
        }
        let r = &line[k..];
        // lazy paragraph continuation: text that cannot start a new
        // block at this level keeps the item's paragraph open; a line
        // indented 4+ columns can only be indented code, which cannot
        // interrupt a paragraph, so it is lazy text
        if last_was_para
            && (!starts_block(r) || ind >= 4)
            && !(self.opt.footnotes && ind < 4 && footnotes::fn_def_label(r).is_some())
        {
            *pos = after;
            let item = &mut self.itembuf;
            // a line that looks like a block start, a setext underline or a table
            // delimiter row is still only paragraph text here: mark it so reparsing
            // the item keeps it in the paragraph
            if starts_block(r) || matches!(r[0], b'-' | b'=') && is_setext_underline(r) || (self.opt.tables && tables::delim_row(r, &mut Vec::new())) {
                self.lazy_used = true;
                item.push(LAZY);
            }
            item.extend_from_slice(r);
            item.push(b'\n');
            continue 'cont;
        }
        break;
    }
        (in_table == tables::TABLE_HEAD_ONLY, first_empty)
    }

    pub(crate) fn list_item(&mut self, content: &[u8], loose: bool, content_indent: usize, shared: bool) {
        self.cr();
        self.out.push_str("<li>");
        let task = if self.opt.tasklists && self.task.in_quote == 0 && !shared { task_prefix(content) } else { None };
        if let Some((checked, _)) = task {
            self.out.push_str(if checked {
                "<input type=\"checkbox\" checked=\"\" disabled=\"\" /> "
            } else {
                "<input type=\"checkbox\" disabled=\"\" /> "
            });
        }
        if content[task.map_or(0, |t| t.1)..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r' || b == b'\n') {
            // empty item: no children, so cmark emits no newline inside
            self.out.push_str("</li>\n");
            return;
        }
        let after_box = &content[task.map_or(0, |t| t.1)..];
        if !loose
            && is_single_paragraph(content)
            && !opens_with_def(after_box)
            && !(self.opt.footnotes && fn_def_inside(after_box))
            && !(self.opt.tables && tables::has_delim_line(content))
        {
            self.inline(content[task.map_or(0, |t| t.1)..].trim_ascii());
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
            self.task.line_shared = true;
            match task {
                // the text after the checkbox is paragraph text, whatever it
                // looks like: a marker byte keeps it from being read as a block
                // (a definition after it is still a definition)
                Some((_, skip)) if !is_blank(&after_box[..line_end(after_box, 0)]) && !opens_with_def(after_box) => {
                    let mut text = Vec::with_capacity(content.len() - skip + 1);
                    self.lazy_used = true;
                    text.push(LAZY);
                    text.extend_from_slice(&content[skip..]);
                    self.blocks(&text);
                }
                Some((_, skip)) => self.blocks(&content[skip..]),
                None => self.blocks(content),
            }
            self.base = base;
            self.depth -= 1;
            self.in_tight = saved;
        }
        self.out.push_str("</li>\n");
    }
}

/// does the item content open with a task list checkbox, `[ ]`, `[x]` or `[X]`
/// followed by a space or tab? (checked?, bytes to skip). only the first line
/// of the item counts, as in cmark-gfm
pub(crate) fn task_prefix(content: &[u8]) -> Option<(bool, usize)> {
    let (ind, k) = lead(content);
    if ind >= 4 || content.get(k) != Some(&b'[') || content.get(k + 2) != Some(&b']') {
        return None;
    }
    let mark = *content.get(k + 1)?;
    if !matches!(mark, b' ' | b'x' | b'X') || !matches!(content.get(k + 3), Some(b' ' | b'\t')) {
        return None;
    }
    // cmark-gfm decides "checked" by searching the whole first line for `[x]`
    // or `[X]`, so `[ ] [x]` is a checked box
    let first = &content[..line_end(content, 0)];
    let checked = first.windows(3).any(|w| w == b"[x]" || w == b"[X]");
    Some((checked, k + 4))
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
