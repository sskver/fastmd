//! an event stream over the block tree and the inline nodes, in the shape of pulldown-cmark's.
//!
//! the stream is a second consumer of the same parser the html path uses: blocks come from walking
//! the arena tree, inline events from walking the resolved node list of each leaf. nothing here
//! touches the html writer, so `to_html` is as fast as it was.
//!
//! text events carry decoded text (character references resolved, backslash escapes dropped) and
//! borrow from the source where they can. `push_html` turns a stream back into html, and the tests
//! hold it to the same bytes `to_html_opt` writes.
//!
//! `Options::safe` applies here as in the html path: raw html arrives as the omitted-comment and a
//! dangerous destination as an empty one.
//!
//! not covered yet: the footnote section (definitions arrive in place, as events, and the numbering
//! is left to the consumer) and extended autolinks.


use crate::doc::{self, Doc, K, NIL, ROOT};
use crate::{Converter, Options};

/// text that is borrowed from the source, owned on the heap, or short enough to live inside the
/// event itself, like pulldown-cmark's `CowStr`
#[derive(Clone)]
pub enum CowStr<'a> {
    Borrowed(&'a str),
    Boxed(Box<str>),
    Inlined(InlineStr),
}

/// up to 22 bytes of UTF-8, stored in place
#[derive(Clone, Copy)]
pub struct InlineStr {
    bytes: [u8; INLINE_MAX],
    len: u8,
}

const INLINE_MAX: usize = 22;

impl CowStr<'_> {
    /// an owned copy of `b`, inline when it fits, with invalid UTF-8 replaced
    pub(crate) fn owned(b: &[u8]) -> CowStr<'static> {
        match std::str::from_utf8(b) {
            Ok(s) => CowStr::from_str_owned(s),
            Err(_) => CowStr::from(String::from_utf8_lossy(b).into_owned()),
        }
    }

    fn from_str_owned(s: &str) -> CowStr<'static> {
        if s.len() <= INLINE_MAX {
            let mut bytes = [0u8; INLINE_MAX];
            bytes[..s.len()].copy_from_slice(s.as_bytes());
            CowStr::Inlined(InlineStr { bytes, len: s.len() as u8 })
        } else {
            CowStr::Boxed(s.into())
        }
    }

    pub fn into_string(self) -> String {
        match self {
            CowStr::Borrowed(s) => s.to_owned(),
            CowStr::Boxed(s) => s.into_string(),
            CowStr::Inlined(_) => (*self).to_owned(),
        }
    }
}

impl std::ops::Deref for CowStr<'_> {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            CowStr::Borrowed(s) => s,
            CowStr::Boxed(s) => s,
            // SAFETY: the bytes were copied from a `&str`
            CowStr::Inlined(i) => unsafe { std::str::from_utf8_unchecked(&i.bytes[..i.len as usize]) },
        }
    }
}

impl<'a> From<&'a str> for CowStr<'a> {
    fn from(s: &'a str) -> Self {
        CowStr::Borrowed(s)
    }
}

impl From<String> for CowStr<'_> {
    fn from(s: String) -> Self {
        if s.len() <= INLINE_MAX {
            CowStr::from_str_owned(&s)
        } else {
            CowStr::Boxed(s.into_boxed_str())
        }
    }
}

impl PartialEq for CowStr<'_> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for CowStr<'_> {}

impl PartialEq<str> for CowStr<'_> {
    fn eq(&self, other: &str) -> bool {
        **self == *other
    }
}

impl std::fmt::Debug for CowStr<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&**self, f)
    }
}

impl std::fmt::Display for CowStr<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&**self, f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeBlockKind<'a> {
    Indented,
    /// the info string, decoded and trimmed
    Fenced(CowStr<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Inline,
    Autolink,
    Email,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tag<'a> {
    Paragraph,
    Heading(u8),
    BlockQuote,
    CodeBlock(CodeBlockKind<'a>),
    HtmlBlock,
    /// `Some(start)` for an ordered list
    List(Option<u64>),
    Item,
    FootnoteDefinition(CowStr<'a>),
    Table(Vec<Alignment>),
    TableHead,
    TableRow,
    TableCell,
    Emphasis,
    Strong,
    Strikethrough,
    Link { kind: LinkKind, dest: CowStr<'a>, title: CowStr<'a> },
    Image { dest: CowStr<'a>, title: CowStr<'a> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagEnd {
    Paragraph,
    Heading(u8),
    BlockQuote,
    CodeBlock,
    HtmlBlock,
    /// true for an ordered list
    List(bool),
    Item,
    FootnoteDefinition,
    Table,
    TableHead,
    TableRow,
    TableCell,
    Emphasis,
    Strong,
    Strikethrough,
    Link,
    Image,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event<'a> {
    Start(Tag<'a>),
    End(TagEnd),
    Text(CowStr<'a>),
    /// a code span's content
    Code(CowStr<'a>),
    /// one line of an html block, with its newline
    Html(CowStr<'a>),
    InlineHtml(CowStr<'a>),
    SoftBreak,
    HardBreak,
    Rule,
    TaskListMarker(bool),
    /// `[^label]` with a definition somewhere in the document. the label is as written here, and
    /// matches the one in `Tag::FootnoteDefinition` without regard to case
    FootnoteReference(CowStr<'a>),
}

enum Body<'a> {
    Borrowed(&'a [u8]),
    Owned(Vec<u8>),
}

pub struct Parser<'a> {
    body: Body<'a>,
    doc: Doc,
    conv: Converter<'static>,
    node: u32,
    exiting: bool,
    done: bool,
    queue: Vec<Event<'a>>,
    scratch: Vec<u8>,
}

/// the same line ending and NUL rules `to_html_opt` applies
fn normalize(src: &str) -> Option<Vec<u8>> {
    let b = src.as_bytes();
    if crate::inline::find_long(b, 0, [b'\r', 0]) >= b.len() {
        return None;
    }
    Some(crate::normalize(b))
}

impl<'a> Parser<'a> {
    pub fn new(src: &'a str) -> Self {
        Self::new_ext(src, Options::default())
    }

    pub fn new_ext(src: &'a str, opt: Options) -> Self {
        let input_len = src.len();
        let src = crate::skip_bom(src);
        let body = match normalize(src) {
            None => {
                let b = src.as_bytes();
                let b = if opt.front_matter { crate::skip_front_matter(b).unwrap_or(b) } else { b };
                Body::Borrowed(b)
            }
            Some(v) => {
                let off = if opt.front_matter { v.len() - crate::skip_front_matter(&v).unwrap_or(&v).len() } else { 0 };
                Body::Owned(v[off..].to_vec())
            }
        };
        let bytes: &[u8] = match &body {
            Body::Borrowed(b) => b,
            Body::Owned(v) => v,
        };
        // checked after the CRLF and NUL rules, which can make the input larger: the offsets are u32
        assert!(bytes.len() < u32::MAX as usize, "fastmd: input of 4 GiB or more is not supported");
        let mut doc = doc::Parser::new(bytes, opt).parse();
        let mut conv = Converter::new(0, input_len, std::mem::take(&mut doc.refs), opt);
        if doc.has_fn {
            // so that a reference to one is told from text
            conv.register_footnotes(bytes, &doc);
        }
        let first = doc.nodes[ROOT as usize].first_child;
        Parser { body, doc, conv, node: first, exiting: false, done: first == NIL, queue: Vec::new(), scratch: Vec::new() }
    }

    fn bytes(&self) -> &[u8] {
        match &self.body {
            Body::Borrowed(b) => b,
            Body::Owned(v) => v,
        }
    }

    fn borrowed(&self) -> Option<&'a [u8]> {
        match &self.body {
            Body::Borrowed(b) => Some(b),
            Body::Owned(_) => None,
        }
    }

    /// the text of a leaf block: a slice of the source when its lines are one run of it, else a
    /// joined copy
    /// the text of a leaf block: a slice of the source when its lines are one run of it, else a
    /// joined copy built in `buf`
    fn leaf_text(&self, l0: u32, l1: u32, unescape_pipes: bool, buf: &mut Vec<u8>) -> Option<&'a [u8]> {
        let lines = &self.doc.lines[l0 as usize..l1 as usize];
        if lines.is_empty() {
            return None;
        }
        if !unescape_pipes {
            if let Some(src) = self.borrowed() {
                if lines.windows(2).all(|w| w[0].e + 1 == w[1].s) {
                    let s = &src[lines[0].s as usize..lines[lines.len() - 1].e as usize];
                    return Some(s.trim_ascii_end());
                }
            }
        }
        let bytes = self.bytes();
        for (k, l) in lines.iter().enumerate() {
            if k > 0 {
                buf.push(b'\n');
            }
            buf.extend_from_slice(&bytes[l.s as usize..l.e as usize]);
        }
        while buf.last().is_some_and(|b| b.is_ascii_whitespace()) {
            buf.pop();
        }
        if unescape_pipes {
            let (mut r, mut w) = (0, 0);
            while r < buf.len() {
                if buf[r] == b'\\' && buf.get(r + 1) == Some(&b'|') {
                    r += 1;
                }
                buf[w] = buf[r];
                w += 1;
                r += 1;
            }
            buf.truncate(w);
        }
        None
    }

    fn leaf_inline(&mut self, l0: u32, l1: u32, unescape_pipes: bool) {
        let mut buf = std::mem::take(&mut self.scratch);
        buf.clear();
        let own = self.leaf_text(l0, l1, unescape_pipes, &mut buf);
        self.conv.inline_events(own, &buf, &mut self.queue);
        self.scratch = buf;
    }

    fn step(&mut self) {
        let i = self.node;
        if !self.exiting {
            self.enter(i);
            let n = &self.doc.nodes[i as usize];
            if matches!(n.kind, K::Quote | K::List | K::Item | K::Table | K::Row | K::FnDef) && n.first_child != NIL {
                self.node = n.first_child;
                return;
            }
            self.exiting = true;
        }
        self.exit(i);
        let n = &self.doc.nodes[i as usize];
        if n.next != NIL {
            self.node = n.next;
            self.exiting = false;
        } else if n.parent == ROOT {
            self.done = true;
        } else {
            self.node = n.parent;
        }
    }

    fn enter(&mut self, i: u32) {
        let n = self.doc.nodes[i as usize].clone();
        match n.kind {
            K::Quote => self.queue.push(Event::Start(Tag::BlockQuote)),
            K::List => self.queue.push(Event::Start(Tag::List(n.ordered.then_some(n.n0 as u64)))),
            K::Item => {
                self.queue.push(Event::Start(Tag::Item));
                if n.ext > 0 {
                    self.queue.push(Event::TaskListMarker(n.ext == 2));
                }
            }
            K::Table => {
                let cols = n.n0 as usize;
                let aligns = self.doc.aligns[n.n1 as usize..n.n1 as usize + cols]
                    .iter()
                    .map(|a| match a {
                        b'l' => Alignment::Left,
                        b'c' => Alignment::Center,
                        b'r' => Alignment::Right,
                        _ => Alignment::None,
                    })
                    .collect();
                self.queue.push(Event::Start(Tag::Table(aligns)));
            }
            K::Row => self.queue.push(Event::Start(if n.ext == 1 { Tag::TableHead } else { Tag::TableRow })),
            K::Cell => {
                self.queue.push(Event::Start(Tag::TableCell));
                if n.l0 < n.l1 {
                    let l = self.doc.lines[n.l0 as usize];
                    let mut text = std::mem::take(&mut self.scratch);
                    text.clear();
                    let cell = &self.bytes()[l.s as usize..l.e as usize];
                    let mut k = 0;
                    while k < cell.len() {
                        if cell[k] == b'\\' && cell.get(k + 1) == Some(&b'|') {
                            k += 1;
                        }
                        text.push(cell[k]);
                        k += 1;
                    }
                    self.conv.inline_events(None, &text, &mut self.queue);
                    self.scratch = text;
                }
                self.queue.push(Event::End(TagEnd::TableCell));
            }
            K::FnDef => {
                let l = self.doc.lines[n.l0 as usize];
                let label = CowStr::owned(&self.bytes()[l.s as usize..l.e as usize]);
                self.queue.push(Event::Start(Tag::FootnoteDefinition(label)));
            }
            K::Para => {
                let tight = {
                    let p = &self.doc.nodes[n.parent as usize];
                    p.parent != NIL && {
                        let g = &self.doc.nodes[p.parent as usize];
                        g.kind == K::List && g.tight
                    }
                };
                if !tight {
                    self.queue.push(Event::Start(Tag::Paragraph));
                }
                self.leaf_inline(n.l0, n.l1, n.ext == 1);
                if !tight {
                    self.queue.push(Event::End(TagEnd::Paragraph));
                }
            }
            K::Heading => {
                self.queue.push(Event::Start(Tag::Heading(n.n0 as u8)));
                self.leaf_inline(n.l0, n.l1, false);
                self.queue.push(Event::End(TagEnd::Heading(n.n0 as u8)));
            }
            K::Thematic => self.queue.push(Event::Rule),
            K::Code => self.code_block(&n),
            K::Html => {
                self.queue.push(Event::Start(Tag::HtmlBlock));
                // safe mode, as the html path has it: the whole block is one omitted-comment
                let range = if self.conv.opt.safe {
                    self.queue.push(Event::Html(CowStr::Borrowed("<!-- raw HTML omitted -->\n")));
                    n.l0..n.l0
                } else {
                    n.l0..n.l1
                };
                for k in range {
                    let l = self.doc.lines[k as usize];
                    if l.pad == 0 {
                        if let Some(src) = self.borrowed() {
                            let end = l.e as usize;
                            if src.get(end) == Some(&b'\n') {
                                if let Ok(s) = std::str::from_utf8(&src[l.s as usize..end + 1]) {
                                    self.queue.push(Event::Html(CowStr::Borrowed(s)));
                                    continue;
                                }
                            }
                        }
                    }
                    let mut s = " ".repeat(l.pad as usize);
                    s.push_str(&String::from_utf8_lossy(&self.bytes()[l.s as usize..l.e as usize]));
                    s.push('\n');
                    self.queue.push(Event::Html(CowStr::from(s)));
                }
                self.queue.push(Event::End(TagEnd::HtmlBlock));
            }
            K::Root => {}
        }
    }

    fn exit(&mut self, i: u32) {
        let n = &self.doc.nodes[i as usize];
        let e = match n.kind {
            K::Quote => TagEnd::BlockQuote,
            K::List => TagEnd::List(n.ordered),
            K::Item => TagEnd::Item,
            K::Row => {
                if n.ext == 1 {
                    TagEnd::TableHead
                } else {
                    TagEnd::TableRow
                }
            }
            K::Table => TagEnd::Table,
            K::FnDef => TagEnd::FootnoteDefinition,
            _ => return,
        };
        self.queue.push(Event::End(e));
    }

    fn code_block(&mut self, n: &doc::Node) {
        let mut first = n.l0 as usize;
        let kind = if n.fenced {
            let mut info = CowStr::Borrowed("");
            if n.l0 < n.l1 {
                let l = self.doc.lines[first];
                let raw = &self.bytes()[l.s as usize..l.e as usize];
                info = if raw.contains(&b'&') || raw.contains(&b'\\') {
                    CowStr::from(info_string(raw))
                } else {
                    // nothing to decode or unescape: the info is the trimmed line itself
                    let is_ws = |c: &u8| c.is_ascii_whitespace() || *c == 0x0b;
                    let a = raw.iter().position(|c| !is_ws(c)).unwrap_or(raw.len());
                    let z = raw.iter().rposition(|c| !is_ws(c)).map_or(a, |p| p + 1);
                    match self.borrowed() {
                        Some(src) => match std::str::from_utf8(&src[l.s as usize + a..l.s as usize + z]) {
                            Ok(s) => CowStr::Borrowed(s),
                            Err(_) => CowStr::owned(&raw[a..z]),
                        },
                        None => CowStr::owned(&raw[a..z]),
                    }
                };
            }
            first += 1;
            CodeBlockKind::Fenced(info)
        } else {
            CodeBlockKind::Indented
        };
        self.queue.push(Event::Start(Tag::CodeBlock(kind)));
        for k in first.min(n.l1 as usize)..n.l1 as usize {
            let l = self.doc.lines[k];
            let line = &self.bytes()[l.s as usize..l.e as usize];
            if l.pad == 0 {
                if let Some(src) = self.borrowed() {
                    // a line that is followed by its newline in the source can go out as it is
                    let end = l.e as usize;
                    if src.get(end) == Some(&b'\n') {
                        if let Ok(s) = std::str::from_utf8(&src[l.s as usize..end + 1]) {
                            self.queue.push(Event::Text(CowStr::Borrowed(s)));
                            continue;
                        }
                    }
                }
            }
            let mut s = " ".repeat(l.pad as usize);
            s.push_str(&String::from_utf8_lossy(line));
            s.push('\n');
            self.queue.push(Event::Text(CowStr::from(s)));
        }
        self.queue.push(Event::End(TagEnd::CodeBlock));
    }
}

impl Drop for Parser<'_> {
    fn drop(&mut self) {
        self.doc.recycle_in_place();
    }
}

impl<'a> Iterator for Parser<'a> {
    type Item = Event<'a>;

    fn next(&mut self) -> Option<Event<'a>> {
        loop {
            if let Some(e) = self.queue.pop() {
                return Some(e);
            }
            if self.done {
                return None;
            }
            self.step();
            // the batch was pushed in order and is popped from the back
            self.queue.reverse();
        }
    }
}

/// character references decoded into `out`; false, with `out` untouched, if the text has none
pub(crate) fn decode_entities_into(b: &[u8], out: &mut Vec<u8>) -> bool {
    let mut k = 0;
    let mut from = 0;
    let mut any = false;
    while k < b.len() {
        if b[k] == b'&' {
            if let Some((used, d)) = crate::entities::try_entity(&b[k..]) {
                if !any {
                    out.clear();
                    any = true;
                }
                out.extend_from_slice(&b[from..k]);
                out.extend_from_slice(d.bytes());
                k += used;
                from = k;
                continue;
            }
        }
        k += 1;
    }
    if any {
        out.extend_from_slice(&b[from..]);
    }
    any
}

/// character references decoded, or None if the text has none
pub(crate) fn decode_entities(b: &[u8]) -> Option<Vec<u8>> {
    let mut out: Option<Vec<u8>> = None;
    let mut k = 0;
    let mut from = 0;
    while k < b.len() {
        if b[k] == b'&' {
            if let Some((used, d)) = crate::entities::try_entity(&b[k..]) {
                let o = out.get_or_insert_with(|| Vec::with_capacity(b.len()));
                o.extend_from_slice(&b[from..k]);
                o.extend_from_slice(d.bytes());
                k += used;
                from = k;
                continue;
            }
        }
        k += 1;
    }
    if let Some(o) = out.as_mut() {
        o.extend_from_slice(&b[from..]);
    }
    out
}

/// a fence's info string the way cmark reads it: references decoded, trimmed, backslash escapes
/// dropped
fn info_string(raw: &[u8]) -> String {
    let dec = decode_entities(raw);
    let b = dec.as_deref().unwrap_or(raw);
    let is_ws = |c: &u8| c.is_ascii_whitespace() || *c == 0x0b;
    let a = b.iter().position(|c| !is_ws(c)).unwrap_or(b.len());
    let z = b.iter().rposition(|c| !is_ws(c)).map_or(a, |p| p + 1);
    let mut out = Vec::new();
    crate::refs::unescape_into(&b[a..z], &mut out);
    String::from_utf8_lossy(&out).into_owned()
}

// ----------------------------------------------------------------------
// html
// ----------------------------------------------------------------------

/// write the events as html, the way `to_html_opt` does
pub fn push_html<'a, I: IntoIterator<Item = Event<'a>>>(out: &mut String, events: I) {
    let mut w = HtmlWriter {
        out,
        aligns: Vec::new(),
        col: 0,
        in_head: false,
        body_rows: false,
        image: 0,
        image_titles: Vec::new(),
    };
    for ev in events {
        w.event(ev);
    }
}

struct HtmlWriter<'o> {
    out: &'o mut String,
    aligns: Vec<Alignment>,
    col: usize,
    in_head: bool,
    body_rows: bool,
    /// images open around the current event: inside one, only the text counts, as the alt
    image: u32,
    image_titles: Vec<String>,
}

impl HtmlWriter<'_> {
    fn cr(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn esc(&mut self, s: &str) {
        crate::escape_html_to(s.as_bytes(), self.out, crate::Esc::Raw);
    }

    fn url(&mut self, s: &str) {
        crate::inline::encode_dest_raw(self.out, s.as_bytes());
    }

    fn event(&mut self, ev: Event<'_>) {
        if self.image > 0 {
            return self.in_image(ev);
        }
        match ev {
            Event::Start(t) => self.start(t),
            Event::End(t) => self.end(t),
            Event::Text(s) => self.esc(&s),
            Event::Code(s) => {
                self.out.push_str("<code>");
                self.esc(&s);
                self.out.push_str("</code>");
            }
            Event::Html(s) | Event::InlineHtml(s) => self.out.push_str(&s),
            Event::SoftBreak => self.out.push('\n'),
            Event::HardBreak => self.out.push_str("<br />\n"),
            Event::Rule => {
                self.cr();
                self.out.push_str("<hr />\n");
            }
            Event::TaskListMarker(done) => self.out.push_str(if done {
                "<input type=\"checkbox\" checked=\"\" disabled=\"\" /> "
            } else {
                "<input type=\"checkbox\" disabled=\"\" /> "
            }),
            // the footnote section is up to the consumer, so without one the source stays visible
            Event::FootnoteReference(l) => {
                self.out.push_str("[^");
                crate::escape_html_to(l.as_bytes(), self.out, crate::Esc::Entities);
                self.out.push(']');
            }
        }
    }

    fn in_image(&mut self, ev: Event<'_>) {
        match ev {
            Event::Start(Tag::Image { title, .. }) => {
                self.image += 1;
                self.image_titles.push(title.into_string());
            }
            Event::End(TagEnd::Image) => {
                self.image -= 1;
                let title = self.image_titles.pop().unwrap_or_default();
                if self.image == 0 {
                    self.out.push('"');
                    if !title.is_empty() {
                        self.out.push_str(" title=\"");
                        self.esc(&title);
                        self.out.push('"');
                    }
                    self.out.push_str(" />");
                }
            }
            Event::Text(s) | Event::Code(s) => self.esc(&s),
            // raw html in an alt goes through the entity decoder, as cmark has it
            Event::InlineHtml(s) => crate::escape_html_to(s.as_bytes(), self.out, crate::Esc::Entities),
            Event::SoftBreak | Event::HardBreak => self.out.push(' '),
            _ => {}
        }
    }

    fn start(&mut self, t: Tag<'_>) {
        match t {
            Tag::Paragraph => {
                self.cr();
                self.out.push_str("<p>");
            }
            Tag::Heading(l) => {
                self.cr();
                self.out.push_str(&format!("<h{l}>"));
            }
            Tag::BlockQuote => {
                self.cr();
                self.out.push_str("<blockquote>\n");
            }
            Tag::CodeBlock(kind) => {
                self.cr();
                self.out.push_str("<pre><code");
                if let CodeBlockKind::Fenced(info) = kind {
                    let first = info.split(|c: char| c.is_ascii_whitespace() || c == '\u{b}').next().unwrap_or("");
                    if !first.is_empty() {
                        self.out.push_str(" class=\"language-");
                        self.esc(first);
                        self.out.push('"');
                    }
                }
                self.out.push('>');
            }
            Tag::HtmlBlock => self.cr(),
            Tag::List(start) => {
                self.cr();
                match start {
                    Some(1) => self.out.push_str("<ol>\n"),
                    Some(n) => self.out.push_str(&format!("<ol start=\"{n}\">\n")),
                    None => self.out.push_str("<ul>\n"),
                }
            }
            Tag::Item => {
                self.cr();
                self.out.push_str("<li>");
            }
            Tag::FootnoteDefinition(_) => {}
            Tag::Table(aligns) => {
                self.aligns = aligns;
                self.body_rows = false;
                self.cr();
                self.out.push_str("<table>");
            }
            Tag::TableHead => {
                self.in_head = true;
                self.col = 0;
                self.cr();
                self.out.push_str("<thead>");
                self.cr();
                self.out.push_str("<tr>");
            }
            Tag::TableRow => {
                self.col = 0;
                self.cr();
                if !self.body_rows {
                    self.out.push_str("<tbody>");
                    self.cr();
                    self.body_rows = true;
                }
                self.out.push_str("<tr>");
            }
            Tag::TableCell => {
                self.cr();
                self.out.push_str(if self.in_head { "<th" } else { "<td" });
                match self.aligns.get(self.col) {
                    Some(Alignment::Left) => self.out.push_str(" align=\"left\""),
                    Some(Alignment::Center) => self.out.push_str(" align=\"center\""),
                    Some(Alignment::Right) => self.out.push_str(" align=\"right\""),
                    _ => {}
                }
                self.out.push('>');
                self.col += 1;
            }
            Tag::Emphasis => self.out.push_str("<em>"),
            Tag::Strong => self.out.push_str("<strong>"),
            Tag::Strikethrough => self.out.push_str("<del>"),
            Tag::Link { kind, dest, title } => {
                self.out.push_str("<a href=\"");
                if kind == LinkKind::Email {
                    self.out.push_str("mailto:");
                }
                self.url(&dest);
                self.out.push('"');
                if !title.is_empty() {
                    self.out.push_str(" title=\"");
                    self.esc(&title);
                    self.out.push('"');
                }
                self.out.push('>');
            }
            Tag::Image { dest, title } => {
                self.out.push_str("<img src=\"");
                self.url(&dest);
                self.out.push_str("\" alt=\"");
                self.image = 1;
                self.image_titles.push(title.into_string());
            }
        }
    }

    fn end(&mut self, t: TagEnd) {
        match t {
            TagEnd::Paragraph => self.out.push_str("</p>\n"),
            TagEnd::Heading(l) => self.out.push_str(&format!("</h{l}>\n")),
            TagEnd::BlockQuote => {
                self.cr();
                self.out.push_str("</blockquote>\n");
            }
            TagEnd::CodeBlock => self.out.push_str("</code></pre>\n"),
            TagEnd::HtmlBlock | TagEnd::FootnoteDefinition | TagEnd::Image => {}
            TagEnd::List(ordered) => self.out.push_str(if ordered { "</ol>\n" } else { "</ul>\n" }),
            TagEnd::Item => self.out.push_str("</li>\n"),
            TagEnd::Table => {
                if self.body_rows {
                    self.cr();
                    self.out.push_str("</tbody>");
                    self.cr();
                }
                self.cr();
                self.out.push_str("</table>");
                self.cr();
            }
            TagEnd::TableHead => {
                self.cr();
                self.out.push_str("</tr>");
                self.cr();
                self.out.push_str("</thead>");
                self.in_head = false;
            }
            TagEnd::TableRow => {
                self.cr();
                self.out.push_str("</tr>");
            }
            TagEnd::TableCell => self.out.push_str(if self.in_head { "</th>" } else { "</td>" }),
            TagEnd::Emphasis => self.out.push_str("</em>"),
            TagEnd::Strong => self.out.push_str("</strong>"),
            TagEnd::Strikethrough => self.out.push_str("</del>"),
            TagEnd::Link => self.out.push_str("</a>"),
        }
    }
}
