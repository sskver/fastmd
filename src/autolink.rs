//! GFM extended autolinks: `www.` and `http://`, `https://`, `ftp://` links.
//!
//! the matching follows cmark-gfm's autolink extension byte for byte,
//! quirks included, because the output is checked against it. a candidate is
//! tried where the inline scanner meets it, on the raw source, never inside an
//! open bracket; what it takes is raw too: entities stay as written and a
//! backslash stays in the url.

use crate::inline::{char_after, is_ascii_punct, simd_find};

#[inline]
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r')
}

/// the Unicode punctuation classes Pc, Pd, Pe, Pf, Pi, Po and Ps beyond ASCII, as inclusive
/// ranges, exactly the table cmark-gfm 0.29 uses (it has no symbols in it: an emoji is
/// no punctuation there, unlike in the CommonMark 0.31 flanking rules)
const PUNCT: [(u32, u32); 180] = [
    (161, 161), (167, 167), (171, 171), (182, 182), (183, 183), (187, 187), (191, 191),
    (894, 894), (903, 903), (1370, 1375), (1417, 1417), (1418, 1418), (1470, 1470), (1472, 1472),
    (1475, 1475), (1478, 1478), (1523, 1523), (1524, 1524), (1545, 1545), (1546, 1546),
    (1548, 1548), (1549, 1549), (1563, 1563), (1566, 1566), (1567, 1567), (1642, 1645),
    (1748, 1748), (1792, 1805), (2039, 2041), (2096, 2110), (2142, 2142), (2404, 2404),
    (2405, 2405), (2416, 2416), (2800, 2800), (3572, 3572), (3663, 3663), (3674, 3674),
    (3675, 3675), (3844, 3858), (3860, 3860), (3898, 3901), (3973, 3973), (4048, 4052),
    (4057, 4057), (4058, 4058), (4170, 4175), (4347, 4347), (4960, 4968), (5120, 5120),
    (5741, 5741), (5742, 5742), (5787, 5787), (5788, 5788), (5867, 5869), (5941, 5941),
    (5942, 5942), (6100, 6102), (6104, 6106), (6144, 6154), (6468, 6468), (6469, 6469),
    (6686, 6686), (6687, 6687), (6816, 6822), (6824, 6829), (7002, 7008), (7164, 7167),
    (7227, 7231), (7294, 7294), (7295, 7295), (7360, 7367), (7379, 7379), (8208, 8231),
    (8240, 8259), (8261, 8273), (8275, 8286), (8317, 8317), (8318, 8318), (8333, 8333),
    (8334, 8334), (8968, 8971), (9001, 9001), (9002, 9002), (10088, 10101), (10181, 10181),
    (10182, 10182), (10214, 10223), (10627, 10648), (10712, 10715), (10748, 10748),
    (10749, 10749), (11513, 11516), (11518, 11518), (11519, 11519), (11632, 11632),
    (11776, 11822), (11824, 11842), (12289, 12291), (12296, 12305), (12308, 12319),
    (12336, 12336), (12349, 12349), (12448, 12448), (12539, 12539), (42238, 42238),
    (42239, 42239), (42509, 42511), (42611, 42611), (42622, 42622), (42738, 42743),
    (43124, 43127), (43214, 43214), (43215, 43215), (43256, 43258), (43310, 43310),
    (43311, 43311), (43359, 43359), (43457, 43469), (43486, 43486), (43487, 43487),
    (43612, 43615), (43742, 43742), (43743, 43743), (43760, 43760), (43761, 43761),
    (44011, 44011), (64830, 64830), (64831, 64831), (65040, 65049), (65072, 65106),
    (65108, 65121), (65123, 65123), (65128, 65128), (65130, 65130), (65131, 65131),
    (65281, 65283), (65285, 65290), (65292, 65295), (65306, 65306), (65307, 65307),
    (65311, 65311), (65312, 65312), (65339, 65341), (65343, 65343), (65371, 65371),
    (65373, 65373), (65375, 65381), (65792, 65794), (66463, 66463), (66512, 66512),
    (66927, 66927), (67671, 67671), (67871, 67871), (67903, 67903), (68176, 68184),
    (68223, 68223), (68336, 68342), (68409, 68415), (68505, 68508), (69703, 69709),
    (69819, 69819), (69820, 69820), (69822, 69825), (69952, 69955), (70004, 70004),
    (70005, 70005), (70085, 70088), (70093, 70093), (70200, 70205), (70854, 70854),
    (71105, 71113), (71233, 71235), (74864, 74868), (92782, 92782), (92783, 92783),
    (92917, 92917), (92983, 92987), (92996, 92996), (113823, 113823),
];

/// cmark-gfm's whitespace: the Zs class plus tab, line feed, form feed and carriage return
/// (not the vertical tab, and not the other Unicode line separators)
pub(crate) fn is_space_cp(c: u32) -> bool {
    matches!(c, 9 | 10 | 12 | 13 | 32 | 160 | 5760 | 8239 | 8287 | 12288) || (8192..=8202).contains(&c)
}

pub(crate) fn is_punct_cp(c: u32) -> bool {
    if c < 128 {
        return is_ascii_punct(c as u8);
    }
    PUNCT
        .binary_search_by(|&(lo, hi)| {
            if c < lo {
                std::cmp::Ordering::Greater
            } else if c > hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// can the character at `t[i]` be part of a host name: no whitespace, no
/// punctuation (a symbol or an emoji is fine). a continuation byte decodes to
/// nothing, which ends a domain early exactly as it does in cmark-gfm (its
/// loop walks bytes)
fn hostchar_at(t: &[u8], i: usize) -> bool {
    match char_after(t, i) {
        Some(c) => !is_space_cp(c as u32) && !is_punct_cp(c as u32),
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

/// the autolink state a converter carries between inline spans
pub(crate) struct State {
    /// where the scanner has to stop for a possible extended autolink
    pub(crate) trig: Trig,
    /// the inline text being written has an `@` in it, or an `&` that may spell
    /// one as an entity, so it may hold an email
    pub(crate) has_at: bool,
    /// inside the children of a link being written
    pub(crate) in_link: u32,
}

impl State {
    pub(crate) fn new() -> State {
        State { trig: Trig::none(), has_at: false, in_link: 0 }
    }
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
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
fn find_pat<const N: usize>(t: &[u8], from: usize, pat: [u8; N]) -> usize {
    use crate::inline::sse::*;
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

#[cfg(not(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128"))))]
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
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
fn find_all_sse2(t: &[u8], from: usize) -> (usize, usize, usize) {
    use crate::inline::sse::*;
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
            // quiet stretches (almost all prose) are skipped 32 bytes at a
            // time on one combined test; a possible hit falls through to the
            // exact per-block code below
            if i + 35 <= n {
                let cand = |q: usize| {
                    let p = t.as_ptr().add(q);
                    let v0 = _mm_loadu_si128(p as *const __m128i);
                    let a = _mm_and_si128(
                        _mm_cmpeq_epi8(v0, w),
                        _mm_cmpeq_epi8(_mm_loadu_si128(p.add(3) as *const __m128i), dot),
                    );
                    let b = _mm_and_si128(
                        _mm_cmpeq_epi8(v0, colon),
                        _mm_cmpeq_epi8(_mm_loadu_si128(p.add(1) as *const __m128i), slash),
                    );
                    _mm_or_si128(_mm_or_si128(a, b), _mm_or_si128(_mm_cmpeq_epi8(v0, atsign), _mm_cmpeq_epi8(v0, amp)))
                };
                if _mm_movemask_epi8(_mm_or_si128(cand(i), cand(i + 16))) == 0 {
                    i += 32;
                    continue;
                }
            }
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
    // the last few bytes, all three triggers in one pass
    let mut q = i.min(n);
    while q < n && (ww == n || cs == n || at == n) {
        match t[q] {
            b'w' if ww == n && t[q..].starts_with(b"www.") => ww = q,
            b':' if cs == n && t[q..].starts_with(b"://") => cs = q,
            b'@' | b'&' if at == n => at = q,
            _ => {}
        }
        q += 1;
    }
    (ww, cs, at)
}

/// the same sweep with 32 positions per step (AVX2, found at run time), for
/// text of at least 35 bytes from `from`.
///
/// a block is first tested with a filter that is only a few instructions: a
/// `:`, an `@` or an `&` at one of its 32 positions, or a `ww` at one of the
/// pairs that start at an odd offset (every `www.` has a `ww` that starts at
/// each parity, so the pair test sees it from the block that holds its first
/// byte). two blocks at a time are skipped when both are quiet, which is
/// nearly all prose. a block that is not quiet goes through the exact test.
/// the end of the text is a last block laid back over the one before it, so
/// there is no byte-at-a-time tail: a match found twice is the same match
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn find_all_avx2(t: &[u8], from: usize) -> (usize, usize, usize) {
    use std::arch::x86_64::*;
    let n = t.len();
    debug_assert!(from + 35 <= n);
    let (mut ww, mut cs, mut at) = (n, n, n);
    let w = _mm256_set1_epi8(b'w' as i8);
    let dot = _mm256_set1_epi8(b'.' as i8);
    let colon = _mm256_set1_epi8(b':' as i8);
    let slash = _mm256_set1_epi8(b'/' as i8);
    let atsign = _mm256_set1_epi8(b'@' as i8);
    let amp = _mm256_set1_epi8(b'&' as i8);
    let pair = _mm256_set1_epi16(0x7777);
    // a block starts at most here: its widest load ends at b + 3 + 32 <= n
    let last = n - 35;
    // SAFETY (all loads): a block at b <= last reads bytes b..b + 35 <= n
    let quiet = |b: usize| {
        let p = t.as_ptr().add(b);
        let v0 = _mm256_loadu_si256(p as *const __m256i);
        let v1 = _mm256_loadu_si256(p.add(1) as *const __m256i);
        _mm256_or_si256(
            _mm256_cmpeq_epi16(v1, pair),
            _mm256_or_si256(
                _mm256_cmpeq_epi8(v0, colon),
                _mm256_or_si256(_mm256_cmpeq_epi8(v0, atsign), _mm256_cmpeq_epi8(v0, amp)),
            ),
        )
    };
    // the exact test of the 32 match starts b..b + 31
    macro_rules! exact {
        ($b:expr) => {{
            let b: usize = $b;
            let p = t.as_ptr().add(b);
            let v0 = _mm256_loadu_si256(p as *const __m256i);
            let v1 = _mm256_loadu_si256(p.add(1) as *const __m256i);
            let v3 = _mm256_loadu_si256(p.add(3) as *const __m256i);
            let mut mw =
                _mm256_movemask_epi8(_mm256_and_si256(_mm256_cmpeq_epi8(v0, w), _mm256_cmpeq_epi8(v3, dot))) as u32;
            let mut mc =
                _mm256_movemask_epi8(_mm256_and_si256(_mm256_cmpeq_epi8(v0, colon), _mm256_cmpeq_epi8(v1, slash)))
                    as u32;
            while mw != 0 && ww == n {
                let q = b + mw.trailing_zeros() as usize;
                if &t[q..q + 4] == b"www." {
                    ww = q;
                }
                mw &= mw - 1;
            }
            while mc != 0 && cs == n {
                let q = b + mc.trailing_zeros() as usize;
                if t[q + 2] == b'/' {
                    cs = q;
                }
                mc &= mc - 1;
            }
            if at == n {
                let ma = _mm256_movemask_epi8(_mm256_or_si256(
                    _mm256_cmpeq_epi8(v0, atsign),
                    _mm256_cmpeq_epi8(v0, amp),
                )) as u32;
                if ma != 0 {
                    at = b + ma.trailing_zeros() as usize;
                }
            }
        }};
    }
    let mut b = from;
    loop {
        // quiet stretches, two blocks a step, until one of the two is not
        let mut hit = false;
        while b + 32 <= last {
            let (qa, qb) = (quiet(b), quiet(b + 32));
            let both = _mm256_or_si256(qa, qb);
            if _mm256_testz_si256(both, both) == 0 {
                if _mm256_testz_si256(qa, qa) == 0 {
                    exact!(b);
                }
                if _mm256_testz_si256(qb, qb) == 0 {
                    exact!(b + 32);
                }
                hit = true;
                b += 64;
                break;
            }
            b += 64;
        }
        if hit {
            if ww == n || cs == n || at == n {
                continue;
            }
            break;
        }
        // fewer than two blocks left: the last blocks, the final one laid back
        // over the one before it
        let b = b.min(last);
        exact!(b);
        if b < last {
            exact!(last);
        }
        break;
    }
    // the blocks stop at match starts n - 4; `://` can start at n - 3 and an
    // `@` or `&` as late as n - 1
    if cs == n && t[n - 3..] == *b"://" {
        cs = n - 3;
    }
    if at == n {
        if let Some(k) = t[n - 3..].iter().position(|&c| c == b'@' || c == b'&') {
            at = n - 3 + k;
        }
    }
    (ww, cs, at)
}

#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
fn find_all(t: &[u8], from: usize) -> (usize, usize, usize) {
    #[cfg(target_arch = "x86_64")]
    if from + 35 <= t.len() && std::is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 was just detected, and the length is checked above
        return unsafe { find_all_avx2(t, from) };
    }
    find_all_sse2(t, from)
}

#[cfg(not(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128"))))]
fn find_all(t: &[u8], from: usize) -> (usize, usize, usize) {
    (find_www(t, from), find_colon(t, from), simd_find(t, from.min(t.len()), *b"@&"))
}

impl Trig {
    /// for a build without autolinks: never stops anywhere
    pub(crate) fn none() -> Trig {
        Trig { ww: usize::MAX, cs: usize::MAX, at: false }
    }

    /// one sweep over the text for all three triggers, written field by field
    /// (moving the whole struct out of the sweep cost a store-forwarding stall
    /// per paragraph)
    pub(crate) fn sweep(&mut self, t: &[u8]) {
        let (ww, cs, at) = find_all(t, 0);
        self.ww = ww;
        self.cs = cs;
        self.at = at < t.len();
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
    #[cfg(target_arch = "x86_64")]
    use super::{find_all_avx2, find_all_sse2};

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
        for len in 0..150usize {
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
                        #[cfg(target_arch = "x86_64")]
                        assert_eq!(find_all_sse2(&t, from), want, "sse2 len {len} a {a} b {b} from {from}");
                        #[cfg(target_arch = "x86_64")]
                        if from + 35 <= len && is_x86_feature_detected!("avx2") {
                            // SAFETY: avx2 detected, length checked
                            assert_eq!(unsafe { find_all_avx2(&t, from) }, want, "avx2 len {len} a {a} b {b} from {from}");
                        }
                    }
                }
            }
        }
    }

    // random text against the plain definition: mostly filler, with the trigger
    // bytes and `www.` / `://` sprinkled in at a few densities, so quiet
    // stretches, hits at either parity and hits at the very end all occur
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn find_all_avx2_matches_a_plain_search_on_random_text() {
        if !is_x86_feature_detected!("avx2") {
            return;
        }
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for round in 0..6000usize {
            let len = 35 + (next() % 200) as usize;
            let density = [0u64, 1, 8, 40][round % 4];
            let mut t = vec![b'x'; len];
            for c in t.iter_mut() {
                if next() % 100 < density {
                    *c = b"w.:/@&. "[(next() % 8) as usize];
                }
            }
            for _ in 0..(next() % 3) {
                let pat: &[u8] = if next() % 2 == 0 { b"www." } else { b"://" };
                let at = (next() % (len - pat.len() + 1) as u64) as usize;
                t[at..at + pat.len()].copy_from_slice(pat);
            }
            let from = (next() % (len - 34) as u64) as usize;
            let at = (from..len).find(|&i| t[i] == b'@' || t[i] == b'&').unwrap_or(len);
            let want = (find_pat(&t, from, *b"www."), find_pat(&t, from, *b"://"), at);
            // SAFETY: avx2 detected, from + 35 <= len by construction
            assert_eq!(unsafe { find_all_avx2(&t, from) }, want, "{:?} from {from}", String::from_utf8_lossy(&t));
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
