//! fastmd - pragmatic markdown -> html.
//!
//! Three stages. A line-by-line block parser, which follows cmark's algorithm, builds a flat tree
//! of blocks whose text stays in the source as ranges. A walk over that tree writes the html, and
//! an inline pass rewrites each text span straight into the output buffer.

mod autolink;
mod classify;
mod doc;
mod entities;
mod footnotes;
mod html;
mod inline;
mod lines;
mod refs;
mod render;

#[cfg(feature = "events")]
pub mod events;

#[cfg(feature = "hooks")]
pub mod hooks;
#[cfg(not(feature = "hooks"))]
mod hooks;

use classify::*;
use inline::escape_html_to;
use lines::*;
pub use inline::escape_html;

/// Convert markdown to html.
pub fn to_html(src: &str) -> String {
    to_html_opt(src, &Options::default())
}

/// What to convert beyond plain CommonMark. Everything is off by default, and `~~strikethrough~~`
/// is always on.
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
///
/// # Panics
///
/// If `src` is 4 GiB or longer: the block tree keeps its text as 32 bit offsets into the source.
pub fn to_html_opt(src: &str, opt: &Options) -> String {
    convert(src, opt, None)
}

#[inline]
fn convert(src: &str, opt: &Options, hooks: Option<&mut dyn hooks::Hooks>) -> String {
    let input_len = src.len();
    let src = skip_bom(src);
    // one SIMD pass finds out whether the input holds a \r or a NUL; the
    // rewrite only runs if so. (folding this check into the parser's newline
    // scan was tried: it costs more on short-line documents than the pass saves)
    let b0 = src.as_bytes();
    let owned;
    let bytes = if inline::find_long(b0, 0, [b'\r', 0]) < b0.len() {
        owned = normalize(b0);
        &owned[..]
    } else {
        b0
    };
    assert!(bytes.len() < u32::MAX as usize, "fastmd: input of 4 GiB or more is not supported");
    let body = if opt.front_matter { skip_front_matter(bytes).unwrap_or(bytes) } else { bytes };
    // the blocks first: every definition and footnote is known before the first inline is rendered
    let mut d = doc::Parser::new(body, *opt).parse();
    let mut c = Converter::new(src.len() + src.len() / 2, input_len, std::mem::take(&mut d.refs), *opt);
    if let Some(h) = hooks {
        c.hook_wants = h.wants();
        c.hooks = Some(h);
    }
    c.render_doc(body, &d);
    c.render_footnotes();
    d.recycle();
    c.out
}

/// a byte order mark in front of the text is not part of it (cmark skips one too)
pub(crate) fn skip_bom(src: &str) -> &str {
    src.strip_prefix('\u{feff}').unwrap_or(src)
}

/// CommonMark counts both \r\n and a lone \r as line endings, so they become
/// \n; spec 2.3 "insecure characters": NUL becomes U+FFFD
pub(crate) fn normalize(b: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    loop {
        // everything up to the next one is copied as it is, a line at a time in a CRLF file
        let j = inline::simd_find(b, i, [b'\r', 0]);
        v.extend_from_slice(&b[i..j]);
        if j == b.len() {
            break;
        }
        i = j + 1;
        if b[j] == 0 {
            v.extend_from_slice("\u{FFFD}".as_bytes());
        } else {
            v.push(b'\n');
            if b.get(i) == Some(&b'\n') {
                i += 1;
            }
        }
    }
    v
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

struct Converter<'h> {
    out: String,
    /// scratch buffer reused for paragraph text gathered from several lines
    scratch: Vec<u8>,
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
    /// the last inline scan found no `&` `"` `>` or literal `<` in its text:
    /// its text nodes need no escaping
    text_clean: bool,
    /// emphasis matches for the current inline pass
    matchbuf: Vec<inline::M>,
    /// scratch for normalized reference labels
    normbuf: Vec<u8>,
    /// the extensions and output mode that are switched on
    opt: Options,
    /// extended autolink state, touched only when `opt.autolinks` is on
    al: autolink::State,
    /// footnote definitions, references and numbering; allocated only when
    /// the extension is on
    fns: Option<Box<footnotes::Fns>>,
    /// the column of the table cell being rendered
    tcol: u32,
    /// link reference definitions, collected by the block parser
    refs: refs::Map,
    /// how many bytes of destinations and titles references may still copy into the output
    ref_budget: usize,
    /// the hooks of a `to_html_with` call, and the points they asked for
    hooks: Option<&'h mut dyn hooks::Hooks>,
    hook_wants: hooks::Wants,
    /// the buffer a heading hook renders its content into, kept between headings
    #[cfg_attr(not(feature = "hooks"), allow(dead_code))]
    hook_buf: String,
    /// html to write after each open table, innermost last
    #[cfg_attr(not(feature = "hooks"), allow(dead_code))]
    table_after: Vec<String>,
    /// scratch for the event walker
    #[cfg(feature = "events")]
    evbuf: Vec<u8>,
}

/// hard limit on the nesting of block containers and of inline link/emphasis. past the cap
/// blockquote/list markers become paragraph text and deep inline wrappers render flattened (links)
/// or with an empty alt (images) instead of aborting the process, and the work per line stays
/// bounded by the cap
const MAX_DEPTH: u32 = 1000;

/// how many bytes of destinations and titles the references of a document may expand to, or the
/// length of the input if that is more: cmark's limit. one long definition used over and over would
/// otherwise make the output quadratic in the input. past it a reference stays text
const MAX_REF_EXPANSION: usize = 100_000;

impl<'h> Converter<'h> {
    fn new(cap: usize, src_len: usize, refs: refs::Map, opt: Options) -> Self {
        Converter {
            out: String::with_capacity(cap),
            scratch: Vec::new(),
            nodebuf: Vec::new(),
            c3buf: html::Cursor3::new(),
            paypool: Vec::new(),
            spanstack: Vec::new(),
            bracketbuf: Vec::new(),
            dead_upto: 0,
            text_clean: false,
            matchbuf: Vec::new(),
            normbuf: Vec::new(),
            opt,
            al: autolink::State::new(),
            fns: None,
            tcol: 0,
            refs,
            ref_budget: src_len.max(MAX_REF_EXPANSION),
            hooks: None,
            hook_wants: hooks::Wants::NONE,
            table_after: Vec::new(),
            hook_buf: String::new(),
            #[cfg(feature = "events")]
            evbuf: Vec::new(),
        }
    }

    /// cmark's cr(): separate blocks with a newline, but never at the very
    /// start of the output nor twice in a row
    fn cr(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }
}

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
