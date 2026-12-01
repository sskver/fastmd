//! fastmd - pragmatic markdown -> html.
//!
//! Two-stage design, no AST: a line-based block scanner dispatches to
//! handlers, and an inline pass rewrites each text span straight into the
//! output buffer.

mod autolink;
mod blocks;
mod classify;
mod doc;
mod render;
mod entities;
mod footnotes;
mod html;
mod inline;
mod leaf;
mod lines;
mod lists;
mod refs;
mod tables;

use classify::*;
use inline::escape_html_to;
use lines::*;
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
    /// GFM pipe tables (header, delimiter row, body rows), as cmark-gfm
    /// renders them. off by default: the default is plain CommonMark
    pub tables: bool,
    /// GFM task list items (`- [ ] todo`, `- [x] done`) render a disabled
    /// checkbox. off by default
    pub tasklists: bool,
    /// GFM footnotes: `[^label]` references and `[^label]: body` definitions
    /// collected into a `<section class="footnotes">` at the end of the
    /// document, as cmark-gfm renders them. off by default
    pub footnotes: bool,
    /// strikethrough with one tilde, `~text~`, as GitHub and cmark-gfm have it: a run of
    /// one or two tildes can open or close, a longer run is plain text, and only runs of the
    /// same length pair. `~~text~~` is strikethrough with or without this. off by default
    pub single_tilde: bool,
    /// GFM extended autolinks: `www.example.com`, `http://`, `https://` and
    /// `ftp://` urls and email addresses become links without angle brackets,
    /// as cmark-gfm renders them. off by default
    pub autolinks: bool,
    /// cmark's default "safe" output, for untrusted input: raw HTML is replaced
    /// by `<!-- raw HTML omitted -->` and a link, image or autolink whose
    /// destination starts with `javascript:`, `vbscript:`, `file:` or `data:`
    /// (other than a png, gif, jpeg or webp image) gets an empty one. this
    /// is not a sanitizer: it keeps the markup you did not write out of the
    /// page, and nothing else
    pub safe: bool,
}

/// Convert markdown to html with options.
pub fn to_html_opt(src: &str, opt: &Options) -> String {
    // CommonMark counts both \r\n and a lone \r as line endings, so normalize
    // to \n; spec 2.3 "insecure characters": NUL becomes U+FFFD. one SIMD
    // pass finds out whether either is present, the rewrite only runs if so
    let b0 = src.as_bytes();
    let owned;
    let bytes = if inline::simd_find(b0, 0, [b'\r', 0]) < b0.len() {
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
    let mut c = Converter::new(src.len() + src.len() / 2, refs::Map::default(), body, *opt);
    // the dry run that finds later definitions is lazy: it only runs if
    // blocks() meets a reference it cannot resolve from definitions it has
    // already consumed
    c.scanned = !may_have_defs(body);
    c.blocks(body);
    c.render_footnotes();
    // every consumer strips the marker before text reaches the output (the
    // fuzz corpus never saw one leak); 0xFF in a String would be invalid UTF-8
    debug_assert!(!c.out.as_bytes().contains(&LAZY));
    // belt and braces for a gather shape the leaf tracker does not follow
    // (a chain of containers deeper than it tracks): the HTML for such an
    // input may be off, but the String stays valid UTF-8. the input is a
    // &str, so every 0xFF byte here is the marker
    if c.lazy_used && c.out.as_bytes().contains(&LAZY) {
        let mut v = c.out.into_bytes();
        v.retain(|&b| b != LAZY);
        // SAFETY: the marker was the only invalid byte the buffers ever held
        return unsafe { String::from_utf8_unchecked(v) };
    }
    c.out
}

/// marks a lazy continuation line in internal buffers. 0xFF never occurs in
/// UTF-8, and the input is a &str, so no document can contain it
pub(crate) const LAZY: u8 = 0xFF;

/// a leading LAZY byte marks a lazy continuation line in internal buffers
fn strip_lazy_marker(line: &[u8]) -> (&[u8], bool) {
    if line.first() == Some(&LAZY) {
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
    /// resume points for the payload walk over a link's children
    /// (inline::recycle), reused across images so it allocates once per
    /// document at worst rather than once per image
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
    /// the extensions and output mode that are switched on
    opt: Options,
    /// extended autolink state, touched only when `opt.autolinks` is on
    al: autolink::State,
    /// footnote definitions, references and numbering; allocated only when
    /// the extension is on
    fns: Option<Box<footnotes::Fns>>,
    /// where task list items may appear, for cmark-gfm's rules about them
    task: lists::TaskCtx,
    /// a lazy marker byte was pushed into some buffer, so the output may hold one
    lazy_used: bool,
    /// alignments of the delimiter row of the table being started
    table_aligns: Vec<u8>,
    /// the column of the table cell being rendered
    tcol: u32,
    /// link reference definitions, collected as they are consumed;
    /// completed by a dry run on the first unresolved reference
    refs: refs::Map,
    /// whole document (for the dry run)
    doc: &'a [u8],
    /// bytes of `doc` fully processed at the top level so far
    consumed: usize,
    /// true when no dry run is needed or it already ran
    scanned: bool,
    /// definition-collecting dry run: block parsing only, no inline work
    collect: bool,
    /// container nesting depth of the blocks() recursion; capped so a
    /// pathological input cannot overflow the stack (see MAX_DEPTH)
    depth: u32,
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
    fn new(cap: usize, refs: refs::Map, doc: &'a [u8], opt: Options) -> Self {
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
            opt,
            al: autolink::State::new(),
            fns: None,
            task: lists::TaskCtx::default(),
            lazy_used: false,
            table_aligns: Vec::new(),
            tcol: 0,
            refs,
            doc,
            consumed: 0,
            collect: false,
            scanned: false,
            depth: 0,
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

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_gfm;

/// block parser and renderer of the tree-first core (development entry point).
/// extensions that the new core does not carry yet fall back to `to_html_opt`
#[doc(hidden)]
pub fn to_html_core(src: &str, opt: &Options) -> String {
    if src.len() >= (1 << 31) {
        return to_html_opt(src, opt);
    }
    let b0 = src.as_bytes();
    let owned;
    let bytes = if inline::simd_find(b0, 0, [b'\r', 0]) < b0.len() {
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
    let body = if opt.front_matter { skip_front_matter(bytes).unwrap_or(bytes) } else { bytes };
    let mut d = doc::Parser::new(body, *opt).parse();
    let mut c = Converter::new(src.len() + src.len() / 2, std::mem::take(&mut d.refs), body, *opt);
    c.scanned = true;
    c.render_doc(body, &d);
    c.render_footnotes();
    d.recycle();
    c.out
}

#[doc(hidden)]
pub fn core_parse_only(src: &str) -> usize {
    let d = doc::Parser::new(src.as_bytes(), Options::default()).parse();
    d.nodes.len() + d.lines.len()
}
