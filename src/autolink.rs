//! GFM extended autolinks: `www.` and `http://`, `https://`, `ftp://` links.
//!
//! the matching follows cmark-gfm's autolink extension byte for byte,
//! quirks included, because the output is checked against it. a candidate is
//! tried where the inline scanner meets it, on the raw source, never inside an
//! open bracket; what it takes is raw too: entities stay as written and a
//! backslash stays in the url.

use crate::inline::{c_punct, char_after, simd_find};

#[inline]
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

/// can the character at `t[i]` be part of a host name: no whitespace, no
/// punctuation. a continuation byte decodes to nothing, which ends a domain
/// early exactly as it does in cmark-gfm (its loop walks bytes)
fn hostchar_at(t: &[u8], i: usize) -> bool {
    match char_after(t, i) {
        Some(c) => !c.is_whitespace() && !c_punct(Some(c)),
        None => false,
    }
}

/// how much of `d` can be a domain, 0 if it cannot. `d` starts at the
/// candidate and runs to the end of the inline text. `allow_short` takes a
/// domain without a dot (after a scheme)
fn check_domain(d: &[u8], allow_short: bool) -> usize {
    let size = d.len();
    let (mut np, mut u1, mut u2) = (0usize, 0usize, 0usize);
    let mut i = 1;
    while i + 1 < size {
        if d[i] == b'\\' && i + 2 < size {
            i += 1;
        }
        if d[i] == b'_' {
            u2 += 1;
        } else if d[i] == b'.' {
            u1 = u2;
            u2 = 0;
            np += 1;
        } else if !hostchar_at(d, i) && d[i] != b'-' {
            break;
        }
        i += 1;
    }
    // an underscore in one of the last two segments is no host name; a very
    // long url is accepted anyway so that this stays linear
    if (u1 > 0 || u2 > 0) && np <= 10 {
        return 0;
    }
    if allow_short || np > 0 {
        i
    } else {
        0
    }
}

/// trim the end of a candidate: stop at `<`, drop trailing punctuation, an
/// unbalanced `)` and a trailing entity-like `&name;`
pub(crate) fn delim(d: &[u8], mut le: usize) -> usize {
    let (mut opening, mut closing) = (0usize, 0usize);
    for (i, &c) in d[..le].iter().enumerate() {
        match c {
            b'<' => {
                le = i;
                break;
            }
            b'(' => opening += 1,
            b')' => closing += 1,
            _ => {}
        }
    }
    while le > 0 {
        match d[le - 1] {
            b')' => {
                if closing <= opening {
                    return le;
                }
                closing -= 1;
                le -= 1;
            }
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"' => le -= 1,
            b';' => {
                if le < 2 {
                    le -= 1;
                } else {
                    let mut ne = le - 2;
                    while ne > 0 && d[ne].is_ascii_alphabetic() {
                        ne -= 1;
                    }
                    if ne < le - 2 && d[ne] == b'&' {
                        le = ne;
                    } else {
                        le -= 1;
                    }
                }
            }
            _ => return le,
        }
    }
    le
}

/// a `www.` link starting at `t[i]`: where it ends
pub(crate) fn www(t: &[u8], i: usize) -> Option<usize> {
    if i > 0 && !(matches!(t[i - 1], b'*' | b'_' | b'~' | b'(') || is_space(t[i - 1])) {
        return None;
    }
    let d = &t[i..];
    if d.len() < 4 || &d[..4] != b"www." {
        return None;
    }
    let mut le = check_domain(d, false);
    if le == 0 {
        return None;
    }
    while le < d.len() && !is_space(d[le]) && d[le] != b'<' {
        le += 1;
    }
    let le = delim(d, le);
    (le > 0).then_some(i + le)
}

/// a `http://`, `https://` or `ftp://` link whose `:` is at `t[i]`: where it
/// starts (the scheme's letters sit before the colon, not before `ts`) and ends
pub(crate) fn url(t: &[u8], i: usize, ts: usize) -> Option<(usize, usize)> {
    let d = &t[i..];
    if d.len() < 4 || d[1] != b'/' || d[2] != b'/' {
        return None;
    }
    let mut rw = 0;
    while rw < i - ts && t[i - rw - 1].is_ascii_alphabetic() {
        rw += 1;
    }
    let s = &t[i - rw..];
    let safe = [&b"http://"[..], b"https://", b"ftp://"].iter().any(|p| {
        s.len() > p.len() && s[..p.len()].eq_ignore_ascii_case(p) && hostchar_at(t, i - rw + p.len())
    });
    if !safe {
        return None;
    }
    let dl = check_domain(&d[3..], true);
    if dl == 0 {
        return None;
    }
    let mut le = 3 + dl;
    while le < d.len() && !is_space(d[le]) && d[le] != b'<' {
        le += 1;
    }
    let le = delim(d, le);
    (le > 0).then_some((i - rw, i + le))
}

/// where the scanner has to stop for a possible link: the next `www.` and the
/// next `://`. both are found lazily and only move forward, so a document pays
/// for one pass over the text in all
#[derive(Clone, Copy)]
pub(crate) struct Trig {
    ww: usize,
    cs: usize,
    /// the text has an `@` in it, or an `&` that may spell one as an entity
    pub(crate) at: bool,
}

/// the first place at or after `from` where the N bytes of `pat` occur in a
/// row, or `t.len()`. sixteen starting positions at a time: one compare per
/// pattern byte, shifted, and the results anded
#[cfg(target_arch = "x86_64")]
fn find_pat<const N: usize>(t: &[u8], from: usize, pat: [u8; N]) -> usize {
    use std::arch::x86_64::*;
    let n = t.len();
    let mut i = from;
    // SAFETY: SSE2 is part of the x86_64 baseline, and every load stays inside
    // `t`: the last byte read is at i + 15 + N - 1, which the loop bound keeps
    // below n
    unsafe {
        while i + 16 + N - 1 <= n {
            let p = t.as_ptr().add(i);
            let mut m = _mm_cmpeq_epi8(_mm_loadu_si128(p as *const __m128i), _mm_set1_epi8(pat[0] as i8));
            let mut k = 1;
            while k < N {
                let v = _mm_loadu_si128(p.add(k) as *const __m128i);
                m = _mm_and_si128(m, _mm_cmpeq_epi8(v, _mm_set1_epi8(pat[k] as i8)));
                k += 1;
            }
            let bits = _mm_movemask_epi8(m) as u32;
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
            i += 16;
        }
    }
    while i + N <= n {
        if t[i..i + N] == pat {
            return i;
        }
        i += 1;
    }
    n
}

#[cfg(not(target_arch = "x86_64"))]
fn find_pat<const N: usize>(t: &[u8], from: usize, pat: [u8; N]) -> usize {
    let mut i = from;
    while i + N <= t.len() {
        if t[i..i + N] == pat {
            return i;
        }
        i += 1;
    }
    t.len()
}

fn find_www(t: &[u8], from: usize) -> usize {
    find_pat(t, from, *b"www.")
}

fn find_colon(t: &[u8], from: usize) -> usize {
    find_pat(t, from, *b"://")
}

/// the first `www.` and the first `://` at or after `from`, in one sweep over
/// the text (`t.len()` for one that is not there). sixteen positions at a
/// time with two-byte filters, the rare hit checked in full
#[cfg(target_arch = "x86_64")]
fn find_all(t: &[u8], from: usize) -> (usize, usize, usize) {
    use std::arch::x86_64::*;
    let n = t.len();
    let (mut ww, mut cs, mut at) = (n, n, n);
    let mut i = from;
    // SAFETY: SSE2 is part of the x86_64 baseline, and the loop bound keeps the
    // last byte read, i + 15 + 3, inside `t`
    unsafe {
        let (w, dot, colon, slash, atsign, amp) = (
            _mm_set1_epi8(b'w' as i8),
            _mm_set1_epi8(b'.' as i8),
            _mm_set1_epi8(b':' as i8),
            _mm_set1_epi8(b'/' as i8),
            _mm_set1_epi8(b'@' as i8),
            _mm_set1_epi8(b'&' as i8),
        );
        while i + 19 <= n && (ww == n || cs == n || at == n) {
            let p = t.as_ptr().add(i);
            let v0 = _mm_loadu_si128(p as *const __m128i);
            let v1 = _mm_loadu_si128(p.add(1) as *const __m128i);
            let v3 = _mm_loadu_si128(p.add(3) as *const __m128i);
            let mut mw = _mm_movemask_epi8(_mm_and_si128(_mm_cmpeq_epi8(v0, w), _mm_cmpeq_epi8(v3, dot))) as u32;
            let mut mc = _mm_movemask_epi8(_mm_and_si128(_mm_cmpeq_epi8(v0, colon), _mm_cmpeq_epi8(v1, slash))) as u32;
            while mw != 0 && ww == n {
                let q = i + mw.trailing_zeros() as usize;
                if &t[q..q + 4] == b"www." {
                    ww = q;
                }
                mw &= mw - 1;
            }
            while mc != 0 && cs == n {
                let q = i + mc.trailing_zeros() as usize;
                if t[q + 2] == b'/' {
                    cs = q;
                }
                mc &= mc - 1;
            }
            if at == n {
                let ma = _mm_movemask_epi8(_mm_or_si128(_mm_cmpeq_epi8(v0, atsign), _mm_cmpeq_epi8(v0, amp))) as u32;
                if ma != 0 {
                    at = i + ma.trailing_zeros() as usize;
                }
            }
            i += 16;
        }
    }
    if ww == n {
        ww = find_pat(t, i, *b"www.");
    }
    if cs == n {
        cs = find_pat(t, i, *b"://");
    }
    if at == n {
        at = simd_find(t, i.min(n), *b"@&");
    }
    (ww, cs, at)
}

#[cfg(not(target_arch = "x86_64"))]
fn find_all(t: &[u8], from: usize) -> (usize, usize, usize) {
    (find_www(t, from), find_colon(t, from), simd_find(t, from.min(t.len()), *b"@&"))
}

impl Trig {
    /// for a build without autolinks: never stops anywhere
    pub(crate) fn none() -> Trig {
        Trig { ww: usize::MAX, cs: usize::MAX, at: false }
    }

    /// one sweep over the text for all three triggers
    pub(crate) fn scan(t: &[u8]) -> Trig {
        let (ww, cs, at) = find_all(t, 0);
        Trig { ww, cs, at: at < t.len() }
    }

    /// could the text of length `n` hold an extended autolink at all? plain
    /// text that cannot keeps its escape-only fast path
    pub(crate) fn any(&self, n: usize) -> bool {
        self.at || self.ww < n || self.cs < n
    }

    /// the first stop at or after `i`: `j` is the scanner's own next stop
    pub(crate) fn stop(&mut self, t: &[u8], i: usize, j: usize) -> usize {
        if self.ww < i {
            self.ww = find_www(t, i);
        }
        if self.cs < i {
            self.cs = find_colon(t, i);
        }
        j.min(self.ww).min(self.cs)
    }
}

/// does `d[at..]` hold `proto` ending `rewind` bytes before `at_sign`, with no
/// letter or digit in front of it (or nothing at all in front)?
fn protocol_at(d: &[u8], at_sign: usize, rewind: usize, max_rewind: usize, proto: &[u8]) -> bool {
    let len = proto.len();
    if len > max_rewind - rewind {
        return false;
    }
    let s = at_sign - rewind - len;
    if &d[s..s + len] != proto {
        return false;
    }
    if len == max_rewind - rewind {
        return true;
    }
    !d[s - 1].is_ascii_alphanumeric()
}

/// the email links in `d`, a run of text as it will be written (so `&amp;` is
/// as it appears in the output): `(start, end, add mailto:)` triples. this is
/// cmark-gfm's text postprocessing, one scan to the next `@` at a time
pub(crate) fn emails(d: &[u8], found: &mut Vec<(usize, usize, bool)>) {
    let mut start = 0usize;
    let mut remaining = d.len();
    let mut offset = 0usize;
    'outer: loop {
        if offset >= remaining {
            break;
        }
        let from = start + offset;
        let at = simd_find(&d[..start + remaining], from, *b"@");
        if at >= start + remaining {
            break;
        }
        let mut max_rewind = at - from;
        let mut np = 0usize;
        let mut auto_mailto = true;
        let mut is_xmpp = false;
        let (rewind, link_end) = 'found: loop {
            let base = start + offset;
            let mut rewind = 0;
            while rewind < max_rewind {
                let c = d[base + max_rewind - rewind - 1];
                if c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-' | b'_') {
                    rewind += 1;
                    continue;
                }
                if c == b':' {
                    let a = base + max_rewind;
                    if protocol_at(d, a, rewind, max_rewind, b"mailto:") {
                        auto_mailto = false;
                        rewind += 1;
                        continue;
                    }
                    if protocol_at(d, a, rewind, max_rewind, b"xmpp:") {
                        auto_mailto = false;
                        is_xmpp = true;
                        rewind += 1;
                        continue;
                    }
                }
                break;
            }
            if rewind == 0 {
                offset += max_rewind + 1;
                continue 'outer;
            }
            let bound = remaining - offset - max_rewind;
            let mut le = 1;
            while le < bound {
                let c = d[base + max_rewind + le];
                if c.is_ascii_alphanumeric() {
                    le += 1;
                    continue;
                }
                if c == b'@' {
                    // another '@': go back and try again from here
                    offset += max_rewind + 1;
                    max_rewind = le - 1;
                    continue 'found;
                } else if c == b'.' && le < bound - 1 && d[base + max_rewind + le + 1].is_ascii_alphanumeric() {
                    np += 1;
                } else if c == b'/' && is_xmpp {
                } else if c != b'-' && c != b'_' {
                    break;
                }
                le += 1;
            }
            break (rewind, le);
        };
        let base = start + offset;
        let last = d[base + max_rewind + link_end - 1];
        if link_end < 2 || np == 0 || (!last.is_ascii_alphabetic() && last != b'.') {
            offset += max_rewind + link_end;
            continue;
        }
        let link_end = delim(&d[base + max_rewind..], link_end);
        if link_end == 0 {
            offset += max_rewind + 1;
            continue;
        }
        found.push((base + max_rewind - rewind, base + max_rewind + link_end, auto_mailto));
        start += offset + max_rewind + link_end;
        remaining -= offset + max_rewind + link_end;
        offset = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::{find_all, find_pat};

    // the sixteen-wide search against the obvious loop, at every length and
    // offset around the block edges, with the pattern planted at every position
    fn check<const N: usize>(pat: [u8; N]) {
        for len in 0..70usize {
            for at in 0..=len.saturating_sub(pat.len()) {
                let mut t = vec![b'x'; len];
                if len >= pat.len() {
                    t[at..at + pat.len()].copy_from_slice(&pat);
                }
                for from in 0..=len {
                    let want = (from..len.saturating_sub(pat.len() - 1)).find(|&i| t[i..i + pat.len()] == pat).unwrap_or(len);
                    assert_eq!(find_pat(&t, from, pat), want, "len {len} at {at} from {from}");
                }
            }
        }
    }

    #[test]
    fn find_pat_matches_the_byte_loop_at_every_boundary() {
        check(*b"www.");
        check(*b"://");
    }

    // the fused sweep against the single searches, with `www.`, `://` and an `@`
    // planted at the positions around the sixteen-byte block edges and the end of
    // the text. every position at every length is far too slow to run beside the
    // timing guards, and the block structure is what the edges exercise
    fn edge(p: usize, len: usize) -> bool {
        p % 16 < 4 || p % 16 > 12 || p + 6 >= len
    }

    #[test]
    fn find_all_matches_the_single_searches_at_every_boundary() {
        for len in 0..80usize {
            for a in (0..=len).filter(|&p| edge(p, len)) {
                for b in (0..=len).filter(|&p| edge(p, len)) {
                    let mut t = vec![b'x'; len];
                    if a + 4 <= len {
                        t[a..a + 4].copy_from_slice(b"www.");
                    }
                    if b + 3 <= len && (b + 3 <= a || b >= a + 4) {
                        t[b..b + 3].copy_from_slice(b"://");
                    }
                    let c = (a + b) % (len + 1);
                    if c < len && t[c] == b'x' && (a + b) % 3 != 0 {
                        t[c] = if c % 2 == 0 { b'@' } else { b'&' };
                    }
                    for from in (0..=len).filter(|&p| edge(p, len)) {
                        let at = (from..len).find(|&i| t[i] == b'@' || t[i] == b'&').unwrap_or(len);
                        let want = (find_pat(&t, from, *b"www."), find_pat(&t, from, *b"://"), at);
                        assert_eq!(find_all(&t, from), want, "len {len} a {a} b {b} from {from}");
                    }
                }
            }
        }
    }

    #[test]
    fn find_pat_sees_the_first_of_two_and_partial_matches() {
        let t = b"wwww.a www.b ://x :/ :// ww.";
        assert_eq!(find_pat(t, 0, *b"www."), 1);
        assert_eq!(find_pat(t, 2, *b"www."), 7);
        assert_eq!(find_pat(t, 0, *b"://"), 13);
        assert_eq!(find_pat(t, 14, *b"://"), 21);
    }
}
