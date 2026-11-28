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
pub(crate) struct Trig {
    init: bool,
    ww: usize,
    cs: usize,
}

fn find_www(t: &[u8], from: usize) -> usize {
    let mut p = from + 3;
    while p < t.len() {
        let h = simd_find(t, p, *b".");
        if h >= t.len() {
            break;
        }
        if h >= 3 && h - 3 >= from && &t[h - 3..h] == b"www" {
            return h - 3;
        }
        p = h + 1;
    }
    t.len()
}

fn find_colon(t: &[u8], from: usize) -> usize {
    let mut p = from;
    while p < t.len() {
        let h = simd_find(t, p, *b":");
        if h >= t.len() {
            break;
        }
        if t.get(h + 1) == Some(&b'/') && t.get(h + 2) == Some(&b'/') {
            return h;
        }
        p = h + 1;
    }
    t.len()
}

impl Trig {
    pub(crate) fn new() -> Trig {
        Trig { init: false, ww: 0, cs: 0 }
    }

    /// the first stop at or after `i`: `j` is the scanner's own next stop
    pub(crate) fn stop(&mut self, t: &[u8], i: usize, j: usize) -> usize {
        if !self.init {
            self.init = true;
            self.ww = find_www(t, i);
            self.cs = find_colon(t, i);
        }
        if self.ww < i {
            self.ww = find_www(t, i);
        }
        if self.cs < i {
            self.cs = find_colon(t, i);
        }
        j.min(self.ww).min(self.cs)
    }
}

/// could this text hold an extended autolink at all? a cheap look, so that
/// plain text keeps its escape-only fast path
pub(crate) fn maybe(t: &[u8]) -> bool {
    simd_find(t, 0, *b"@") < t.len() || find_colon(t, 0) < t.len() || find_www(t, 0) < t.len()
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
