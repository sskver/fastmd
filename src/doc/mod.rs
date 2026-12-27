//! block parser: cmark's line-by-line algorithm over an arena of nodes.
//!
//! every line is matched against the stack of open containers (quote prefix,
//! item indent), then may open new blocks, then its text is added to the
//! innermost leaf. no container ever copies its content: leaf blocks keep
//! ranges into the source, so nesting depth costs nothing per level.

use super::*;

mod gfm;

pub(crate) const NIL: u32 = u32::MAX;
pub(crate) const ROOT: u32 = 0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum K {
    Root,
    Quote,
    List,
    Item,
    Para,
    Heading,
    Code,
    Html,
    Thematic,
    /// gfm: a table, its rows and their cells (see `gfm.rs`)
    Table,
    Row,
    Cell,
    /// gfm: a footnote definition, a container with a four column content indent
    FnDef,
}

#[derive(Clone)]
pub(crate) struct Node {
    pub kind: K,
    pub open: bool,
    pub last_line_blank: bool,
    pub parent: u32,
    pub first_child: u32,
    pub last_child: u32,
    pub prev: u32,
    pub next: u32,
    /// leaf blocks: the range of `Doc::lines` holding their text
    pub l0: u32,
    pub l1: u32,
    /// heading level, list start number, item padding, html block type
    pub n0: u32,
    /// item marker offset, code fence indent
    pub n1: u32,
    /// code fence length
    pub n2: u32,
    /// bullet character, list delimiter, fence character
    pub ch: u8,
    pub ordered: bool,
    pub tight: bool,
    pub fenced: bool,
    pub setext: bool,
    /// extension state: an item's task box (1 open, 2 checked), a header row (1), a paragraph that
    /// was cut off a table header (1) or already tried as one (2)
    pub ext: u8,
    pub start_line: u32,
    /// quotes and items this node sits in, itself included
    pub depth: u16,
}

/// one line of a leaf block: `src[s..e]`, preceded by `pad` spaces that stand
/// for the part of a tab the container prefix did not consume
#[derive(Clone, Copy)]
pub(crate) struct Line {
    pub s: u32,
    pub e: u32,
    pub pad: u8,
}

pub(crate) struct Doc {
    pub nodes: Vec<Node>,
    pub lines: Vec<Line>,
    pub refs: refs::Map,
    /// column alignments of every table, one run per table
    pub aligns: Vec<u8>,
    /// some footnote definition was parsed
    pub has_fn: bool,
}

pub(crate) struct Parser<'a> {
    opt: Options,
    /// first bytes of a line that cannot start anything or continue a table, for the prose fast path
    plain: &'static [bool; 256],
    tmp2: Vec<u8>,
    /// the cells of the table row that starts at `src[row_at]`
    row_cells: Vec<(usize, usize)>,
    row_at: usize,
    src: &'a [u8],
    line: &'a [u8],
    ls: usize,
    d: Doc,
    cur: u32,
    line_no: u32,
    offset: usize,
    column: usize,
    fns: usize,
    fns_col: usize,
    indent: usize,
    blank: bool,
    pct: bool,
    tmp: Vec<u8>,
    tmp_type: u8,
}

fn can_contain(parent: K, child: K) -> bool {
    match parent {
        K::Root | K::Quote | K::Item | K::FnDef => child != K::Item,
        K::List => child == K::Item,
        K::Table => child == K::Row,
        K::Row => child == K::Cell,
        _ => false,
    }
}

fn accepts_lines(k: K) -> bool {
    matches!(k, K::Para | K::Heading | K::Code)
}

#[inline]
fn is_space_or_tab(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

impl<'a> Parser<'a> {
    pub(crate) fn new(src: &'a [u8], opt: Options) -> Self {
        let plain = match (opt.tables, opt.footnotes) {
            (false, false) => &PLAIN_START,
            (true, false) => &PLAIN_TABLES,
            (false, true) => &PLAIN_FOOTNOTES,
            (true, true) => &PLAIN_BOTH,
        };
        let mut root = Node::new(K::Root, NIL, 0);
        root.open = true;
        let (mut nodes, mut lines) = POOL.with(|p| p.take()).unwrap_or_default();
        nodes.clear();
        lines.clear();
        nodes.push(root);
        Parser {
            opt,
            plain,
            tmp2: Vec::new(),
            row_cells: Vec::new(),
            row_at: usize::MAX,
            src,
            line: &[],
            ls: 0,
            d: Doc { nodes, lines, refs: refs::Map::default(), aligns: Vec::new(), has_fn: false },
            cur: ROOT,
            line_no: 0,
            offset: 0,
            column: 0,
            fns: 0,
            fns_col: 0,
            indent: 0,
            blank: false,
            pct: false,
            tmp: Vec::new(),
            tmp_type: 0,
        }
    }

    pub(crate) fn parse(mut self) -> Doc {
        let n = self.src.len();
        let mut pos = 0;
        while pos < n {
            let le = line_end(self.src, pos);
            self.process_line(pos, le);
            pos = if le < n { le + 1 } else { le };
        }
        while self.cur != ROOT {
            self.cur = self.finalize(self.cur);
        }
        self.finalize(ROOT);
        self.d
    }

    // ------------------------------------------------------------------
    // line state
    // ------------------------------------------------------------------

    /// the byte at `i`, with the line's newline after its last byte
    #[inline]
    fn pk(&self, i: usize) -> u8 {
        if i < self.line.len() {
            self.line[i]
        } else if i == self.line.len() {
            b'\n'
        } else {
            0
        }
    }

    fn find_first_nonspace(&mut self) {
        if self.fns <= self.offset {
            let line = self.line;
            let mut i = self.offset;
            let mut col = self.column;
            while i < line.len() {
                match line[i] {
                    b' ' => col += 1,
                    b'\t' => col = (col / 4 + 1) * 4,
                    _ => break,
                }
                i += 1;
            }
            self.fns = i;
            self.fns_col = col;
        }
        self.indent = self.fns_col - self.column;
        self.blank = self.fns >= self.line.len();
    }

    fn advance(&mut self, mut count: usize, columns: bool) {
        while count > 0 && self.offset < self.line.len() {
            if self.line[self.offset] == b'\t' {
                let chars_to_tab = 4 - (self.column % 4);
                if columns {
                    self.pct = chars_to_tab > count;
                    let adv = chars_to_tab.min(count);
                    self.column += adv;
                    if !self.pct {
                        self.offset += 1;
                    }
                    count -= adv;
                } else {
                    self.pct = false;
                    self.column += chars_to_tab;
                    self.offset += 1;
                    count -= 1;
                }
            } else {
                self.pct = false;
                self.offset += 1;
                self.column += 1;
                count -= 1;
            }
        }
    }

    /// the rest of the line is used up. the column no longer matters, as nothing on the line is left
    fn skip_line(&mut self) {
        if self.offset < self.line.len() {
            self.offset = self.line.len();
            self.pct = false;
        }
    }

    // ------------------------------------------------------------------
    // tree
    // ------------------------------------------------------------------

    fn kind(&self, i: u32) -> K {
        self.d.nodes[i as usize].kind
    }

    fn add_child(&mut self, mut parent: u32, kind: K) -> u32 {
        while !can_contain(self.kind(parent), kind) {
            parent = self.finalize(parent);
        }
        let id = self.d.nodes.len() as u32;
        let mut node = Node::new(kind, parent, self.line_no);
        node.prev = self.d.nodes[parent as usize].last_child;
        node.depth = self.d.nodes[parent as usize].depth + u16::from(matches!(kind, K::Quote | K::Item | K::FnDef));
        self.d.nodes.push(node);
        let p = &mut self.d.nodes[parent as usize];
        let last = p.last_child;
        p.last_child = id;
        if last == NIL {
            p.first_child = id;
        } else {
            self.d.nodes[last as usize].next = id;
        }
        id
    }

    fn unlink(&mut self, id: u32) {
        let (parent, prev) = {
            let n = &self.d.nodes[id as usize];
            (n.parent, n.prev)
        };
        self.d.nodes[parent as usize].last_child = prev;
        if prev == NIL {
            self.d.nodes[parent as usize].first_child = NIL;
        } else {
            self.d.nodes[prev as usize].next = NIL;
        }
    }

    fn ends_with_blank_line(&self, mut cur: u32) -> bool {
        while cur != NIL {
            let n = &self.d.nodes[cur as usize];
            if n.last_line_blank {
                return true;
            }
            cur = if matches!(n.kind, K::List | K::Item) { n.last_child } else { NIL };
        }
        false
    }

    fn finalize(&mut self, id: u32) -> u32 {
        let parent = self.d.nodes[id as usize].parent;
        self.d.nodes[id as usize].open = false;
        match self.d.nodes[id as usize].kind {
            K::Para => {
                if !self.resolve_refs(id) {
                    self.unlink(id);
                }
            }
            K::Code => {
                if !self.d.nodes[id as usize].fenced {
                    // trailing blank lines are not content
                    let (l0, mut l1) = (self.d.nodes[id as usize].l0, self.d.nodes[id as usize].l1);
                    while l1 > l0 {
                        let l = self.d.lines[l1 as usize - 1];
                        if self.src[l.s as usize..l.e as usize].iter().all(|&b| is_space_or_tab(b)) {
                            l1 -= 1;
                        } else {
                            break;
                        }
                    }
                    self.d.nodes[id as usize].l1 = l1;
                }
            }
            K::List => {
                let mut tight = true;
                let mut item = self.d.nodes[id as usize].first_child;
                'items: while item != NIL {
                    let it = &self.d.nodes[item as usize];
                    if it.last_line_blank && it.next != NIL {
                        tight = false;
                        break;
                    }
                    let mut sub = it.first_child;
                    while sub != NIL {
                        let s = &self.d.nodes[sub as usize];
                        if (it.next != NIL || s.next != NIL) && self.ends_with_blank_line(sub) {
                            tight = false;
                            break 'items;
                        }
                        sub = s.next;
                    }
                    item = it.next;
                }
                self.d.nodes[id as usize].tight = tight;
            }
            _ => {}
        }
        parent
    }

    /// consume the link reference definitions a paragraph opens with;
    /// false if nothing is left of it
    fn resolve_refs(&mut self, p: u32) -> bool {
        let (l0, l1) = (self.d.nodes[p as usize].l0, self.d.nodes[p as usize].l1);
        if l0 == l1 {
            return false;
        }
        if self.src[self.d.lines[l0 as usize].s as usize] != b'[' {
            return true;
        }
        let mut tmp = std::mem::take(&mut self.tmp);
        tmp.clear();
        for k in l0..l1 {
            let l = self.d.lines[k as usize];
            if k > l0 {
                tmp.push(b'\n');
            }
            tmp.extend_from_slice(&self.src[l.s as usize..l.e as usize]);
        }
        let mut pos = 0;
        while pos < tmp.len() {
            match refs::parse_def_at(&tmp, pos) {
                Some((label, def, end)) => {
                    let key = refs::normalize(&label);
                    self.d.refs.entry(key).or_insert(std::rc::Rc::new(def));
                    pos = end;
                }
                None => break,
            }
        }
        let consumed = if pos >= tmp.len() {
            l1 - l0
        } else {
            tmp[..pos].iter().filter(|&&b| b == b'\n').count() as u32
        };
        self.tmp = tmp;
        self.d.nodes[p as usize].l0 += consumed;
        consumed < l1 - l0
    }

    // ------------------------------------------------------------------
    // one line
    // ------------------------------------------------------------------

    #[inline(always)]
    fn process_line(&mut self, ls: usize, le: usize) {
        // inside a fence at the top level that is not indented, a line is code unless it can close the fence
        {
            let c = &self.d.nodes[self.cur as usize];
            if c.kind == K::Code && c.fenced && c.parent == ROOT && c.n1 == 0 && (ls == le || can_not_close(&self.src[ls..le], c.ch)) {
                self.line_no += 1;
                let cur = self.cur;
                let ln = self.d.lines.len() as u32;
                let n = &mut self.d.nodes[cur as usize];
                if n.l0 == n.l1 {
                    n.l0 = ln;
                }
                n.l1 = ln + 1;
                self.d.lines.push(Line { s: ls as u32, e: le as u32, pad: 0 });
                return;
            }
        }
        // an empty line at the top level only closes the open paragraph, if there is one
        if ls == le {
            if self.cur == ROOT {
                self.line_no += 1;
                return;
            }
            let c = &self.d.nodes[self.cur as usize];
            if c.kind == K::Para && c.parent == ROOT {
                self.line_no += 1;
                let cur = self.cur;
                // a paragraph that cannot start a definition has nothing to resolve
                if self.src[self.d.lines[c.l0 as usize].s as usize] != b'[' {
                    self.d.nodes[cur as usize].open = false;
                    self.cur = ROOT;
                } else {
                    self.cur = self.finalize(cur);
                }
                return;
            }
        }
        // an unindented ATX heading at the top level is one line long: it closes the open paragraph,
        // if any, and is closed itself at once
        if ls < le && self.src[ls] == b'#' {
            let top = self.cur == ROOT || {
                let c = &self.d.nodes[self.cur as usize];
                c.kind == K::Para && c.parent == ROOT
            };
            if top {
                if let Some(h) = atx_level(&self.src[ls..le]) {
                    if self.cur != ROOT {
                        self.cur = self.finalize(self.cur);
                    }
                    self.line_no += 1;
                    let rest = &self.src[ls + h..le];
                    let lead = rest.iter().take_while(|&&b| is_space_or_tab(b)).count();
                    let (s, e) = atx_content(&rest[lead..]);
                    let id = self.d.nodes.len() as u32;
                    let ln = self.d.lines.len() as u32;
                    let mut node = Node::new(K::Heading, ROOT, self.line_no);
                    node.open = false;
                    node.n0 = h as u32;
                    node.l0 = ln;
                    node.l1 = ln + 1;
                    let root = &mut self.d.nodes[ROOT as usize];
                    node.prev = root.last_child;
                    let last = root.last_child;
                    root.last_child = id;
                    if last == NIL {
                        root.first_child = id;
                    }
                    self.d.nodes.push(node);
                    if last != NIL {
                        self.d.nodes[last as usize].next = id;
                    }
                    let base = ls + h + lead;
                    self.d.lines.push(Line { s: (base + s) as u32, e: (base + e) as u32, pad: 0 });
                    return;
                }
            }
        }
        // a line that opens no block and matches no prefix, at the top level: it is the text of the
        // open paragraph or the start of a new one
        if ls < le && self.plain[self.src[ls] as usize] {
            if self.cur == ROOT {
                self.line_no += 1;
                self.line = &self.src[ls..le];
                self.ls = ls;
                let p = self.d.nodes.len() as u32;
                let ln = self.d.lines.len() as u32;
                let mut node = Node::new(K::Para, ROOT, self.line_no);
                let root = &mut self.d.nodes[ROOT as usize];
                node.prev = root.last_child;
                let last = root.last_child;
                root.last_child = p;
                if last == NIL {
                    root.first_child = p;
                }
                node.l0 = ln;
                node.l1 = ln + 1;
                self.d.nodes.push(node);
                if last != NIL {
                    self.d.nodes[last as usize].next = p;
                }
                self.d.lines.push(Line { s: ls as u32, e: le as u32, pad: 0 });
                self.cur = p;
                return;
            }
            if self.d.nodes[self.cur as usize].parent == ROOT && self.d.nodes[self.cur as usize].kind == K::Para {
                self.line_no += 1;
                let cur = self.cur;
                let n = &mut self.d.nodes[cur as usize];
                n.l1 += 1;
                self.d.lines.push(Line { s: ls as u32, e: le as u32, pad: 0 });
                return;
            }
        }
        self.slow_line(ls, le);
    }

    #[inline(never)]
    fn slow_line(&mut self, ls: usize, le: usize) {
        self.line = &self.src[ls..le];
        self.ls = ls;
        self.line_no += 1;
        self.offset = 0;
        self.column = 0;
        self.fns = 0;
        self.fns_col = 0;
        self.indent = 0;
        self.blank = false;
        self.pct = false;

        let (matched, all_matched) = self.check_open_blocks();
        let Some(last_matched) = matched else { return };
        let mut container = last_matched;
        self.open_new_blocks(&mut container, all_matched);
        self.add_text_to_container(container, last_matched);
    }

    fn check_open_blocks(&mut self) -> (Option<u32>, bool) {
        let mut container = ROOT;
        let mut all_matched = false;
        let mut should_continue = true;
        'walk: {
            loop {
                let lc = self.d.nodes[container as usize].last_child;
                if lc == NIL || !self.d.nodes[lc as usize].open {
                    break;
                }
                container = lc;
                self.find_first_nonspace();
                let ok = match self.kind(container) {
                    K::Quote => self.quote_prefix(),
                    K::Item => self.item_prefix(container),
                    K::Code => self.code_prefix(container, &mut should_continue),
                    K::Heading => false,
                    K::Html => {
                        let t = self.d.nodes[container as usize].n0;
                        t <= 5 || !self.blank
                    }
                    K::Para => !self.blank,
                    K::Table => self.table_matches(),
                    K::Row | K::Cell => false,
                    K::FnDef => self.fn_prefix(),
                    _ => true,
                };
                if !ok {
                    break 'walk;
                }
            }
            all_matched = true;
        }
        if !all_matched {
            container = self.d.nodes[container as usize].parent;
        }
        if !should_continue {
            return (None, all_matched);
        }
        (Some(container), all_matched)
    }

    fn quote_prefix(&mut self) -> bool {
        if self.indent <= 3 && self.pk(self.fns) == b'>' {
            self.advance(self.fns + 1 - self.offset, false);
            if is_space_or_tab(self.pk(self.offset)) {
                self.advance(1, true);
            }
            true
        } else {
            false
        }
    }

    fn item_prefix(&mut self, item: u32) -> bool {
        let n = &self.d.nodes[item as usize];
        let (mo, pad, has_child) = (n.n1 as usize, n.n0 as usize, n.first_child != NIL);
        if self.indent >= mo + pad {
            self.advance(mo + pad, true);
            true
        } else if self.blank && has_child {
            self.advance(self.fns - self.offset, false);
            true
        } else {
            false
        }
    }

    fn code_prefix(&mut self, code: u32, should_continue: &mut bool) -> bool {
        let n = &self.d.nodes[code as usize];
        if !n.fenced {
            if self.indent >= 4 {
                self.advance(4, true);
                true
            } else if self.blank {
                self.advance(self.fns - self.offset, false);
                true
            } else {
                false
            }
        } else {
            let (fc, flen, foff) = (n.ch, n.n2 as usize, n.n1 as usize);
            let mut matched = 0;
            if self.indent <= 3 && self.pk(self.fns) == fc {
                let rest = &self.line[self.fns.min(self.line.len())..];
                let run = fence_run(rest, fc);
                if run >= 3 && rest[run..].iter().all(|&b| is_space_or_tab(b)) {
                    matched = run;
                }
            }
            if matched >= flen && matched > 0 {
                // closing fence: the line is done
                *should_continue = false;
                self.cur = self.finalize(code);
            } else {
                let mut i = foff;
                while i > 0 && is_space_or_tab(self.pk(self.offset)) {
                    self.advance(1, true);
                    i -= 1;
                }
            }
            true
        }
    }

    fn open_new_blocks(&mut self, container: &mut u32, _all_matched: bool) {
        let mut maybe_lazy = self.kind(self.cur) == K::Para;
        let mut cont_type = self.kind(*container);
        while cont_type != K::Code && cont_type != K::Html {
            self.find_first_nonspace();
            let indented = self.indent >= 4;
            let c = self.pk(self.fns);
            let rest: &'a [u8] = &self.line[self.fns.min(self.line.len())..];
            let lm = if !indented && self.depth_ok(*container) && (matches!(c, b'-' | b'*' | b'+') || c.is_ascii_digit()) {
                list_marker_at(rest, cont_type == K::Para)
            } else {
                None
            };

            let atx = if !indented && c == b'#' { atx_level(rest) } else { None };
            let fence = if !indented && (c == b'`' || c == b'~') { fence_open(rest) } else { None };

            if !indented && c == b'>' && self.depth_ok(*container) {
                self.advance(self.fns + 1 - self.offset, false);
                if is_space_or_tab(self.pk(self.offset)) {
                    self.advance(1, true);
                }
                *container = self.add_child(*container, K::Quote);
            } else if let Some(h) = atx {
                self.advance(self.fns + h - self.offset, false);
                *container = self.add_child(*container, K::Heading);
                self.d.nodes[*container as usize].n0 = h as u32;
            } else if let Some(run) = fence {
                let fence_off = self.fns - self.offset;
                *container = self.add_child(*container, K::Code);
                let n = &mut self.d.nodes[*container as usize];
                n.fenced = true;
                n.ch = c;
                n.n2 = run.min(255) as u32;
                n.n1 = fence_off as u32;
                self.advance(self.fns + run - self.offset, false);
            } else if !indented
                && c == b'<'
                && ({
                    let t = html::html_block_type(rest, false);
                    self.tmp_type = t;
                    t != 0 && (t != 7 || (cont_type != K::Para && !maybe_lazy && html::type7_tail_ok(rest)))
                })
            {
                *container = self.add_child(*container, K::Html);
                self.d.nodes[*container as usize].n0 = self.tmp_type as u32;
            } else if !indented
                && cont_type == K::Para
                && matches!(c, b'=' | b'-')
                && is_setext_underline(rest)
            {
                if self.resolve_refs(*container) {
                    let n = &mut self.d.nodes[*container as usize];
                    n.kind = K::Heading;
                    n.n0 = if c == b'=' { 1 } else { 2 };
                    n.setext = true;
                    self.skip_line();
                }
            } else if !indented && matches!(c, b'-' | b'*' | b'_') && is_thematic(rest) {
                *container = self.add_child(*container, K::Thematic);
                self.skip_line();
            } else if !indented && self.opt.footnotes && self.depth_ok(*container) && c == b'[' && self.fn_def_open(container, rest) {
                // opened a footnote definition
            } else if let Some((matched, ordered, ch, start)) = lm {
                let marker_indent = self.indent;
                self.advance(self.fns + matched - self.offset, false);
                let (save_pct, save_off, save_col) = (self.pct, self.offset, self.column);
                while self.column - save_col <= 5 && is_space_or_tab(self.pk(self.offset)) {
                    self.advance(1, true);
                }
                let i = self.column - save_col;
                let padding;
                if !(1..5).contains(&i) || self.pk(self.offset) == b'\n' {
                    padding = matched + 1;
                    self.offset = save_off;
                    self.column = save_col;
                    self.pct = save_pct;
                    if i > 0 {
                        self.advance(1, true);
                    }
                } else {
                    padding = matched + i;
                }
                let same = {
                    let n = &self.d.nodes[*container as usize];
                    n.kind == K::List && n.ordered == ordered && n.ch == ch
                };
                if !same {
                    *container = self.add_child(*container, K::List);
                    let n = &mut self.d.nodes[*container as usize];
                    n.ordered = ordered;
                    n.ch = ch;
                    n.n0 = start;
                }
                *container = self.add_child(*container, K::Item);
                let n = &mut self.d.nodes[*container as usize];
                n.n0 = padding as u32;
                n.n1 = marker_indent as u32;
            } else if indented && !maybe_lazy && !self.blank {
                self.advance(4, true);
                *container = self.add_child(*container, K::Code);
            } else if let Some(c) = self.ext_open(*container, indented) {
                *container = c;
            } else {
                break;
            }
            if accepts_lines(self.kind(*container)) {
                break;
            }
            cont_type = self.kind(*container);
            maybe_lazy = false;
        }
    }

    /// may a quote or item still open inside `c`? past the cap the marker is plain text
    fn depth_ok(&self, c: u32) -> bool {
        (self.d.nodes[c as usize].depth as u32) < MAX_DEPTH
    }

    fn add_line(&mut self, node: u32, from: usize) {
        let mut off = from;
        let mut pad = 0;
        if self.pct {
            off += 1;
            pad = 4 - (self.column % 4);
        }
        let off = off.min(self.line.len());
        let ln = self.d.lines.len() as u32;
        let n = &mut self.d.nodes[node as usize];
        if n.l0 == n.l1 {
            n.l0 = ln;
        }
        n.l1 = ln + 1;
        self.d.lines.push(Line { s: (self.ls + off) as u32, e: (self.ls + self.line.len()) as u32, pad: pad as u8 });
    }

    fn add_text_to_container(&mut self, mut container: u32, last_matched: u32) {
        self.find_first_nonspace();
        let ctype = self.kind(container);
        let lc = self.d.nodes[container as usize].last_child;
        if self.blank && lc != NIL {
            self.d.nodes[lc as usize].last_line_blank = true;
        }
        let llb = {
            let n = &self.d.nodes[container as usize];
            self.blank
                && ctype != K::Quote
                && ctype != K::Heading
                && ctype != K::Thematic
                && !(ctype == K::Code && n.fenced)
                && !(ctype == K::Item && n.first_child == NIL && n.start_line == self.line_no)
        };
        self.d.nodes[container as usize].last_line_blank = llb;
        let mut t = self.d.nodes[container as usize].parent;
        while t != NIL {
            self.d.nodes[t as usize].last_line_blank = false;
            t = self.d.nodes[t as usize].parent;
        }

        if self.cur != last_matched
            && container == last_matched
            && !self.blank
            && self.kind(self.cur) == K::Para
        {
            // lazy continuation
            let cur = self.cur;
            // the first non-space is past any tab the prefix walk left half consumed
            self.pct = false;
            self.add_line(cur, self.fns);
        } else {
            while self.cur != last_matched {
                self.cur = self.finalize(self.cur);
            }
            match ctype {
                K::Code => self.add_line(container, self.offset),
                K::Html => {
                    self.add_line(container, self.offset);
                    let t = self.d.nodes[container as usize].n0;
                    let rest = &self.line[self.fns.min(self.line.len())..];
                    let hit = match t {
                        1 => html::type1_end_hit(rest),
                        2 => ends_block(rest, b"--"),
                        3 => ends_block(rest, b"?"),
                        4 => ends_block(rest, b""),
                        5 => ends_block(rest, b"]]"),
                        _ => false,
                    };
                    if hit {
                        container = self.finalize(container);
                    }
                }
                _ if self.blank => {}
                k if accepts_lines(k) => {
                    self.advance(self.fns - self.offset, false);
                    if k == K::Heading && !self.d.nodes[container as usize].setext {
                        self.atx_line(container);
                    } else {
                        self.add_line(container, self.offset);
                    }
                }
                _ => {
                    container = self.add_child(container, K::Para);
                    self.advance(self.fns - self.offset, false);
                    self.add_line(container, self.offset);
                }
            }
            self.cur = container;
        }
    }

    /// the text of an ATX heading line, without its closing sequence
    fn atx_line(&mut self, h: u32) {
        let rest = &self.line[self.offset.min(self.line.len())..];
        let mut content = rest.trim_ascii_end();
        if content.last() == Some(&b'#') {
            let r = byte_run_rev(content, b'#');
            let before = &content[..content.len() - r];
            if before.is_empty() || is_space_or_tab(before[before.len() - 1]) {
                content = before.trim_ascii_end();
            }
        }
        let ln = self.d.lines.len() as u32;
        let n = &mut self.d.nodes[h as usize];
        n.l0 = ln;
        n.l1 = ln + 1;
        let s = self.ls + self.offset.min(self.line.len());
        self.d.lines.push(Line { s: s as u32, e: (s + content.len()) as u32, pad: 0 });
    }
}

/// does the line hold a `>` right after `before`: the end of a comment (`--`), a processing
/// instruction (`?`), a declaration (nothing) or CDATA (`]]`)
fn ends_block(line: &[u8], before: &[u8]) -> bool {
    let mut i = inline::simd_find(line, 0, *b">");
    while i < line.len() {
        if line[..i].ends_with(before) {
            return true;
        }
        i = inline::simd_find(line, i + 1, *b">");
    }
    false
}

/// `#` run of 1..=6 followed by a space, tab or the end of the line
fn atx_level(rest: &[u8]) -> Option<usize> {
    let h = byte_run(rest, b'#');
    ((1..=6).contains(&h) && (rest.len() == h || is_space_or_tab(rest[h]))).then_some(h)
}

/// length of the fence run if `rest` opens a code fence
fn fence_open(rest: &[u8]) -> Option<usize> {
    let c = rest[0];
    let run = fence_run(rest, c);
    if run < 3 {
        return None;
    }
    if c == b'`' && rest[run..].contains(&b'`') {
        return None;
    }
    Some(run)
}

/// cmark's parse_list_marker on `rest` (the line from its first non-space)
fn list_marker_at(rest: &[u8], interrupts: bool) -> Option<(usize, bool, u8, u32)> {
    let pk = |i: usize| -> u8 {
        if i < rest.len() {
            rest[i]
        } else if i == rest.len() {
            b'\n'
        } else {
            0
        }
    };
    let isspace = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
    let blank_after = |mut i: usize| {
        while matches!(pk(i), b' ' | b'\t') {
            i += 1;
        }
        pk(i) == b'\n'
    };
    let c = pk(0);
    if matches!(c, b'*' | b'-' | b'+') {
        if !isspace(pk(1)) || (interrupts && blank_after(1)) {
            return None;
        }
        Some((1, false, c, 0))
    } else if c.is_ascii_digit() {
        let (mut start, mut digits, mut pos) = (0u32, 0, 0);
        loop {
            start = start * 10 + (pk(pos) - b'0') as u32;
            pos += 1;
            digits += 1;
            if !(digits < 9 && pk(pos).is_ascii_digit()) {
                break;
            }
        }
        let d = pk(pos);
        if d != b'.' && d != b')' {
            return None;
        }
        pos += 1;
        if !isspace(pk(pos)) || (interrupts && (start != 1 || blank_after(pos))) {
            return None;
        }
        Some((pos, true, d, start))
    } else {
        None
    }
}

impl Node {
    fn new(kind: K, parent: u32, line: u32) -> Node {
        Node {
            kind,
            open: true,
            last_line_blank: false,
            parent,
            first_child: NIL,
            last_child: NIL,
            prev: NIL,
            next: NIL,
            l0: 0,
            l1: 0,
            n0: 0,
            n1: 0,
            n2: 0,
            ch: 0,
            ordered: false,
            tight: false,
            fenced: false,
            setext: false,
            ext: 0,
            start_line: line,
            depth: 0,
        }
    }
}

/// first bytes that can neither start a block nor be whitespace
const fn plain_table(extra: &[u8]) -> [bool; 256] {
    let mut t = [true; 256];
    let special = b" \t\n>#`~<-*+_=0123456789";
    let mut i = 0;
    while i < special.len() {
        t[special[i] as usize] = false;
        i += 1;
    }
    let mut j = 0;
    while j < extra.len() {
        t[extra[j] as usize] = false;
        j += 1;
    }
    t
}

static PLAIN_START: [bool; 256] = plain_table(b"");
/// a table row or delimiter row can start with a pipe or a colon
static PLAIN_TABLES: [bool; 256] = plain_table(b"|:");
/// a footnote definition starts with a bracket
static PLAIN_FOOTNOTES: [bool; 256] = plain_table(b"[");
static PLAIN_BOTH: [bool; 256] = plain_table(b"|:[");

thread_local! {
    /// the node and line arrays of the last document, kept for the next one
    static POOL: std::cell::Cell<Option<(Vec<Node>, Vec<Line>)>> = const { std::cell::Cell::new(None) };
}

impl Doc {
    /// the same as `recycle`, for a document that is only borrowed (an event parser being dropped)
    #[cfg(feature = "events")]
    pub(crate) fn recycle_in_place(&mut self) {
        let nodes = std::mem::take(&mut self.nodes);
        let lines = std::mem::take(&mut self.lines);
        if nodes.capacity() <= 1 << 16 && lines.capacity() <= 1 << 16 {
            POOL.with(|p| p.set(Some((nodes, lines))));
        }
    }

    /// hand the arrays back for the next document; a very large one is not worth keeping
    pub(crate) fn recycle(self) {
        if self.nodes.capacity() <= 1 << 16 && self.lines.capacity() <= 1 << 16 {
            POOL.with(|p| p.set(Some((self.nodes, self.lines))));
        }
    }
}

/// a line that cannot close a fence of `fc`: its first non-space is not the fence character, or it
/// is indented four columns or more
#[inline]
fn can_not_close(line: &[u8], fc: u8) -> bool {
    match line[0] {
        b'\t' => true,
        b' ' => {
            let mut k = 1;
            while k < 4 && k < line.len() && line[k] == b' ' {
                k += 1;
            }
            k >= 4 || k >= line.len() || line[k] != fc
        }
        b => b != fc,
    }
}

/// the part of an ATX heading line past its opening hashes and spaces that is the heading's text:
/// trailing spaces and a closing run of hashes are not
fn atx_content(rest: &[u8]) -> (usize, usize) {
    let mut e = rest.trim_ascii_end().len();
    if e > 0 && rest[e - 1] == b'#' {
        let r = byte_run_rev(&rest[..e], b'#');
        let before = &rest[..e - r];
        if before.is_empty() || is_space_or_tab(before[before.len() - 1]) {
            e = before.trim_ascii_end().len();
        }
    }
    (0, e)
}
