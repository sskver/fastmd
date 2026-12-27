//! GFM footnotes: `[^label]` references and `[^label]: body` definitions,
//! rendered like cmark-gfm 0.29, quirks included:
//!
//! - a label may not contain whitespace or `[`, is capped at MAX_LABEL
//!   bytes, and is matched case-insensitively but rendered with the
//!   definition's own case; no backslash unescaping
//! - a definition can interrupt a paragraph, and its body continues for
//!   lines indented 4 or more (or lazy paragraph lines); after a blank
//!   line only indented content stays in the note
//! - with the extension on, a `[^` line that is not a valid footnote
//!   definition is not a link definition either
//! - numbering is by first reference in document order, and that order
//!   includes references inside *every* definition body - even one whose
//!   label is never used and one shadowed by an earlier duplicate: those
//!   bodies are rendered for their side effects and thrown away, and
//!   their backref anchors may dangle
//! - an unreferenced label renders no `<li>`; a reference immediately
//!   followed by `(` is an inline link, not a reference; a reference in
//!   image alt text counts but renders as nothing
//! - the section is `<section class="footnotes" data-footnotes>`, and the
//!   backrefs splice inside the note's last paragraph, or land on their
//!   own line after it when the body ends with something else

use super::*;

/// outcome of a footnote reference scan at `[`
pub(crate) enum FnScan {
    /// not a footnote candidate: leave the bracket to the link machinery
    NotCandidate,
    /// well-formed `[^label]` with an unknown label: raw source text
    Raw(usize),
    /// resolved: the sup markup and the index past the `]`
    Sup(String, usize),
}

pub(crate) struct FnDef {
    /// the label through cmark's url encoder: what ids and hrefs use
    pub(crate) clean: String,
    /// the rendered note body (empty until the real pass renders it)
    pub(crate) body: String,
    /// offset in `body` where the backrefs go (inside the last `</p>`)
    pub(crate) splice: usize,
    /// false while this is a dry-run placeholder awaiting its body
    pub(crate) rendered: bool,
    /// 0 until the first reference resolves; then the assigned number
    pub(crate) number: u32,
    /// references resolved so far, drives the `fnref-...-K` id suffixes
    pub(crate) occ: u32,
}

pub(crate) struct Fns {
    pub(crate) defs: std::collections::HashMap<Vec<u8>, usize>,
    pub(crate) list: Vec<FnDef>,
    /// list indices in numbering order: the order the section renders in
    pub(crate) order: Vec<usize>,
    pub(crate) next: u32,
    /// the text is only being read again (for a hook): a reference must not be numbered twice
    pub(crate) reading: bool,
}

impl Fns {
    pub(crate) fn new() -> Self {
        Fns {
            defs: std::collections::HashMap::default(),
            list: Vec::new(),
            order: Vec::new(),
            next: 1,
            reading: false,
        }
    }
}

/// `[^label]:` at the start of a line slice: (label bytes, offset past the
/// colon). None if the line is not a footnote definition opener.
pub(crate) fn fn_def_label(line: &[u8]) -> Option<(Vec<u8>, usize)> {
    if !line.starts_with(b"[^") {
        return None;
    }
    // no cap here: cmark-gfm's definition scan is uncapped (a 1001-byte
    // label IS a definition), and the scan is once per line so it cannot
    // go quadratic the way the per-candidate reference scan can
    let mut i = 2;
    while i < line.len() && line[i] != b']' {
        // no whitespace, no backslash escapes: raw bytes. `[` is allowed
        // (cmark-gfm's `[^[]:` is a definition with label `[`); the scan
        // just stops at the first `]`
        if matches!(line[i], b' ' | b'\t' | b'\r' | b'\n') {
            return None;
        }
        i += 1;
    }
    let lstart = 2;
    if i >= line.len() || i == lstart {
        return None;
    }
    if line.get(i + 1) != Some(&b':') {
        return None;
    }
    Some((line[lstart..i].to_vec(), i + 2))
}

impl Converter<'_> {
    /// scan and resolve the footnote reference `[^label]` at `t[i]`
    pub(crate) fn footnote_ref(&mut self, t: &[u8], i: usize) -> FnScan {
        let n = t.len();
        // the reference label scan is backslash-aware (a `\]` is label
        // content), unlike the definition scan. the scan is BOUNDED at
        // MAX_LABEL + 1 bytes: an unbounded scan made every `[^` candidate
        // in a whitespace-less multi-MB paragraph walk to the end of the
        // span, quadratic on `[^aaa...` * n (the unclosed.md repro)
        let maxj = (i + 2 + inline::MAX_LABEL + 1).min(n);
        let mut j = i + 2;
        while j < maxj && t[j] != b']' {
            match t[j] {
                b'\\' if j + 1 < n && t[j + 1] != b'\n' => j += 2,
                // `[` is NOT a rejection here (unlike the definition scan):
                // cmark-gfm claims `[^a[^b]]` whole and renders it raw,
                // it does not fall through to let the inner bracket resolve
                b' ' | b'\t' | b'\r' | b'\n' => return FnScan::NotCandidate,
                _ => j += 1,
            }
        }
        if j >= maxj || j == i + 2 {
            // no `]` within the cap, or an empty label: not a candidate
            return FnScan::NotCandidate;
        }
        // `](` is an inline link only if a link tail actually parses there:
        // cmark-gfm hands `[^r](url)` to the link parser, caret and all,
        // but resolves `[^a](` (no closer) as a reference against the same
        // definition the link would have used
        if t.get(j + 1) == Some(&b'(') {
            // no pre-scan for a `)` ahead: that scan runs to the end of the
            // span for every candidate, quadratic on `[^a](` repeated with
            // no closer. the tail parse bails on its own
            if inline::parse_inline_tail(t, j + 2).is_some() {
                return FnScan::NotCandidate;
            }
        }
        // `[^r][label]` with a definition for the second label is a link, caret and all
        if t.get(j + 1) == Some(&b'[') {
            if let Some(e) = inline::label_end(t, j + 1, inline::MAX_LABEL) {
                let lab = &t[j + 2..e];
                if !lab.trim_ascii().is_empty() && self.lookup_ref(lab).is_some() {
                    return FnScan::NotCandidate;
                }
            }
        }
        let label = &t[i + 2..j];
        let idx = {
            let key = refs::normalize_into(label, &mut self.normbuf);
            match &self.fns {
                Some(f) => f.defs.get(key).copied(),
                None => None,
            }
        };
        let idx = match idx {
            Some(x) => x,
            None => {
                // no footnote definition: a link definition with the same
                // bracketed label (`^label`) still wins, exactly as it did
                // before the extension; only when nothing matches does
                // cmark-gfm's scanner claim the candidate and render it
                // raw, backslashes and all
                let mut lab = Vec::with_capacity(j - i - 1);
                lab.push(b'^');
                lab.extend_from_slice(label);
                if self.lookup_ref(&lab).is_some() {
                    return FnScan::NotCandidate;
                }
                return FnScan::Raw(j + 1);
            }
        };
        let fns = self.fns.as_mut().unwrap();
        if fns.reading {
            return FnScan::Sup(String::new(), j + 1);
        }
        let d = &mut fns.list[idx];
        d.occ += 1;
        let occ = d.occ;
        if d.number == 0 {
            d.number = fns.next;
            fns.next += 1;
            fns.order.push(idx);
        }
        let num = d.number;
        let sfx = if occ > 1 { format!("-{occ}") } else { String::new() };
        let markup = format!(
            "<sup class=\"footnote-ref\"><a href=\"#fn-{}\" id=\"fnref-{}{}\" data-footnote-ref>{}</a></sup>",
            d.clean, d.clean, sfx, num
        );
        FnScan::Sup(markup, j + 1)
    }

    /// one backref: `↩` alone for the first reference of a note, `↩<sup>K</sup>`
    /// and a `-K` id suffix for every later one
    fn backref(out: &mut String, clean: &str, num: u32, occ: u32) {
        let sfx = if occ > 1 { format!("-{occ}") } else { String::new() };
        out.push_str(" <a href=\"#fnref-");
        out.push_str(clean);
        out.push_str(&sfx);
        out.push_str(
            "\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"",
        );
        out.push_str(&num.to_string());
        out.push_str(&sfx);
        out.push_str("\" aria-label=\"Back to reference ");
        out.push_str(&num.to_string());
        out.push_str(&sfx);
        out.push_str("\">\u{21a9}");
        if occ > 1 {
            out.push_str("<sup class=\"footnote-ref\">");
            out.push_str(&occ.to_string());
            out.push_str("</sup>");
        }
        out.push_str("</a>");
    }

    /// append the footnote section: every referenced note, in numbering
    /// order, with its backrefs spliced in. the whole document has been
    /// rendered by now, so every body and every reference count is final
    pub(crate) fn render_footnotes(&mut self) {
        let fns = match self.fns.take() {
            Some(f) if !f.order.is_empty() => f,
            other => {
                self.fns = other;
                return;
            }
        };
        self.cr();
        self.out
            .push_str("<section class=\"footnotes\" data-footnotes>\n<ol>\n");
        for &idx in &fns.order {
            let d = &fns.list[idx];
            self.out.push_str("<li id=\"fn-");
            self.out.push_str(&d.clean);
            self.out.push_str("\">\n");
            let mut refs = String::new();
            for occ in 1..=d.occ {
                Self::backref(&mut refs, &d.clean, d.number, occ);
            }
            if d.splice < d.body.len() {
                // body ends inside its last paragraph: the backrefs join
                // its text, each one space-separated
                self.out.push_str(&d.body[..d.splice]);
                self.out.push_str(&refs);
                self.out.push_str(&d.body[d.splice..]);
            } else {
                // empty body, or one that ends with a non-paragraph block:
                // the backrefs get their own line, no leading space
                self.out.push_str(&d.body);
                self.out.push_str(refs.strip_prefix(' ').unwrap_or(&refs));
                self.out.push('\n');
            }
            self.out.push_str("</li>\n");
        }
        self.out.push_str("</ol>\n</section>\n");
        self.fns = Some(fns);
    }
}
