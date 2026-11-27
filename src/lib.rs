//! fastmd - pragmatic markdown -> html.
//!
//! Two-stage design, no AST: a line-based block scanner dispatches to
//! handlers, and an inline pass rewrites each text span straight into the
//! output buffer.

mod blocks;
mod classify;
mod entities;
mod html;
mod inline;
mod lines;
mod lists;
mod refs;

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
}

/// Convert markdown to html with options.
pub fn to_html_opt(src: &str, opt: &Options) -> String {
    // one pass over the input fixes up everything the rest of the pipeline
    // refuses to special-case (skipped entirely when none of it is present):
    // - CommonMark counts both \r\n and a lone \r as line endings, so
    //   normalize to \n; spec 2.3 "insecure characters": NUL becomes U+FFFD
    // - the control bytes used for internal line markers are escaped: a
    //   literal \x01 becomes \x01\x02 and a literal \x02 \x01\x03, so the
    //   two-byte lazy-continuation marker \x01\x00 can never be text (NUL is
    //   gone by then, mapped to U+FFFD above)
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
    let mut c = Converter::new(src.len() + src.len() / 2, refs::Map::default(), body);
    // the dry run that finds later definitions is lazy: it only runs if
    // blocks() meets a reference it cannot resolve from definitions it has
    // already consumed
    c.scanned = !may_have_defs(body);
    c.blocks(body);
    // the fold-back pass runs when the input carried bytes that need it, or
    // when a lazy marker leaked into the output (an item that is one tight
    // paragraph renders its buffer straight to inline(), markers and all). the
    // second case costs one SSE2 pass over the output, so it is only looked
    // for when the first did not fire, and only if blocks() wrote a marker
    if esc || (c.lazy_marked && inline::simd_find(c.out.as_bytes(), 0, [1u8; 1]) < c.out.len()) {
        unmark(&mut c.out);
    }
    c.out
}

/// reverse the input escaping: \x01\x02 -> \x01, \x01\x03 -> \x02, and a
/// \x01\x00 lazy marker that reached the output is dropped. destinations are
/// the one place these bytes get percent-encoded before this pass runs, so
/// refs::unescape_into folds the pairs back at encoding time instead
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

impl<'a> Converter<'a> {
    fn new(cap: usize, refs: refs::Map, doc: &'a [u8]) -> Self {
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
            collect: false,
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
