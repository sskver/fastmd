//! GFM tables (opt-in, see `Options::tables`): a header line followed by a
//! delimiter row, then body rows up to a blank line or the next block.
//! the rules follow cmark-gfm, which is the reference the kit compares with

use super::*;

/// byte ranges of the cells of one table row, trimmed. a leading pipe and a
/// trailing pipe are optional; `\|` does not split (pipes split even inside
/// code spans, as in cmark-gfm)
pub(crate) fn cells(line: &[u8], out: &mut Vec<(usize, usize)>) {
    out.clear();
    let n = line.len();
    let mut i = ws_end(line);
    if line.get(i) == Some(&b'|') {
        i += 1;
    }
    while i < n {
        // one cell: up to the next unescaped pipe or the end of the line
        let start = i;
        while i < n && line[i] != b'|' {
            i += if line[i] == b'\\' && line.get(i + 1) == Some(&b'|') { 2 } else { 1 };
        }
        let (mut s, mut e) = (start, i);
        while s < e && matches!(line[s], b' ' | b'\t') {
            s += 1;
        }
        while e > s && matches!(line[e - 1], b' ' | b'\t' | b'\r') {
            e -= 1;
        }
        let at_pipe = i < n;
        // text after the last pipe that is only whitespace is no cell
        if at_pipe || s < e {
            out.push((s, e));
        }
        i += 1; // past the pipe
    }
}

/// parse a delimiter row into per-column alignment bytes (b'l', b'c', b'r' or
/// 0 for none). None if the line is not one
pub(crate) fn delim_row(line: &[u8], aligns: &mut Vec<u8>) -> bool {
    // cheap reject: prose never starts with one of these and holds only these
    let k = ws_end(line);
    if !matches!(line.get(k), Some(b'|' | b'-' | b':')) {
        return false;
    }
    if !line.iter().all(|&b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t' | b'\r')) {
        return false;
    }
    aligns.clear();
    let n = line.len();
    let mut i = k;
    if line[i] == b'|' {
        i += 1;
    }
    loop {
        while i < n && matches!(line[i], b' ' | b'\t' | b'\r') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let left = line[i] == b':';
        if left {
            i += 1;
        }
        let dashes = byte_run(&line[i..], b'-');
        if dashes == 0 {
            return false;
        }
        i += dashes;
        let right = line.get(i) == Some(&b':');
        if right {
            i += 1;
        }
        aligns.push(match (left, right) {
            (true, true) => b'c',
            (true, false) => b'l',
            (false, true) => b'r',
            _ => 0,
        });
        while i < n && matches!(line[i], b' ' | b'\t' | b'\r') {
            i += 1;
        }
        if i >= n {
            break;
        }
        if line[i] != b'|' {
            return false;
        }
        i += 1;
    }
    !aligns.is_empty()
}

/// where a container is in a table, for deciding what a following unindented
/// line may do: no table, a header and delimiter row only, or body rows too.
/// cmark-gfm counts a table without body rows that ends an item (or has
/// something after it) as a trailing blank line, which makes the list loose
pub(crate) const NO_TABLE: u8 = 0;
pub(crate) const TABLE_HEAD_ONLY: u8 = 1;
pub(crate) const TABLE_ROWS: u8 = 2;

/// does any line of `content` look like a delimiter row? (an item holding
/// one is not a single paragraph)
pub(crate) fn has_delim_line(content: &[u8]) -> bool {
    let mut aligns = Vec::new();
    let mut i = 0;
    while i < content.len() {
        let le = line_end(content, i);
        if delim_row(&content[i..le], &mut aligns) {
            return true;
        }
        i = le + 1;
    }
    false
}

impl Converter<'_> {
    /// the delimiter row `rest` just read under the paragraph gathered since
    /// `mark` in the scratch buffer: where its header line starts, if the last
    /// gathered line is a header with as many cells as the row (the row's
    /// alignments are left in `table_aligns`)
    pub(crate) fn table_header(&mut self, mark: usize, rest: &[u8]) -> Option<usize> {
        if !delim_row(rest, &mut self.table_aligns) {
            return None;
        }
        let hs = self.scratch[mark..].iter().rposition(|&b| b == b'\n').map_or(mark, |i| mark + i + 1);
        let mut spans = Vec::new();
        cells(&self.scratch[hs..], &mut spans);
        (spans.len() == self.table_aligns.len()).then_some(hs)
    }

    /// the paragraph lines before the table header (if any), then the table
    #[inline(never)]
    pub(crate) fn paragraph_then_table(&mut self, src: &[u8], pos: &mut usize, mark: usize, hs: usize) {
        let buf = std::mem::take(&mut self.scratch);
        let aligns = std::mem::take(&mut self.table_aligns);
        if hs > mark {
            let mut end = hs - 1;
            while end > mark && matches!(buf[end - 1], b' ' | b'\t' | b'\r' | b'\n') {
                end -= 1;
            }
            if self.in_tight {
                self.inline(&buf[mark..end]);
            } else {
                self.cr();
                self.out.push_str("<p>");
                self.inline(&buf[mark..end]);
                self.out.push_str("</p>\n");
            }
        }
        self.table(src, pos, &buf[hs..], &aligns);
        self.scratch = buf;
        self.scratch.truncate(mark);
        self.table_aligns = aligns;
    }

    /// is a paragraph still open after `content`, a line just added to an
    /// enclosing container's buffer, given whether one was open before it
    /// (`prev` is the buffer before the line)? the same as `opens_paragraph`,
    /// except that a table's delimiter row and its body rows are not paragraph
    /// text: no lazy continuation may follow them
    #[inline]
    pub(crate) fn para_state(&self, content: &[u8], prev: &[u8], open: bool, in_table: &mut u8) -> bool {
        if self.opt.tables {
            let (ind, k) = lead(content);
            if *in_table != NO_TABLE {
                let rest = &content[k.min(content.len())..];
                let mut spans = Vec::new();
                if ind < 4 && k < content.len() && !starts_block(rest) && !(rest[0] == b'<' && html::starts_html_block(rest)) {
                    cells(content, &mut spans);
                    if !spans.is_empty() {
                        *in_table = TABLE_ROWS;
                        return false;
                    }
                }
                *in_table = NO_TABLE;
                return opens_paragraph(content, false);
            }
            let mut aligns = Vec::new();
            if open && ind < 4 && !starts_block(&content[k..]) && delim_row(content, &mut aligns) {
                let prev = prev.strip_suffix(b"\n").unwrap_or(prev);
                let header = &prev[prev.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1)..];
                let mut spans = Vec::new();
                cells(header, &mut spans);
                // a header that opens an inner container (`1. a|b`) makes the line
                // under it lazy text of that container's paragraph, not a delimiter row
                let inner = starts_block(&header[ws_end(header)..]);
                if spans.len() == aligns.len() && !inner && !is_setext_underline(&content[k..]) {
                    *in_table = TABLE_HEAD_ONLY;
                    return false;
                }
            }
        }
        opens_paragraph(content, open)
    }

    /// the table whose header is `header` and delimiter row gave `aligns`;
    /// `*pos` is just past the delimiter row and ends up past the last body row
    pub(crate) fn table(&mut self, src: &[u8], pos: &mut usize, header: &[u8], aligns: &[u8]) {
        let n = src.len();
        self.cr();
        self.out.push_str("<table>\n<thead>\n");
        let mut spans = Vec::new();
        let mut text = Vec::new();
        cells(header, &mut spans);
        self.table_row(header, aligns, "th", &spans, &mut text);
        self.out.push_str("</thead>\n");
        let mut body = false;
        while *pos < n {
            let le = line_end(src, *pos);
            let line = &src[*pos..le];
            let (ind, k) = lead(line);
            if k >= line.len() || ind >= 4 {
                break;
            }
            let rest = &line[k..];
            // anything that starts a block ends the table (a table is not an
            // open paragraph, so nothing is barred from interrupting it);
            // so does a footnote definition, extension notwithstanding
            if line[0] == LAZY
                || starts_block(rest)
                || (rest[0] == b'<' && html::starts_html_block(rest))
                || (self.opt.footnotes && footnotes::fn_def_label(rest).is_some())
            {
                break;
            }
            cells(line, &mut spans);
            if spans.is_empty() {
                break; // a lone pipe is no row
            }
            if !body {
                self.out.push_str("<tbody>\n");
                body = true;
            }
            self.table_row(line, aligns, "td", &spans, &mut text);
            *pos = if le < n { le + 1 } else { le };
        }
        if body {
            self.out.push_str("</tbody>\n");
        }
        self.out.push_str("</table>\n");
    }

    fn table_row(&mut self, line: &[u8], aligns: &[u8], tag: &str, spans: &[(usize, usize)], text: &mut Vec<u8>) {
        self.out.push_str("<tr>\n");
        for (c, &align) in aligns.iter().enumerate() {
            self.out.push('<');
            self.out.push_str(tag);
            match align {
                b'l' => self.out.push_str(" align=\"left\""),
                b'c' => self.out.push_str(" align=\"center\""),
                b'r' => self.out.push_str(" align=\"right\""),
                _ => {}
            }
            self.out.push('>');
            if let Some(&(s, e)) = spans.get(c) {
                // `\|` is a pipe in the cell text
                text.clear();
                let cell = &line[s..e];
                let mut i = 0;
                while i < cell.len() {
                    if cell[i] == b'\\' && cell.get(i + 1) == Some(&b'|') {
                        i += 1;
                    }
                    text.push(cell[i]);
                    i += 1;
                }
                self.inline(text);
            }
            self.out.push_str("</");
            self.out.push_str(tag);
            self.out.push_str(">\n");
        }
        self.out.push_str("</tr>\n");
    }
}
