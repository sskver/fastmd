//! the inline scanner: one pass over a span of text that records nodes, code spans and raw html

use super::*;

/// bytes that force the full inline scanner (the reference for find_text's test)
#[cfg(test)]
pub(super) const INLINE_SET: [u8; 9] = *b"\\`*_~[]!<";

/// INLINE_SET plus newline: every byte the scanner itself must visit
pub(super) const SCAN_SET: [u8; 10] = *b"\\`*_~[]!<\n";

/// no inline syntax and no newline preceded by a space or a tab (the soft/hard
/// break handling must trim those): the span can be escaped as it is. one
/// pass over SCAN_SET, stopping at the first byte that rules it out
#[inline]
pub(super) fn is_plain(t: &[u8]) -> bool {
    let mut i = simd_find(t, 0, SCAN_SET);
    while i < t.len() {
        if t[i] != b'\n' || (i > 0 && matches!(t[i - 1], b' ' | b'\t')) {
            return false;
        }
        i = simd_find(t, i + 1, SCAN_SET);
    }
    true
}

impl Converter<'_> {
    pub(crate) fn inline(&mut self, t: &[u8]) {
        if self.opt.autolinks {
            self.inline_al(t);
        } else {
            self.inline_body::<false>(t);
        }
    }

    // the autolink build of inline_body lives out of line, so the default one
    // keeps single call sites for scan_into and emit and stays inlined into
    // inline() as it was before the extension existed
    #[inline(never)]
    pub(super) fn inline_al(&mut self, t: &[u8]) {
        self.inline_body::<true>(t);
    }

    #[inline(always)]
    pub(super) fn inline_body<const AL: bool>(&mut self, t: &[u8]) {
        // fast path: no inline syntax at all -> straight escape+decode, or a
        // plain copy when the same pass saw nothing to escape either
        let (plain, esc) = match find_text::<true>(t, 0) {
            Some((stop, esc)) => (stop == t.len(), esc),
            None => (is_plain(t), true),
        };
        if AL {
            self.al.trig.sweep(t);
            self.al.has_at = self.al.trig.at;
        }
        if plain && !(AL && self.al.trig.any(t.len())) {
            if esc {
                escape_html_to(t, &mut self.out, ESC_INLINE);
            } else {
                push_run(&mut self.out, t);
            }
            return;
        }
        let mut nodes = std::mem::take(&mut self.nodebuf);
        nodes.clear();
        let mut c3 = std::mem::take(&mut self.c3buf);
        c3.reset(); // cached terminator positions belong to one span only
        let saw_emph = self.scan_into::<AL>(t, &mut nodes, &mut c3);
        self.c3buf = c3;
        let nlen = nodes.len();
        if saw_emph {
            let mut ms = std::mem::take(&mut self.matchbuf);
            ms.clear();
            process_emphasis(&mut nodes, 0, nlen, &mut ms, 0);
            self.emit::<AL>(t, &mut nodes, &ms, 0, nlen, 0);
            self.matchbuf = ms;
        } else {
            self.emit::<AL>(t, &mut nodes, &[], 0, nlen, 0);
        }
        self.nodebuf = nodes;
    }

    // ----------------------------------------------------------------
    // scan
    // ----------------------------------------------------------------

    pub(super) fn scan_into<const AL: bool>(&mut self, t: &[u8], out: &mut Vec<N>, c3: &mut html::Cursor3) -> bool {
        out.clear();
        let n = t.len();
        let mut brackets = std::mem::take(&mut self.bracketbuf);
        brackets.clear();
        self.dead_upto = 0;
        let mut ts = 0; // text run start
        let al = AL;
        let mut trig = self.al.trig;
        // set once any text the scan walked over holds a byte escape_html_to
        // rewrites; while it stays clear the text nodes are copied as they are
        let mut esc = false;
        // the next scanner stop at or after `from`
        // the stop found last. an autolink trigger can come before it, and the search from there would
        // only find it again: with no other stop ahead, one walk to the end of the text per trigger
        let mut stop = 0;
        macro_rules! next_stop {
            ($from:expr) => {{
                let from = $from;
                if !AL || stop < from || from == 0 {
                    stop = find_stop!(from);
                }
                stop
            }};
        }
        macro_rules! find_stop {
            ($from:expr) => {{
                let from = $from;
                match find_text::<false>(t, from) {
                    Some((j, e)) => {
                        esc |= e;
                        j
                    }
                    None => {
                        esc = true;
                        simd_find(t, from, SCAN_SET)
                    }
                }
            }};
        }
        let mut i = next_stop!(0);
        if al {
            i = trig.stop(t, 0, i);
        }
        let mut saw_emph = false; // any */_ delimiter seen
        // monotone cursors: the first '>' or control byte (autolink end)
        // and the first ')' (inline link tail end) at or after `i`. both
        // let a scan bail in O(1) when its terminator does not exist.
        // computed lazily (usize::MAX = not yet needed) so documents
        // without autolinks or `](` never pay for the pre-scan
        let mut gt = usize::MAX;
        let mut rp = usize::MAX;
        // unclosed `<!--`/`<?`/`<![CDATA[` at the end of a line: the terminator
        // may sit on a later line of the same span, and each form has its own
        // first position. lazily primed (usize::MAX = not scanned yet), so
        // documents without an unclosed `<!--`/`<?` never pay for these scans
        let mut cmt = usize::MAX;
        let mut pi = usize::MAX;
        let mut ticks = Ticks::default();

        while i < n {
            match t[i] {
                b'\\' if i + 1 < n && t[i + 1] == b'\n' => {
                    // unlike the two-space break, the whitespace before a
                    // backslash break is content and stays (cmark agrees)
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    out.push(N::new(Kind::Br, ts, i + 2));
                    i += 2;
                    while t.get(i) == Some(&b' ') {
                        i += 1;
                    }
                    ts = i;
                }
                b'\\' if i + 1 < n && is_ascii_punct(t[i + 1]) => {
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    let mut nd = N::new(Kind::Esc, i + 1, i + 2);
                    nd.c = t[i + 1];
                    out.push(nd);
                    i += 2;
                    ts = i;
                }
                b'`' => {
                    if let Some((close, next)) = code_span(t, i, &mut ticks) {
                        if i > ts {
                            out.push(N::new(Kind::Text, ts, i));
                        }
                        let (cs, ce) = code_bounds(t, i, close);
                        out.push(N::new(Kind::Code, cs, ce));
                        i = next;
                        ts = i;
                    } else {
                        // no matching closer: the whole run is literal text
                        i += run_len(t, i, b'`');
                    }
                }
                b'*' | b'_' | b'~' => {
                    let c = t[i];
                    let k = run_len(t, i, c);
                    // one-tilde mode (cmark-gfm): a run of three or more is plain text; otherwise a
                    // single tilde cannot form anything
                    if c == b'~' && if self.opt.single_tilde { k > 2 } else { k < 2 } {
                        i += k;
                        let j = next_stop!(i);
                        i = if al { trig.stop(t, i, j) } else { j };
                        continue;
                    }
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    push_delim_run(t, out, i, c, k, self.opt.single_tilde);
                    saw_emph = true;
                    i += k;
                    ts = i;
                }
                b'!' if t.get(i + 1) == Some(&b'[') => {
                    // before `[^` the bang is plain text (cmark-gfm), whatever the label turns
                    // out to be: the `[` that follows is a footnote reference, a link or
                    // literal text exactly as it would be on its own, never an image
                    if self.opt.footnotes && t.get(i + 2) == Some(&b'^') && !(i > 0 && t[i - 1] == b'\\') {
                        i += 1;
                    } else {
                        let esc = i > 0 && t[i - 1] == b'\\';
                        if i > ts {
                            out.push(N::new(Kind::Text, ts, if esc { i - 1 } else { i }));
                        }
                        let mut nd = N::new(Kind::Open, i, i + 2);
                        nd.n = 1;
                        if let Some(&top) = brackets.last() {
                            out[top].set_after(true);
                        }
                        brackets.push(out.len());
                        out.push(nd);
                        i += 2; // past '!' and '['
                        ts = i;
                    }
                }
                b'[' => {
                    // a footnote reference is not a bracket at all: it
                    // resolves against the definition map and emits its sup
                    // markup; anything else (bad label, `](`, unknown label)
                    // falls through to the link machinery
                    let fr = if self.opt.footnotes && t.get(i + 1) == Some(&b'^') {
                        self.footnote_ref(t, i)
                    } else {
                        crate::footnotes::FnScan::NotCandidate
                    };
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    match fr {
                        crate::footnotes::FnScan::Sup(markup, next) => {
                            let mut nd = N::new(Kind::FnRef, i, next);
                            let mut p = N::new_pay(&mut self.paypool);
                            p.dest.extend_from_slice(markup.as_bytes());
                            nd.pay = Some(p);
                            out.push(nd);
                            i = next;
                            ts = i;
                        }
                        crate::footnotes::FnScan::Raw(next) => {
                            // unknown label: the whole candidate is literal
                            // source text, the scanner claimed the bracket
                            // (and never looked at the label's bytes)
                            esc = true;
                            out.push(N::new(Kind::Text, i, next));
                            i = next;
                            ts = i;
                        }
                        crate::footnotes::FnScan::NotCandidate => {
                            if let Some(&top) = brackets.last() {
                                out[top].set_after(true);
                            }
                            brackets.push(out.len());
                            out.push(N::new(Kind::Open, i, i + 1));
                            i += 1;
                            ts = i;
                        }
                    }
                }
                b']' => {
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    if rp == usize::MAX || rp <= i {
                        rp = simd_find(t, i, RP);
                    }
                    match self.try_link(t, out, &mut brackets, i, rp) {
                        Some(next) => {
                            i = next;
                            ts = i;
                        }
                        None => {
                            let mut nd = N::new(Kind::Esc, i, i + 1);
                            nd.c = b']';
                            out.push(nd);
                            i += 1;
                            ts = i;
                        }
                    }
                }
                b'<' => {
                    if gt == usize::MAX || gt <= i {
                        gt = simd_find_stop(t, i, b'>');
                    }
                    // an unclosed comment or PI on this line may still end on a
                    // later line of the same span; the Cursor3 slots hold the
                    // same positions, refreshed when one was consumed past them
                    if t[i..].starts_with(b"<!--") && (cmt == usize::MAX || cmt <= i + 4) {
                        cmt = c3.at(t, b"-->", i + 4);
                    } else if t.get(i + 1) == Some(&b'?') && (pi == usize::MAX || pi <= i + 2) {
                        pi = c3.at(t, b"?>", i + 2);
                    }
                    if let Some((node, next)) = self.lt_handler(t, i, &mut gt, c3, &mut cmt, &mut pi) {
                        if i > ts {
                            out.push(N::new(Kind::Text, ts, i));
                        }
                        out.push(node);
                        i = next;
                        ts = i;
                    } else {
                        esc = true; // a literal `<` in the text
                        i += 1;
                    }
                }
                b'\n' => {
                    // the hard break needs two spaces right before the
                    // newline: a tab there breaks the run (cmark agrees),
                    // but every trailing space and tab is still trimmed
                    let mut sp = i;
                    while sp > ts && t[sp - 1] == b' ' {
                        sp -= 1;
                    }
                    let k = trim_spaces(t, ts, sp);
                    if k > ts {
                        out.push(N::new(Kind::Text, ts, k));
                    }
                    let kind = if i - sp >= 2 { Kind::Br } else { Kind::Soft };
                    out.push(N::new(kind, k, i + 1));
                    i += 1;
                    while t.get(i) == Some(&b' ') {
                        i += 1;
                    }
                    ts = i;
                }
                // extended autolinks: the stop here is a `www.` or a `://`
                // found by the trigger cursors, never an ordinary byte
                b'w' if al => {
                    if brackets.is_empty() {
                        if let Some(end) = autolink::www(t, i) {
                            if i > ts {
                                out.push(N::new(Kind::Text, ts, i));
                            }
                            let mut nd = N::new(Kind::Bare, i, end);
                            nd.c = 1;
                            out.push(nd);
                            i = end;
                            ts = i;
                            let j = next_stop!(i);
                            i = trig.stop(t, i, j);
                            continue;
                        }
                    }
                    i += 1;
                }
                b':' if al => {
                    if brackets.is_empty() {
                        if let Some((a, end)) = autolink::url(t, i, ts) {
                            if a > ts {
                                out.push(N::new(Kind::Text, ts, a));
                            }
                            out.push(N::new(Kind::Bare, a, end));
                            i = end;
                            ts = i;
                            let j = next_stop!(i);
                            i = trig.stop(t, i, j);
                            continue;
                        }
                    }
                    i += 1;
                }
                _ => i += 1, // stray '\', '!', '<': literal text
            }
            let j = next_stop!(i);
            i = if al { trig.stop(t, i, j) } else { j };
        }
        if n > ts {
            out.push(N::new(Kind::Text, ts, n));
        }
        self.bracketbuf = brackets;
        self.text_clean = !esc;
        saw_emph
    }

    pub(super) fn lt_handler(
        &mut self,
        t: &[u8],
        i: usize,
        gt: &mut usize,
        c3: &mut html::Cursor3,
        cmt: &mut usize,
        pi: &mut usize,
    ) -> Option<(N, usize)> {
        if let Some(next) = self.autolink_bounds(t, i, *gt) {
            return Some((N::new(Kind::Autolink, i + 1, next - 1), next));
        }
        if let Some(next) = html::inline_raw_bounds(t, i, c3, gt, cmt, pi) {
            return Some((N::new(Kind::Html, i, next), next));
        }
        None
    }

    /// autolink `<https://...>` or `<foo@bar.baz>`; returns index past `>`.
    /// `gt` is the cursor for the first terminator (byte <= 0x20 or '>')
    /// at or after i: the scan cannot stop anywhere else, so it is skipped
    pub(super) fn autolink_bounds(&self, t: &[u8], i: usize, gt: usize) -> Option<usize> {
        let j = if gt > i { gt } else { simd_find_stop(t, i + 1, b'>') };
        if j >= t.len() || t[j] != b'>' {
            return None;
        }
        // neither autolink form may contain a `<` (the stop scan above already
        // broke on whitespace and control bytes), so the next `<` ends this
        // candidate. asking for it first keeps a `<` flood linear: consecutive
        // ones cover disjoint bytes, where the content checks below would
        // re-examine the whole rest of the span per `<`
        if simd_find(t, i + 1, LT) < j {
            return None;
        }
        let inner = &t[i + 1..j];
        if inner.is_empty() {
            return None;
        }
        // URI autolinks may contain backslashes and quotes (they end up
        // percent-encoded in the href)
        if has_uri_scheme(inner) {
            return Some(j + 1);
        }
        is_email(inner).then_some(j + 1)
    }

}

/// the spec's email address: a local part of the listed characters, then labels of up to 63 letters,
/// digits and inner hyphens with a dot between them
fn is_email(s: &[u8]) -> bool {
    let Some(at) = s.iter().position(|&b| b == b'@') else { return false };
    let local = |b: &u8| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(b);
    let label = |l: &[u8]| {
        matches!(l, [a, .., b] if a.is_ascii_alphanumeric() && b.is_ascii_alphanumeric()) && l.len() <= 63
            || matches!(l, [a] if a.is_ascii_alphanumeric())
    };
    at > 0
        && s[..at].iter().all(local)
        && s[at + 1..].split(|&b| b == b'.').all(|l| label(l) && l.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// end of t[from..to] with trailing spaces and tabs removed (cmark trims
/// either before a line break; only spaces can make it a hard break)
pub(super) fn trim_spaces(t: &[u8], from: usize, to: usize) -> usize {
    let mut k = to;
    while k > from && matches!(t[k - 1], b' ' | b'\t') {
        k -= 1;
    }
    k
}

/// cmark's limit on the backtick run that opens a code span; a longer one is text
const MAX_TICKS: usize = 1000;

/// where the last backtick run of each length starts, filled in by the first search that finds no
/// closer: from then on an opener without one is known at once, however many lengths there are
#[derive(Default)]
pub(super) struct Ticks {
    last: Vec<u32>,
}

/// code span at t[i]: returns (closing-run start, index past it) or None.
/// scans only move forward and always start at the end of a backtick run, so the runs after the
/// first opener that failed are the only ones a later opener can close with
pub(super) fn code_span(t: &[u8], i: usize, ticks: &mut Ticks) -> Option<(usize, usize)> {
    let k = run_len(t, i, b'`');
    if k > MAX_TICKS || (!ticks.last.is_empty() && ticks.last[k] as usize <= i) {
        return None;
    }
    let mut j = i + k;
    loop {
        j = simd_find(t, j, [b'`'; 1]);
        if j >= t.len() {
            break;
        }
        let r = run_len(t, j, b'`');
        if r == k {
            return Some((j, j + k));
        }
        j += r;
    }
    ticks.last.resize(MAX_TICKS + 1, 0);
    j = i + k;
    loop {
        j = simd_find(t, j, [b'`'; 1]);
        if j >= t.len() {
            return None;
        }
        let r = run_len(t, j, b'`');
        if r <= MAX_TICKS {
            ticks.last[r] = j as u32;
        }
        j += r;
    }
}

/// content bounds of the code span `i..close` with space stripping
pub(super) fn code_bounds(t: &[u8], i: usize, close: usize) -> (usize, usize) {
    let k = run_len(t, i, b'`');
    let mut cs = i + k;
    let mut ce = close;
    let sp = |b: u8| b == b' ' || b == b'\n';
    if ce - cs >= 2 && sp(t[cs]) && sp(t[ce - 1]) && !t[cs..ce].iter().all(|&b| sp(b)) {
        cs += 1;
        ce -= 1;
    }
    (cs, ce)
}

pub(super) fn match_bracket(t: &[u8], i: usize, open: u8, close: u8, limit: usize) -> Option<usize> {
    let end = (i + limit).min(t.len());
    // fast path: the common case has no nesting, no escapes and no other
    // bracket type between - the first `close` byte found is the match
    let j = simd_find(t, i, [close; 1]);
    if j < end
        && !t[i + 1..j].contains(&open)
        && !t[i + 1..j].contains(&b'\\')
        && (j == 0 || t[j - 1] != b'\\')
    {
        return Some(j);
    }
    let mut depth = 0usize;
    let mut j = i;
    while j < end {
        match t[j] {
            b'\\' if j + 1 < t.len() => j += 2,
            b if b == open => {
                depth += 1;
                j += 1;
            }
            b if b == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
                j += 1;
            }
            _ => j += 1,
        }
    }
    None
}

pub(super) fn run_len(t: &[u8], i: usize, b: u8) -> usize {
    let mut j = i;
    while j < t.len() && t[j] == b {
        j += 1;
    }
    j - i
}
