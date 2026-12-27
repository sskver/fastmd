//! the gfm extensions as hooks into the block algorithm, the way cmark-gfm has them: a hook that can
//! open a block from a line the core did not claim, and one that says whether an open extension
//! block continues on a line. tables, task list boxes and footnote definitions are all of that
//! shape, so a new block syntax is one more arm here.

use super::*;

#[inline]
fn is_spacechar(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | 0x0b | 0x0c)
}

fn scan_cell_end(s: &[u8], off: usize) -> usize {
    if off < s.len() && s[off] == b'|' {
        let mut i = off + 1;
        while i < s.len() && is_spacechar(s[i]) {
            i += 1;
        }
        i - off
    } else {
        0
    }
}

/// a run of cell text: anything but a pipe or a line break, where `\|` is no pipe
fn scan_cell(s: &[u8], off: usize) -> usize {
    let mut i = off;
    while i < s.len() {
        match s[i] {
            b'|' | b'\r' | b'\n' => break,
            b'\\' if s.get(i + 1) == Some(&b'|') => i += 2,
            _ => i += 1,
        }
    }
    i - off
}

fn scan_row_end(s: &[u8], off: usize) -> usize {
    let mut i = off;
    while i < s.len() && is_spacechar(s[i]) {
        i += 1;
    }
    if s.get(i) == Some(&b'\r') {
        i += 1;
    }
    if s.get(i) == Some(&b'\n') {
        i + 1 - off
    } else {
        0
    }
}

/// cmark-gfm's row_from_string: `|? cell (| cell)* |? newline`, repeated per line, where only the
/// last line is the row and the lines before it are paragraph text. the cells go to `cells` as
/// trimmed ranges of `s`; returned is where that last line starts, or None if it is no row
pub(super) fn row_from_string(s: &[u8], cells: &mut Vec<(usize, usize)>) -> Option<usize> {
    let len = s.len();
    cells.clear();
    let mut para_off = 0;
    let mut offset = scan_cell_end(s, 0);
    let mut expect_more = true;
    while offset < len && expect_more {
        let cell_matched = scan_cell(s, offset);
        let pipe_matched = scan_cell_end(s, offset + cell_matched);
        if cell_matched > 0 || pipe_matched > 0 {
            let mut a = offset;
            let mut b = offset + cell_matched;
            while a < b && matches!(s[a], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
                a += 1;
            }
            while b > a && matches!(s[b - 1], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
                b -= 1;
            }
            if cells.len() >= u16::MAX as usize {
                return None;
            }
            cells.push((a, b));
        }
        offset += cell_matched + pipe_matched;
        if pipe_matched > 0 {
            expect_more = true;
        } else {
            let row_end = scan_row_end(s, offset);
            offset += row_end;
            if row_end > 0 && offset != len {
                // not the last line: the row is the next one
                para_off = offset;
                cells.clear();
                offset += scan_cell_end(s, offset);
                expect_more = true;
            } else {
                expect_more = false;
            }
        }
    }
    if offset != len || cells.is_empty() {
        return None;
    }
    Some(para_off)
}

/// a delimiter row: markers of dashes with optional colons, between optional pipes
fn scan_table_start(s: &[u8]) -> bool {
    let pk = |i: usize| -> u8 {
        if i < s.len() {
            s[i]
        } else if i == s.len() {
            b'\n'
        } else {
            0
        }
    };
    let mut i = 0;
    if pk(i) == b'|' {
        i += 1;
    }
    loop {
        while is_spacechar(pk(i)) {
            i += 1;
        }
        if pk(i) == b':' {
            i += 1;
        }
        let d = i;
        while pk(i) == b'-' {
            i += 1;
        }
        if i == d {
            return false;
        }
        if pk(i) == b':' {
            i += 1;
        }
        while is_spacechar(pk(i)) {
            i += 1;
        }
        if pk(i) == b'|' {
            i += 1;
            let mut j = i;
            while is_spacechar(pk(j)) {
                j += 1;
            }
            if pk(j) == b'\n' {
                return true;
            }
            continue;
        }
        return pk(i) == b'\n';
    }
}

/// cmark-gfm's task list scan, which reads the whole line from its first byte: spaces, a bullet or
/// number marker, spaces, a box, spaces. a line that starts with anything else (a quote marker, a
/// second list marker) is no task
fn scan_tasklist(line: &[u8]) -> bool {
    let pk = |i: usize| -> u8 {
        if i < line.len() {
            line[i]
        } else if i == line.len() {
            b'\n'
        } else {
            0
        }
    };
    let rest_ok = |mut j: usize| -> bool {
        let sp = j;
        while is_spacechar(pk(j)) {
            j += 1;
        }
        if j == sp {
            return false;
        }
        if pk(j) != b'[' || !matches!(pk(j + 1), b' ' | b'x' | b'X') || pk(j + 2) != b']' {
            return false;
        }
        j += 3;
        is_spacechar(pk(j))
    };
    let mut i = 0;
    while is_spacechar(pk(i)) {
        i += 1;
    }
    match pk(i) {
        b'-' | b'+' | b'*' => rest_ok(i + 1),
        b'0'..=b'9' => {
            let mut d = i;
            while pk(d).is_ascii_digit() {
                d += 1;
            }
            // the digits, then any one character: the dot the scanner means to ask for
            (i + 1..=d).rev().any(|k| pk(k) != b'\n' && k <= line.len() && rest_ok(k + 1))
        }
        _ => false,
    }
}

impl<'a> Parser<'a> {
    // ------------------------------------------------------------------
    // footnote definitions
    // ------------------------------------------------------------------

    /// a footnote definition continues on lines indented four columns, and over empty lines
    pub(super) fn fn_prefix(&mut self) -> bool {
        if self.indent >= 4 {
            self.advance(4, true);
            true
        } else {
            self.line.is_empty()
        }
    }

    /// `[^label]:` opens a footnote definition at the current line
    pub(super) fn fn_def_open(&mut self, container: &mut u32, rest: &[u8]) -> bool {
        let Some((label, past)) = footnotes::fn_def_label(rest) else { return false };
        let mut m = past;
        while m < rest.len() && is_space_or_tab(rest[m]) {
            m += 1;
        }
        let label_s = (self.ls + self.fns + 2) as u32;
        self.advance(self.fns + m - self.offset, false);
        let id = self.add_child(*container, K::FnDef);
        let ln = self.d.lines.len() as u32;
        self.d.lines.push(Line { s: label_s, e: label_s + label.len() as u32, pad: 0 });
        let n = &mut self.d.nodes[id as usize];
        n.l0 = ln;
        n.l1 = ln + 1;
        self.d.has_fn = true;
        *container = id;
        true
    }

    // ------------------------------------------------------------------
    // opening hooks
    // ------------------------------------------------------------------

    /// the extensions' turn on a line no core block claimed: the container to go on with, or None
    /// when the line is done
    pub(super) fn ext_open(&mut self, container: u32, indented: bool) -> Option<u32> {
        let kind = self.kind(container);
        if self.opt.tasklists && kind == K::Item {
            self.task_open(container);
            return None;
        }
        if self.opt.tables && !indented {
            match kind {
                K::Para => return self.table_header(container),
                K::Table => return self.table_row(container),
                _ => {}
            }
        }
        None
    }

    fn task_open(&mut self, item: u32) {
        if !scan_tasklist(self.line) {
            return;
        }
        let checked = self.line.windows(3).any(|w| w == b"[x]" || w == b"[X]");
        self.d.nodes[item as usize].ext = 1 + u8::from(checked);
        self.advance(3, false);
    }

    /// the cells of the current line, from its first non-space, into `row_cells`; false if it is no row
    fn scan_row(&mut self) -> bool {
        let at = self.ls + self.fns.min(self.line.len());
        // the row pattern ends in a line break, which only the last line can lack
        let end = self.ls + self.line.len();
        let ok = if end < self.src.len() {
            row_from_string(&self.src[at..=end], &mut self.row_cells).is_some()
        } else {
            self.tmp2.clear();
            self.tmp2.extend_from_slice(&self.src[at..end]);
            self.tmp2.push(b'\n');
            row_from_string(&self.tmp2, &mut self.row_cells).is_some()
        };
        self.row_at = if ok { at } else { usize::MAX };
        ok
    }

    /// does the line continue an open table: is it a row at all
    pub(super) fn table_matches(&mut self) -> bool {
        self.scan_row()
    }

    fn table_row(&mut self, table: u32) -> Option<u32> {
        if self.blank {
            return None;
        }
        let (cols, rows, nonempty) = {
            let n = &self.d.nodes[table as usize];
            (n.n0 as usize, n.l0 as usize, n.l1 as usize)
        };
        if (cols * rows).saturating_sub(nonempty) > 0x80000 {
            return None;
        }
        // table_matches has just scanned this line, unless something moved past its first non-space
        if self.row_at != self.ls + self.fns && !self.scan_row() {
            return None;
        }
        let cells = std::mem::take(&mut self.row_cells);
        let base = self.ls + self.fns;
        let rid = self.add_child(table, K::Row);
        let mut i = 0;
        for &(a, b) in cells.iter().take(cols) {
            self.add_cell(rid, base + a, base + b);
            i += 1;
        }
        for _ in i..cols {
            self.add_cell(rid, 0, 0);
        }
        let t = &mut self.d.nodes[table as usize];
        t.l0 += 1;
        t.l1 += i as u32;
        self.row_cells = cells;
        self.skip_line();
        Some(rid)
    }

    fn add_cell(&mut self, row: u32, s: usize, e: usize) {
        let id = self.add_child(row, K::Cell);
        if e > s {
            let ln = self.d.lines.len() as u32;
            self.d.lines.push(Line { s: s as u32, e: e as u32, pad: 0 });
            let n = &mut self.d.nodes[id as usize];
            n.l0 = ln;
            n.l1 = ln + 1;
        }
        self.d.nodes[id as usize].open = false;
    }

    /// a delimiter row under a paragraph whose last line is a header row of the same width turns
    /// the paragraph into a table; the lines above the header stay a paragraph before it
    fn table_header(&mut self, para: u32) -> Option<u32> {
        if self.d.nodes[para as usize].ext & 2 != 0 {
            return Some(para);
        }
        let rest = &self.line[self.fns.min(self.line.len())..];
        if !scan_table_start(rest) {
            return Some(para);
        }
        let mut dbuf = std::mem::take(&mut self.tmp2);
        dbuf.clear();
        dbuf.extend_from_slice(rest);
        dbuf.push(b'\n');
        let mut delim = Vec::new();
        if row_from_string(&dbuf, &mut delim).is_none() {
            self.tmp2 = dbuf;
            return Some(para);
        }
        // the paragraph's text, a line break after every line
        let (l0, l1) = (self.d.nodes[para as usize].l0 as usize, self.d.nodes[para as usize].l1 as usize);
        let mut buf = std::mem::take(&mut self.tmp);
        buf.clear();
        let mut starts = Vec::with_capacity(l1 - l0);
        for k in l0..l1 {
            let l = self.d.lines[k];
            starts.push(buf.len());
            buf.extend_from_slice(&self.src[l.s as usize..l.e as usize]);
            buf.push(b'\n');
        }
        let mut header = Vec::new();
        let para_off = match row_from_string(&buf, &mut header) {
            Some(off) if header.len() == delim.len() => off,
            _ => {
                self.d.nodes[para as usize].ext |= 2;
                self.tmp = buf;
                self.tmp2 = dbuf;
                return Some(para);
            }
        };
        let k = starts.iter().position(|&s| s == para_off).unwrap_or(0);
        let line_s = self.d.lines[l0 + k].s as usize;
        let hcells: Vec<(usize, usize)> =
            header.iter().map(|&(a, b)| (line_s + a - starts[k], line_s + b - starts[k])).collect();
        let aligns_at = self.d.aligns.len();
        for &(a, b) in &delim {
            let left = dbuf[a] == b':';
            let right = dbuf[b - 1] == b':';
            self.d.aligns.push(match (left, right) {
                (true, true) => b'c',
                (true, false) => b'l',
                (false, true) => b'r',
                _ => 0,
            });
        }
        // the lines above the header, as a paragraph of their own in front
        if k > 0 {
            let id = self.d.nodes.len() as u32;
            let (parent, prev) = {
                let p = &self.d.nodes[para as usize];
                (p.parent, p.prev)
            };
            let mut before = Node::new(K::Para, parent, self.line_no);
            before.open = false;
            before.ext = 1;
            before.l0 = l0 as u32;
            before.l1 = (l0 + k) as u32;
            before.prev = prev;
            before.next = para;
            before.depth = self.d.nodes[para as usize].depth;
            self.d.nodes.push(before);
            self.d.nodes[para as usize].prev = id;
            if prev == NIL {
                self.d.nodes[parent as usize].first_child = id;
            } else {
                self.d.nodes[prev as usize].next = id;
            }
        }
        let ncols = hcells.len();
        {
            let t = &mut self.d.nodes[para as usize];
            t.kind = K::Table;
            t.n0 = ncols as u32;
            t.n1 = aligns_at as u32;
            t.l0 = 0;
            t.l1 = 0;
        }
        let rid = self.add_child(para, K::Row);
        self.d.nodes[rid as usize].ext = 1;
        for &(a, b) in &hcells {
            self.add_cell(rid, a, b);
        }
        let t = &mut self.d.nodes[para as usize];
        t.l0 = 1;
        t.l1 = ncols as u32;
        self.tmp = buf;
        self.tmp2 = dbuf;
        self.skip_line();
        Some(para)
    }
}
