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
    pub(crate) defs: std::collections::HashMap<
        Vec<u8>,
        usize,
        std::hash::BuildHasherDefault<refs::FxHasher>,
    >,
    pub(crate) list: Vec<FnDef>,
    /// list indices in numbering order: the order the section renders in
    pub(crate) order: Vec<usize>,
    pub(crate) next: u32,
}

impl Fns {
    pub(crate) fn new() -> Self {
        Fns {
            defs: std::collections::HashMap::default(),
            list: Vec::new(),
            order: Vec::new(),
            next: 1,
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

/// does this line open a fenced code block, at visual indent `ind` with
/// content `rest`; returns (fence char, fence run length)
fn fence_open_at(ind: usize, rest: &[u8]) -> Option<(u8, usize)> {
    if ind >= 4 || rest.is_empty() || (rest[0] != b'`' && rest[0] != b'~') {
        return None;
    }
    let fc = rest[0];
    let run = byte_run(rest, fc);
    if run < 3 {
        return None;
    }
    let info = rest[run..].trim_ascii_end();
    if fc == b'`' && info.contains(&b'`') {
        return None;
    }
    Some((fc, run))
}

/// does this line close the fence (fc, run)
fn fence_close_at(ind: usize, rest: &[u8], fc: u8, run: usize) -> bool {
    if ind >= 4 || rest.first() != Some(&fc) {
        return false;
    }
    let r = byte_run(rest, fc);
    r >= run && rest[r..].trim_ascii_end().is_empty()
}

impl Converter<'_> {
    /// consume the footnote definition opening at `ls` (a line whose content
    /// starts with `[^`): gather the body per the indent rules, then render
    /// it (or, in collect mode, register a placeholder so forward references
    /// can resolve). None if the line is not a valid definition opener.
    pub(crate) fn footnote_def(&mut self, src: &[u8], ls: usize) -> Option<usize> {
        let le = line_end(src, ls);
        // the caller proved indent < 4; the label scan starts at the content
        let (_, k0) = lead(&src[ls..le]);
        let (label, cs) = fn_def_label(&src[ls + k0..le])?;
        let cs = cs + k0;
        let n = src.len();
        // content after the colon: spaces and tabs are stripped, the rest
        // of the line opens the note's first block. cs is line-relative
        let mut k = ls + cs;
        while k < le && (src[k] == b' ' || src[k] == b'\t') {
            k += 1;
        }
        let mark = self.scratch.len();
        if k < le {
            self.scratch.extend_from_slice(&src[k..le]);
            self.scratch.push(b'\n');
        }
        let mut pos = if le < n { le + 1 } else { le };
        // fence state of the note's first line: while a fence is open the
        // gathered lines are code content, not an open paragraph, and the
        // next under-indented line ends the note (cmark-gfm agrees)
        let mut fence = if k < le { fence_open_at(0, &src[k..le]) } else { None };
        // lazy continuation applies only while a paragraph is actually open
        // inside the note: a first line like `>` opens a blockquote, not a
        // paragraph, so the next unindented line is not part of the note
        let mut last_para = k < le && fence.is_none() && opens_paragraph(&src[k..le], false);
        loop {
            if pos >= n {
                break;
            }
            let le2 = line_end(src, pos);
            let l2 = &src[pos..le2];
            let after = if le2 < n { le2 + 1 } else { le2 };
            let (i2, k2) = lead(l2);
            if k2 >= l2.len() {
                // blank line: the note continues only if the next
                // non-blank line is indented 4 or more
                let mut j = after;
                let mut blanks = 1usize;
                let mut found = false;
                while j < n {
                    let le3 = line_end(src, j);
                    let l3 = &src[j..le3];
                    let (i3, k3) = lead(l3);
                    if k3 >= l3.len() {
                        blanks += 1;
                        j = if le3 < n { le3 + 1 } else { le3 };
                        continue;
                    }
                    found = i3 >= 4;
                    break;
                }
                // the blank lines belong to the note either way: an open
                // fence takes them as content (cmark-gfm's `<pre>` keeps
                // the newline) and a paragraph drops trailing whitespace
                // anyway; only the line past them is left to the caller
                for _ in 0..blanks {
                    self.scratch.push(b'\n');
                }
                pos = j;
                if !found {
                    break;
                }
                last_para = false;
                continue;
            }
            if i2 >= 4 {
                let (b, sp) = dedent(l2, 0, 4);
                for _ in 0..sp {
                    self.scratch.push(b' ');
                }
                self.scratch.extend_from_slice(&l2[b..]);
                self.scratch.push(b'\n');
                // the buffer line blocks() will see: sp columns, then text
                if let Some((fc, run)) = fence {
                    if fence_close_at(sp, &l2[b..], fc, run) {
                        fence = None;
                    }
                } else if let Some(f) = fence_open_at(sp, &l2[b..]) {
                    fence = Some(f);
                }
                last_para = fence.is_none() && opens_paragraph(&l2[b..], false);
                pos = after;
                continue;
            }
            // under 4 columns: a lazy paragraph line keeps the note open,
            // but a new footnote definition never does (back-to-back
            // definitions are separate notes), and neither does any line
            // that can start a block
            if last_para
                && fn_def_label(&l2[k2..]).is_none()
                && !starts_block(&l2[k2..])
            {
                // the previous gathered line already ended with \n: this
                // one continues its paragraph, no blank inserted
                self.scratch.extend_from_slice(&l2[k2..]);
                self.scratch.push(b'\n');
                pos = after;
                continue;
            }
            break;
        }
        let end = self.scratch.len();
        let key = refs::normalize(&label);
        let mut clean = String::new();
        inline::encode_dest(&mut clean, &label);

        if self.collect {
            let fns = self.fns.get_or_insert_with(|| Box::new(Fns::new()));
            fns.defs.entry(key).or_insert_with(|| {
                fns.list.push(FnDef {
                    clean,
                    body: String::new(),
                    splice: 0,
                    rendered: false,
                    number: 0,
                    occ: 0,
                });
                fns.list.len() - 1
            });
            // cmark-gfm's prepass parses every note body, so a definition
            // nested inside one is a legal forward reference target even
            // when the enclosing note is never used: walk the body too.
            // collect mode keeps inline (and thus the output) quiet; the
            // discarded dry-run output may still hold block tags
            let buf = std::mem::take(&mut self.scratch);
            let base = self.base;
            self.base = base + 4;
            self.depth += 1;
            self.blocks(&buf[mark..end]);
            self.depth -= 1;
            self.base = base;
            self.scratch = buf;
            self.scratch.truncate(mark);
            return Some(pos);
        }

        // render the body through the normal block machinery into a
        // captured buffer: the note is a container whose content column is
        // 4, like a list item with a four-column marker
        let body = {
            let saved = std::mem::take(&mut self.out);
            let tight = std::mem::replace(&mut self.in_tight, false);
            let base = self.base;
            self.base = base + 4;
            self.depth += 1;
            let buf = std::mem::take(&mut self.scratch);
            self.blocks(&buf[mark..end]);
            self.scratch = buf;
            self.depth -= 1;
            self.base = base;
            self.in_tight = tight;
            std::mem::replace(&mut self.out, saved)
        };
        self.scratch.truncate(mark);
        let splice = match body.strip_suffix("</p>\n") {
            Some(_) => body.rfind("</p>").unwrap(),
            None => body.len(),
        };

        let fns = self.fns.get_or_insert_with(|| Box::new(Fns::new()));
        match fns.defs.get(&key).copied() {
            // the first definition of a label owns the body; a dry-run
            // placeholder takes this one. a shadowed duplicate still paid
            // for its render above, which is the point: its references got
            // their numbers and backref ids
            Some(idx) => {
                let d = &mut fns.list[idx];
                if !d.rendered {
                    d.body = body;
                    d.splice = splice;
                    d.rendered = true;
                }
            }
            None => {
                fns.defs.insert(key, fns.list.len());
                fns.list.push(FnDef {
                    clean,
                    body,
                    splice,
                    rendered: true,
                    number: 0,
                    occ: 0,
                });
            }
        }
        Some(pos)
    }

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
        let label = &t[i + 2..j];
        let mut idx = {
            let key = refs::normalize_into(label, &mut self.normbuf);
            match &self.fns {
                Some(f) => f.defs.get(key).copied(),
                None => None,
            }
        };
        if idx.is_none() && !self.scanned {
            // forward reference: the definition may be ahead of us, exactly
            // as for link references, and the same dry run finds it. the
            // dry run must run even while fns is still None: a document
            // whose first footnote use is a forward reference has no map
            // yet, and bailing on `?` here is what lost those references
            self.scanned = true;
            self.collect_defs();
            let key = refs::normalize_into(label, &mut self.normbuf);
            idx = match &self.fns {
                Some(f) => f.defs.get(key).copied(),
                None => None,
            };
        }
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
