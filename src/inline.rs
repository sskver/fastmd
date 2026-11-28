//! inline span parsing with the CommonMark delimiter-stack algorithm:
//! scan into a node list, resolve emphasis by matching openers/closers,
//! then emit straight into the output buffer.

use super::entities::try_entity;
use super::{autolink, html, refs, Converter, Esc};

const ESC_INLINE: Esc = Esc::Entities; // paragraph text: content again
const ESC_TITLE: Esc = Esc::Entities; // titles decode references too

/// Escape `&`, `<`, `>` and `"` (cmark escapes quotes in text
/// as well, so the result is safe in both text and attribute contexts).
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    escape_html_to(s.as_bytes(), &mut out, Esc::Raw);
    out
}

/// index of the first byte equal to any of `needles` at or after `from`,
/// or `s.len()`; SSE2 on x86_64 (baseline there, no runtime detection),
/// scalar elsewhere
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn simd_find<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    use std::arch::x86_64::*;
    debug_assert!(N > 0);
    let n = s.len();
    let mut i = from;
    // bitmap for the scalar tail loop below (constant-folded at literal sites)
    let (mut lo, mut hi) = (0u64, 0u64);
    {
        let mut k = 0;
        while k < N {
            let b = needles[k];
            if b < 64 {
                lo |= 1 << b;
            } else if b < 128 {
                hi |= 1 << (b - 64);
            }
            k += 1;
        }
    }
    unsafe {
        let vs: [__m128i; N] = std::array::from_fn(|k| _mm_set1_epi8(needles[k] as i8));
        // the OR of the per-needle compares as a balanced tree, so its depth is
        // log2(N) instead of N and two blocks can be in flight at once
        let classify = |ch: __m128i| -> __m128i {
            let mut acc: [__m128i; N] = std::array::from_fn(|k| _mm_cmpeq_epi8(ch, vs[k]));
            let mut w = N;
            while w > 1 {
                let mut j = 0;
                while j + 1 < w {
                    acc[j / 2] = _mm_or_si128(acc[j], acc[j + 1]);
                    j += 2;
                }
                if w % 2 == 1 {
                    acc[w / 2] = acc[w - 1];
                }
                w = w.div_ceil(2);
            }
            acc[0]
        };
        while i + 32 <= n {
            let c0 = _mm_loadu_si128(s.as_ptr().add(i) as *const __m128i);
            let c1 = _mm_loadu_si128(s.as_ptr().add(i + 16) as *const __m128i);
            let b0 = _mm_movemask_epi8(classify(c0)) as u32;
            let b1 = _mm_movemask_epi8(classify(c1)) as u32;
            let bits = b0 | (b1 << 16);
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
            i += 32;
        }
        while i + 16 <= n {
            let ch = _mm_loadu_si128(s.as_ptr().add(i) as *const __m128i);
            let bits = _mm_movemask_epi8(classify(ch)) as u32;
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
            i += 16;
        }
        // under 16 bytes left: one more load over the last 16 bytes of the
        // slice, the part already scanned masked off, instead of a byte loop.
        // slices under 16 bytes keep the byte loop below
        if i < n && n >= 16 {
            let base = n - 16;
            let ch = _mm_loadu_si128(s.as_ptr().add(base) as *const __m128i);
            let mut m = _mm_cmpeq_epi8(ch, vs[0]);
            let mut k = 1;
            while k < N {
                m = _mm_or_si128(m, _mm_cmpeq_epi8(ch, vs[k]));
                k += 1;
            }
            let bits = (_mm_movemask_epi8(m) as u32) & (0xFFFFu32 << (i - base)) & 0xFFFF;
            return if bits != 0 { base + bits.trailing_zeros() as usize } else { n };
        }
    }
    while i < n {
        let b = s[i];
        let hit = if b < 64 {
            (lo >> b) & 1
        } else if b < 128 {
            (hi >> (b - 64)) & 1
        } else {
            0 // non-ASCII bytes are never in any of our sets
        };
        if hit != 0 {
            return i;
        }
        i += 1;
    }
    n
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
pub(crate) fn simd_find<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    let mut i = from;
    while i < s.len() {
        if needles.contains(&s[i]) {
            return i;
        }
        i += 1;
    }
    s.len()
}

/// like simd_find but looks for the first byte NOT in the set
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn simd_find_not<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    use std::arch::x86_64::*;
    let n = s.len();
    let mut i = from;
    let (mut lo, mut hi) = (0u64, 0u64);
    {
        let mut k = 0;
        while k < N {
            let b = needles[k];
            if b < 64 {
                lo |= 1 << b;
            } else if b < 128 {
                hi |= 1 << (b - 64);
            }
            k += 1;
        }
    }
    unsafe {
        let vs: [__m128i; N] = std::array::from_fn(|k| _mm_set1_epi8(needles[k] as i8));
        while i + 16 <= n {
            let ch = _mm_loadu_si128(s.as_ptr().add(i) as *const __m128i);
            let mut m = _mm_cmpeq_epi8(ch, vs[0]);
            let mut k = 1;
            while k < N {
                m = _mm_or_si128(m, _mm_cmpeq_epi8(ch, vs[k]));
                k += 1;
            }
            let bits = !(_mm_movemask_epi8(m) as u32) & 0xFFFF;
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
            i += 16;
        }
        if i < n && n >= 16 {
            let base = n - 16;
            let ch = _mm_loadu_si128(s.as_ptr().add(base) as *const __m128i);
            let mut m = _mm_cmpeq_epi8(ch, vs[0]);
            let mut k = 1;
            while k < N {
                m = _mm_or_si128(m, _mm_cmpeq_epi8(ch, vs[k]));
                k += 1;
            }
            let bits = !(_mm_movemask_epi8(m) as u32) & (0xFFFFu32 << (i - base)) & 0xFFFF;
            return if bits != 0 { base + bits.trailing_zeros() as usize } else { n };
        }
    }
    while i < n {
        let b = s[i];
        let in_set = if b < 64 {
            (lo >> b) & 1 != 0
        } else if b < 128 {
            (hi >> (b - 64)) & 1 != 0
        } else {
            false
        };
        if !in_set {
            return i;
        }
        i += 1;
    }
    n
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
pub(crate) fn simd_find_not<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    let mut i = from;
    while i < s.len() {
        if !needles.contains(&s[i]) {
            return i;
        }
        i += 1;
    }
    s.len()
}

const ESC_SET: [u8; 4] = *b"&<>\"";
const NL: [u8; 1] = *b"\n";
const RP: [u8; 1] = *b")";
const LT: [u8; 1] = *b"<";

/// first byte equal to `needle` or at or below 0x20, the terminator set
/// of an autolink scan; a monotone cursor over this turns the scan from
/// O(rest of input) per '<' into O(1) amortized
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn simd_find_stop(s: &[u8], from: usize, needle: u8) -> usize {
    use std::arch::x86_64::*;
    let n = s.len();
    let mut i = from;
    unsafe {
        let vs = _mm_set1_epi8(needle as i8);
        let flip = _mm_set1_epi8(0x80u8 as i8);
        let xsp = _mm_set1_epi8((0x20u8 ^ 0x80) as i8);
        while i + 16 <= n {
            let ch = _mm_loadu_si128(s.as_ptr().add(i) as *const __m128i);
            // unsigned ch > 0x20 via signed compare after flipping the top bit
            let above = _mm_cmpgt_epi8(_mm_xor_si128(ch, flip), xsp);
            let stop = _mm_or_si128(
                _mm_cmpeq_epi8(ch, vs),
                _mm_xor_si128(above, _mm_set1_epi8(-1)),
            );
            let bits = _mm_movemask_epi8(stop) as u32;
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
            i += 16;
        }
    }
    while i < n {
        if s[i] == needle || s[i] <= 0x20 {
            return i;
        }
        i += 1;
    }
    n
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
pub(crate) fn simd_find_stop(s: &[u8], from: usize, needle: u8) -> usize {
    let mut i = from;
    while i < s.len() {
        if s[i] == needle || s[i] <= 0x20 {
            return i;
        }
        i += 1;
    }
    s.len()
}

/// push a verified-UTF-8 run (slices are always split at ASCII bytes)
#[inline]
fn push_run(out: &mut String, s: &[u8]) {
    let n = s.len();
    if n <= 32 {
        // most runs are one short line of text, where the call into memcpy
        // costs more than the copy: do it with two overlapping loads and
        // stores of the largest size that fits
        out.reserve(n);
        // SAFETY: `s` is valid UTF-8 (caller splits at ASCII) so the bytes
        // appended keep `out` valid; `reserve` made room for `n` more bytes
        // and every load and store below stays inside `s[..n]` / the new tail
        unsafe {
            let v = out.as_mut_vec();
            let len = v.len();
            let d = v.as_mut_ptr().add(len);
            let p = s.as_ptr();
            if n >= 16 {
                let a = std::ptr::read_unaligned(p as *const [u8; 16]);
                let b = std::ptr::read_unaligned(p.add(n - 16) as *const [u8; 16]);
                std::ptr::write_unaligned(d as *mut [u8; 16], a);
                std::ptr::write_unaligned(d.add(n - 16) as *mut [u8; 16], b);
            } else if n >= 8 {
                let a = std::ptr::read_unaligned(p as *const u64);
                let b = std::ptr::read_unaligned(p.add(n - 8) as *const u64);
                std::ptr::write_unaligned(d as *mut u64, a);
                std::ptr::write_unaligned(d.add(n - 8) as *mut u64, b);
            } else if n >= 4 {
                let a = std::ptr::read_unaligned(p as *const u32);
                let b = std::ptr::read_unaligned(p.add(n - 4) as *const u32);
                std::ptr::write_unaligned(d as *mut u32, a);
                std::ptr::write_unaligned(d.add(n - 4) as *mut u32, b);
            } else if n > 0 {
                *d = *p;
                *d.add(n / 2) = *p.add(n / 2);
                *d.add(n - 1) = *p.add(n - 1);
            }
            v.set_len(len + n);
        }
        return;
    }
    // SAFETY: caller guarantees s is valid UTF-8 (split at ASCII)
    out.push_str(unsafe { std::str::from_utf8_unchecked(s) });
}

/// bytes that force the full inline scanner
const INLINE_SET: [u8; 9] = *b"\\`*_~[]!<";
/// INLINE_SET plus newline: every byte the scanner itself must visit
const SCAN_SET: [u8; 10] = *b"\\`*_~[]!<\n";

/// a newline preceded by a space or a tab: the soft/hard break handling
/// must trim it, so the plain fast path cannot be used
fn has_trailing_space_nl(t: &[u8]) -> bool {
    let mut i = simd_find(t, 0, NL);
    while i < t.len() {
        if i > 0 && matches!(t[i - 1], b' ' | b'\t') {
            return true;
        }
        i = simd_find(t, i + 1, NL);
    }
    false
}

pub(crate) fn escape_html_to(s: &[u8], out: &mut String, mode: Esc) {
    let decode = mode == Esc::Entities;
    let mut start = 0;
    let mut i = simd_find(s, 0, ESC_SET);
    while i < s.len() {
        if s[i] == b'&' && decode {
            if let Some((consumed, decoded)) = try_entity(&s[i..]) {
                if start < i {
                    // SAFETY: split at ASCII '&' as above
                    push_run(out, &s[start..i]);
                }
                // decoded text is content again: HTML-special results
                // (&lt;, &amp, &#60;) must go back escaped
                let dtxt = unsafe { std::str::from_utf8_unchecked(decoded.bytes()) };
                for c in dtxt.chars() {
                    match c {
                        '&' => out.push_str("&amp;"),
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        '"' => out.push_str("&quot;"),
                        c => out.push(c),
                    }
                }
                start = i + consumed;
                i = simd_find(s, start, ESC_SET);
                continue;
            }
        }
        let entity = match s[i] {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            _ => "&quot;", // only & < > " are ever scanned
        };
        // SAFETY: `s` comes from a &str (or a recursion buffer built from
        // &str content) and we only split at ASCII bytes, so every slice
        // here is valid UTF-8.
        if start < i {
            push_run(out, &s[start..i]);
        }
        out.push_str(entity);
        start = i + 1;
        i = simd_find(s, start, ESC_SET);
    }
    if start < s.len() {
        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[start..]) });
    }
}

pub(crate) fn is_ascii_punct(b: u8) -> bool {
    matches!(b, b'!'..=b'/' | b':'..=b'@' | b'['..=b'`' | b'{'..=b'~')
}


// ----------------------------------------------------------------------
// inline node tree
// ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Text,     // raw text, t[s..e]
    Esc,      // escaped single char (c)
    Delim,    // delimiter run: c, n remaining, orig run length (the
              // rule-of-three test), open/close flags. after matching, two
              // fields are scratch: an opener's `e` heads its match chain, a
              // closer's `s` caches its outermost opener (see F_SPAN)
    Code,     // code span content t[s..e]
    Html,     // raw html passthrough t[s..e]
    Autolink, // autolink inner t[s..e]
    Link,     // children are nodes[oi+1..e], payload dest/title
    Image,    // children are nodes[oi+1..e], payload dest/title
    Soft,  // soft line break
    Br,    // hard line break
    Open,  // literal '[' or '![', n = is_image
    FnRef, // resolved footnote reference: the sup markup rides in pay.dest
    Bare,  // extended autolink t[s..e], taken raw; c = 1: www, c = 2: email
}

/// one resolved emphasis pair: the closer node index and which wrapper to emit
/// (0=em, 1=strong, 2=del). matches are recorded inner-first in closer order
/// and are always properly nested, so each container range owns a contiguous
/// block of the array: a link's child range sits between its own matches
/// (see process_emphasis).
#[derive(Clone, Copy)]
pub(crate) struct M {
    ci: u32, // the opener needs no field: this entry is hung on it in nodes[oi].e
    tag: u8,
    /// previous entry in the opener's chain (nodes[oi].e is the head).
    /// matches are recorded inner-first, so the chain walks outer-first,
    /// which is exactly the order the open tags must be emitted in
    next: u32,
}

const NO_NEXT: u32 = u32::MAX;

/// compact inline node: 32 bytes; the payload (dest/title) is boxed only for
/// links and images, so text and delimiter runs allocate nothing. the array is
/// append-only: resolving a link turns its opener node in place into the
/// Link/Image node (children stay put, `e` records where they end), and
/// emphasis matches never move nodes at all.
pub(crate) struct N {
    k: Kind,
    c: u8,
    flags: u8, // bit0 open, bit1 close, bit2 active, bit3 after
    s: u32,
    e: u32, // Link/Image: index one past the last child node
    n: u32,
    orig: u32,
    pay: Option<Box<Pay>>,
}

pub(crate) struct Pay {
    dest: Vec<u8>,
    title: Option<Vec<u8>>,
}

const F_OPEN: u8 = 1;
const F_CLOSE: u8 = 2;
const F_ACTIVE: u8 = 4;
const F_AFTER: u8 = 8;
/// set on a closer node once it has matched: `s` then holds the
/// outermost (smallest) opener index it matched, so captured-range
/// searches hop over the pair in O(1)
const F_SPAN: u8 = 16;
/// a `~` delimiter that stands for one tilde rather than a pair (one-tilde strikethrough)
const F_ONE: u8 = 32;
/// a `~` delimiter under cmark-gfm's rules: only a run of the same length pairs with it,
/// and a pair that does not match drops every delimiter between and including them
const F_STRICT: u8 = 64;
// no "inside a resolved link" flag: the child-range hop is what keeps a
// closer from reaching into a link, and a pass that marked every delimiter in
// the tail per link made nested images quadratic

impl N {
    fn new(k: Kind, s: usize, e: usize) -> N {
        N {
            k,
            c: 0,
            flags: F_ACTIVE,
            s: s as u32,
            e: e as u32,
            n: 0,
            orig: 0,
            pay: None,
        }
    }
    #[inline]
    fn open(&self) -> bool {
        self.flags & F_OPEN != 0
    }
    #[inline]
    fn close(&self) -> bool {
        self.flags & F_CLOSE != 0
    }
    #[inline]
    fn active(&self) -> bool {
        self.flags & F_ACTIVE != 0
    }
    #[inline]
    fn after(&self) -> bool {
        self.flags & F_AFTER != 0
    }
    #[inline]
    fn set_open(&mut self, v: bool) {
        self.flags = (self.flags & !F_OPEN) | v as u8;
    }
    #[inline]
    fn set_close(&mut self, v: bool) {
        self.flags = (self.flags & !F_CLOSE) | ((v as u8) << 1);
    }
    #[inline]
    fn set_active(&mut self, v: bool) {
        self.flags = (self.flags & !F_ACTIVE) | ((v as u8) << 2);
    }
    #[inline]
    fn set_after(&mut self, v: bool) {
        self.flags = (self.flags & !F_AFTER) | ((v as u8) << 3);
    }
    /// grab a Pay box, recycling one from the pool when possible so the
    /// inner Vecs keep their capacity across paragraphs
    #[inline]
    #[allow(clippy::vec_box)] // the pool recycles the boxes themselves
    fn new_pay(pool: &mut Vec<Box<Pay>>) -> Box<Pay> {
        match pool.pop() {
            Some(p) => {
                let mut p = p;
                p.dest.clear();
                p.title = None;
                p
            }
            None => Box::new(Pay { dest: Vec::new(), title: None }),
        }
    }
}

/// return every Pay box in the node range (a link's children) to the pool. one
/// flat walk with an explicit stack of resume points: the recursive form used a
/// call frame per nesting level, and a stack overflow is not a panic and cannot
/// be caught. the walk is outer-first now, and the pool is a capacity cache
/// rather than a queue, so nothing reads that back
#[allow(clippy::vec_box)] // the pool recycles the boxes themselves
fn recycle(
    nodes: &mut [N],
    lo: usize,
    hi: usize,
    pool: &mut Vec<Box<Pay>>,
    stack: &mut Vec<(usize, usize)>,
) {
    // (index to resume at, end of the enclosing range). the walk drains this
    // on the way out, so it is empty on entry and on exit and one buffer can
    // be reused across every image of a document
    stack.clear();
    let (mut i, mut hi) = (lo, hi);
    loop {
        while i < hi {
            if nodes[i].k == Kind::FnRef {
                // footnote refs carry their markup in a pool box too
                if let Some(mut p) = nodes[i].pay.take() {
                    p.dest.clear();
                    pool.push(p);
                }
                i += 1;
                continue;
            }
            if matches!(nodes[i].k, Kind::Link | Kind::Image) {
                let ce = nodes[i].e as usize;
                if let Some(mut p) = nodes[i].pay.take() {
                    p.dest.clear();
                    p.title = None;
                    pool.push(p);
                    // descend into the children, resuming at `ce` past them
                    stack.push((ce, hi));
                    i += 1;
                    hi = ce;
                    continue;
                }
                i = ce; // no payload left here: its children were emitted
                continue;
            }
            i += 1;
        }
        match stack.pop() {
            Some((ni, nhi)) => {
                i = ni;
                hi = nhi;
            }
            None => return,
        }
    }
}

/// push the delimiter node for the `*`, `_` or `~` run `t[i..i + k]` (plus a
/// literal tilde when a `~` run has an odd length)
fn push_delim_run(t: &[u8], out: &mut Vec<N>, i: usize, c: u8, k: usize, strict: bool) {
    // one-tilde mode: the tildes around an emphasis run do not count (see char_before_skip_tilde)
    let (lf, rf, punct_before, punct_after) = if strict && c == b'~' {
        let (l, r) = flank_with(char_before(t, i), char_after(t, i + k), p_punct);
        (l, r, false, false)
    } else if strict {
        let (b, a) = (char_before_skip_tilde(t, i), char_after_skip_tilde(t, i + k));
        let (l, r) = flank_chars(b, a);
        (l, r, b.is_some_and(|ch| c_punct(Some(ch))), a.is_some_and(|ch| c_punct(Some(ch))))
    } else {
        let (l, r) = flanking(t, i, i + k);
        (l, r, precedes_punct(t, i), follows_punct(t, i + k))
    };
    let (can_open, can_close) = if c == b'_' {
        (lf && (!rf || punct_before), rf && (!lf || punct_after))
    } else {
        (lf, rf)
    };
    // strikethrough pairs only: an odd run cannot open or close, and its last
    // tilde stays literal
    let pairs = c == b'~';
    let usable = !pairs || strict || k.is_multiple_of(2);
    let mut nd = N::new(Kind::Delim, i, i + k);
    nd.e = NO_NEXT; // open-match chain head
    nd.s = NO_NEXT; // outermost closer (set on match)
    nd.c = c;
    // one-tilde mode: a run of one or two tildes is a single unit either way, and the
    // flags say which
    nd.n = if pairs && strict { 1 } else if pairs { (k / 2) as u32 } else { k as u32 };
    if pairs && strict {
        nd.flags |= F_STRICT | if k == 1 { F_ONE } else { 0 };
    }
    nd.orig = k as u32;
    nd.set_open(can_open && usable);
    nd.set_close(can_close && usable);
    out.push(nd);
    if !usable {
        let mut lit = N::new(Kind::Esc, i + k - 1, i + k);
        lit.c = b'~';
        out.push(lit);
    }
}

impl Converter<'_> {
    pub(crate) fn inline(&mut self, t: &[u8]) {
        if self.autolinks {
            self.inline_al(t);
        } else {
            self.inline_body::<false>(t);
        }
    }

    // the autolink build of inline_body lives out of line, so the default one
    // keeps single call sites for scan_into and emit and stays inlined into
    // inline() as it was before the extension existed
    #[inline(never)]
    fn inline_al(&mut self, t: &[u8]) {
        self.inline_body::<true>(t);
    }

    #[inline(always)]
    fn inline_body<const AL: bool>(&mut self, t: &[u8]) {
        if self.collect {
            return;
        }
        // fast path: no inline syntax at all -> straight escape+decode
        let plain =
            simd_find(t, 0, INLINE_SET) == t.len() && !has_trailing_space_nl(t);
        if AL {
            self.trig = autolink::Trig::scan(t);
            self.has_at = self.trig.at;
        }
        if plain && !(AL && self.trig.any(t.len())) {
            escape_html_to(t, &mut self.out, ESC_INLINE);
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

    fn scan_into<const AL: bool>(&mut self, t: &[u8], out: &mut Vec<N>, c3: &mut html::Cursor3) -> bool {
        out.clear();
        let n = t.len();
        let mut brackets = std::mem::take(&mut self.bracketbuf);
        brackets.clear();
        self.dead_upto = 0;
        let mut ts = 0; // text run start
        let al = AL;
        let mut trig = self.trig;
        let mut i = simd_find(t, 0, SCAN_SET);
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
        // backtick run lengths that have no closing run anywhere ahead
        let mut no_closer = 0u64;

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
                    if let Some((close, next)) = code_span(t, i, &mut no_closer) {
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
                    if c == b'~' && if self.single_tilde { k > 2 } else { k < 2 } {
                        i += k;
                        let j = simd_find(t, i, SCAN_SET);
                        i = if al { trig.stop(t, i, j) } else { j };
                        continue;
                    }
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    push_delim_run(t, out, i, c, k, self.single_tilde);
                    saw_emph = true;
                    i += k;
                    ts = i;
                }
                b'!' if t.get(i + 1) == Some(&b'[') => {
                    // before `[^` the bang is plain text (cmark-gfm), whatever the label turns
                    // out to be: the `[` that follows is a footnote reference, a link or
                    // literal text exactly as it would be on its own, never an image
                    if self.footnotes && t.get(i + 2) == Some(&b'^') && !(i > 0 && t[i - 1] == b'\\') {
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
                    let fr = if self.footnotes && t.get(i + 1) == Some(&b'^') {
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
                            let j = simd_find(t, i, SCAN_SET);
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
                            let j = simd_find(t, i, SCAN_SET);
                            i = trig.stop(t, i, j);
                            continue;
                        }
                    }
                    i += 1;
                }
                _ => i += 1, // stray '\', '!', '<': literal text
            }
            let j = simd_find(t, i, SCAN_SET);
            i = if al { trig.stop(t, i, j) } else { j };
        }
        if n > ts {
            out.push(N::new(Kind::Text, ts, n));
        }
        self.bracketbuf = brackets;
        saw_emph
    }

    fn lt_handler(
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

    // ----------------------------------------------------------------
    // links and images
    // ----------------------------------------------------------------

    /// at t[i] == ']', match against the bracket stack (commonmark.js
    /// parseCloseBracket): inactive or failed openers are popped and stay
    /// as literal text; on success the link/image forms and, for links,
    /// all earlier link openers are deactivated (no links in links).
    fn try_link(
        &mut self,
        t: &[u8],
        out: &mut [N],
        brackets: &mut Vec<usize>,
        i: usize,
        rp: usize,
    ) -> Option<usize> {
        let oi = *brackets.last()?;
        if !out[oi].active() {
            brackets.pop(); // dead opener: ']' is literal, opener stays '[' text
            // the stack only shrinks from the top, so a watermark above the
            // new end covers entries that are all still deactivated
            self.dead_upto = self.dead_upto.min(brackets.len());
            return None;
        }
        let is_image = out[oi].n == 1;
        let label_start = out[oi].e as usize;
        let opener_s = out[oi].s as usize;

        enum Wk<'a> {
            Inline(&'a [u8], Option<&'a [u8]>),
            Ref(std::rc::Rc<refs::Def>),
        }
        let mut matched: Option<(Wk, usize)> = None;
        // inline form: ( dest [title] ) - needs a ')' somewhere ahead,
        // and the cursor says where the first one is
        if matched.is_none() && t.get(i + 1) == Some(&b'(') {
            let rp = if rp > i + 1 { rp } else { simd_find(t, i + 2, RP) };
            if rp < t.len() {
                if let Some((d, ti, end)) = parse_inline_tail(t, i + 2) {
                    matched = Some((Wk::Inline(d, ti), end));
                }
            }
        }
        // reference forms: [label], [], or shortcut
        if matched.is_none() {
            let text_label = &t[label_start..i];
            let mut reflabel: Option<(&[u8], usize)> = None;
            if t.get(i + 1) == Some(&b'[') {
                if let Some(cl2) = match_bracket(t, i + 1, b'[', b']', MAX_LABEL) {
                    let lab = &t[i + 2..cl2];
                    if !lab.is_empty() {
                        reflabel = Some((lab, cl2 + 1));
                    } else if !out[oi].after() {
                        reflabel = Some((text_label, cl2 + 1)); // collapsed
                    }
                }
            }
            if reflabel.is_none() && !out[oi].after() {
                reflabel = Some((text_label, i + 1)); // shortcut
            }
            if let Some((lab, end)) = reflabel {
                if let Some(def) = self.lookup_ref(lab) {
                    matched = Some((Wk::Ref(def), end));
                }
            }
        }

        match matched {
            Some((wk, next)) => {
                let mut p = N::new_pay(&mut self.paypool);
                match wk {
                    Wk::Inline(d, ti) => {
                        refs::clean_dest_into(d, &mut p.dest);
                        if let Some(x) = ti {
                            let mut tv = Vec::new();
                            refs::clean_dest_into(x, &mut tv);
                            p.title = Some(tv);
                        }
                    }
                    Wk::Ref(def) => {
                        p.dest.extend_from_slice(&def.dest);
                        p.title = def.title.clone();
                    }
                }
                // the opener node becomes the link in place: its children
                // are nodes[oi+1 .. out.len()), recorded in `e`, so nothing
                // moves and later appends land past the range
                brackets.pop();
                self.dead_upto = self.dead_upto.min(brackets.len());
                if !is_image {
                    // no links inside links: every earlier link opener dies.
                    // the whole prefix under the opener just resolved is
                    // already dead, so the walk starts at the watermark: each
                    // opener is deactivated once, where walking the whole stack
                    // per link was quadratic on "[]()[" * n
                    let from = self.dead_upto;
                    for &b in brackets.iter().skip(from) {
                        if out[b].k == Kind::Open && out[b].n == 0 {
                            out[b].set_active(false);
                        }
                    }
                    self.dead_upto = brackets.len();
                }
                let ce = out.len() as u32;
                let nd = &mut out[oi];
                nd.k = if is_image { Kind::Image } else { Kind::Link };
                nd.s = opener_s as u32;
                nd.e = ce;
                nd.pay = Some(p);
                Some(next)
            }
            None => {
                brackets.pop(); // failed: opener becomes literal '[' text
                self.dead_upto = self.dead_upto.min(brackets.len());
                None
            }
        }
    }

    /// dry run of the block parser over the rest of the document, with the
    /// inline work switched off: it leaves exactly the definitions the real
    /// pass will consume, in document order
    pub(crate) fn collect_defs(&mut self) {
        let doc = &self.doc[self.consumed..];
        let mut c = Converter::new(0, refs::Map::default(), doc);
        c.collect = true;
        c.scanned = true;
        c.tables = self.tables;
        c.tasklists = self.tasklists;
        c.safe = self.safe;
        c.footnotes = self.footnotes;
        c.blocks(doc);
        for (k, v) in c.refs {
            self.refs.entry(k).or_insert(v);
        }
        // footnote placeholders found ahead of us: definitions behind us
        // were already registered by blocks() as it consumed them, and the
        // real pass fills these in when it reaches them
        if let Some(cf) = c.fns.take() {
            let fns = self.fns.get_or_insert_with(|| Box::new(crate::footnotes::Fns::new()));
            for (key, idx) in cf.defs {
                if !fns.defs.contains_key(&key) {
                    let d = &cf.list[idx];
                    fns.defs.insert(key, fns.list.len());
                    fns.list.push(crate::footnotes::FnDef {
                        clean: d.clean.clone(),
                        body: String::new(),
                        splice: 0,
                        rendered: false,
                        number: 0,
                        occ: 0,
                    });
                }
            }
        }
    }

    pub(crate) fn lookup_ref(&mut self, label: &[u8]) -> Option<std::rc::Rc<refs::Def>> {
        let key = refs::normalize_into(label, &mut self.normbuf);
        if let Some(def) = self.refs.get(key) {
            return Some(def.clone());
        }
        if !self.scanned {
            // first unresolved reference: its definition may still be
            // ahead of us (forward reference) - scan the rest of the
            // document now. definitions behind us were already collected
            // by blocks() as it consumed them
            self.scanned = true;
            self.collect_defs();
            let key = refs::normalize_into(label, &mut self.normbuf);
            return self.refs.get(key).cloned();
        }
        None
    }

    /// autolink `<https://...>` or `<foo@bar.baz>`; returns index past `>`.
    /// `gt` is the cursor for the first terminator (byte <= 0x20 or '>')
    /// at or after i: the scan cannot stop anywhere else, so it is skipped
    fn autolink_bounds(&self, t: &[u8], i: usize, gt: usize) -> Option<usize> {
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
        // percent-encoded in the href); email addresses may not
        if has_uri_scheme(inner) {
            return Some(j + 1);
        }
        if !inner.contains(&b':')
            && inner.contains(&b'@')
            && !inner.contains(&b'"')
            && !inner.contains(&b'\\')
        {
            return Some(j + 1);
        }
        None
    }

    // ----------------------------------------------------------------
    // emit
    // ----------------------------------------------------------------

    /// walk the flat node range emitting html. emphasis wrappers come from
    /// the match chains: a closer node heads the run of matches it took
    /// (its close tags, innermost first) and an opener node heads the
    /// chain of matches it started (its open tags, outermost first). a
    /// node's own text comes between the two, which is how cmark orders
    /// the split remnants of a run that closes one pair and opens another.
    fn emit<const AL: bool>(&mut self, t: &[u8], nodes: &mut [N], ms: &[M], lo: usize, hi: usize, depth: u32) {
        let mut i = lo;
        // monotone pointer into ms for the close runs (match order =
        // closer order, so runs appear in increasing i)
        let mut p = 0usize;
        while i < hi {
            // close tags due at this node (innermost first)
            if nodes[i].k == Kind::Delim && nodes[i].flags & F_SPAN != 0 {
                while p < ms.len() && ms[p].ci < i as u32 {
                    p += 1; // deeper-level entries consumed by recursion
                }
                while p < ms.len() && ms[p].ci == i as u32 {
                    self.wrap_tag(ms[p].tag, true);
                    p += 1;
                }
            }
            // extended autolinks: emails are found in merged runs of plain
            // text, outside link labels
            if AL && self.has_at && self.in_link == 0 && is_run_node(&nodes[i]) {
                i = self.emit_run(t, nodes, i, hi);
                continue;
            }
            let nd = &mut nodes[i];
            match nd.k {
                Kind::Text => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    escape_html_to(&t[s..e], &mut self.out, ESC_INLINE);
                }
                Kind::Esc => {
                    // escaped punctuation is ordinary text: `"` `<` `>` come
                    // back as entities, never raw
                    let bytes = [nd.c];
                    escape_html_to(&bytes, &mut self.out, Esc::Raw);
                }
                Kind::Open => {
                    if nd.n == 1 {
                        self.out.push_str("![");
                    } else {
                        self.out.push('[');
                    }
                }
                Kind::Delim => {
                    // for '~' the count is pairs; '*' and '_' count chars
                    let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                    for _ in 0..rep {
                        self.out.push(nd.c as char);
                    }
                }
                Kind::Code => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    self.out.push_str("<code>");
                    write_code_content(&mut self.out, &t[s..e]);
                    self.out.push_str("</code>");
                }
                Kind::Html => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    if self.safe {
                        self.out.push_str("<!-- raw HTML omitted -->");
                    } else {
                        self.out
                            .push_str(unsafe { std::str::from_utf8_unchecked(&t[s..e]) });
                    }
                }
                Kind::Autolink => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let inner = &t[s..e];
                    self.out.push_str("<a href=\"");
                    if !has_uri_scheme(inner) {
                        self.out.push_str("mailto:");
                    }
                    if !(self.safe && is_dangerous_url(inner)) {
                        encode_dest(&mut self.out, inner);
                    }
                    self.out.push_str("\">");
                    escape_html_to(inner, &mut self.out, Esc::Raw);
                    self.out.push_str("</a>");
                }
                Kind::Link => {
                    if depth >= super::MAX_DEPTH {
                        // too deep for another frame: render the label
                        // inline without the <a> wrapper
                        i += 1;
                        continue;
                    }
                    let ce = nd.e as usize;
                    let p = nd.pay.take().unwrap();
                    self.out.push_str("<a href=\"");
                    if !(self.safe && is_dangerous_url(&p.dest)) {
                        encode_dest(&mut self.out, &p.dest);
                    }
                    self.out.push('"');
                    if let Some(ti) = &p.title {
                        self.emit_title(ti);
                    }
                    self.out.push('>');
                    if AL {
                        self.in_link += 1;
                    }
                    self.emit::<AL>(t, &mut *nodes, ms, i + 1, ce, depth + 1);
                    if AL {
                        self.in_link -= 1;
                    }
                    self.out.push_str("</a>");
                    self.reclaim(p);
                    i = ce;
                    continue;
                }
                Kind::Image => {
                    let ce = nd.e as usize;
                    let p = nd.pay.take().unwrap();
                    self.out.push_str("<img src=\"");
                    if !(self.safe && is_dangerous_url(&p.dest)) {
                        encode_dest(&mut self.out, &p.dest);
                    }
                    self.out.push_str("\" alt=\"");
                    self.emit_alt(t, nodes, i + 1, ce, depth + 1);
                    self.out.push('"');
                    if let Some(ti) = &p.title {
                        self.emit_title(ti);
                    }
                    self.out.push_str(" />");
                    recycle(nodes, i + 1, ce, &mut self.paypool, &mut self.spanstack);
                    self.reclaim(p);
                    i = ce;
                    continue;
                }
                Kind::Bare => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let inner = &t[s..e];
                    self.out.push_str("<a href=\"");
                    self.out.push_str(match nd.c {
                        1 => "http://",
                        2 => "mailto:",
                        _ => "",
                    });
                    encode_dest_raw(&mut self.out, inner);
                    self.out.push_str("\">");
                    escape_html_to(inner, &mut self.out, Esc::Raw);
                    self.out.push_str("</a>");
                }
                Kind::Soft => self.out.push('\n'),
                Kind::Br => self.out.push_str("<br />\n"),
                Kind::FnRef => {
                    let p = nd.pay.take().unwrap();
                    // SAFETY: the markup is built from String bytes, valid UTF-8
                    self.out
                        .push_str(unsafe { std::str::from_utf8_unchecked(&p.dest) });
                    self.reclaim(p);
                }
            }
            // open tags started at this node (outermost first)
            if nodes[i].k == Kind::Delim {
                let mut k = nodes[i].e;
                while k != NO_NEXT {
                    let m = &ms[k as usize];
                    self.wrap_tag(m.tag, false);
                    k = m.next;
                }
            }
            i += 1;
        }
    }

    /// write the plain-text nodes from `i` on as one run, then link the emails
    /// in what was written. a run is what cmark-gfm calls one text node after
    /// it merges neighbours: text, escapes, delimiter runs that matched
    /// nothing, and brackets that stayed literal
    #[inline(never)]
    fn emit_run(&mut self, t: &[u8], nodes: &[N], i: usize, hi: usize) -> usize {
        let start = self.out.len();
        let mut j = i;
        while j < hi && is_run_node(&nodes[j]) {
            let nd = &nodes[j];
            match nd.k {
                Kind::Text => escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, ESC_INLINE),
                Kind::Esc => escape_html_to(&[nd.c], &mut self.out, Esc::Raw),
                Kind::Open => self.out.push_str(if nd.n == 1 { "![" } else { "[" }),
                _ => {
                    let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                    for _ in 0..rep {
                        self.out.push(nd.c as char);
                    }
                }
            }
            j += 1;
        }
        if simd_find(self.out.as_bytes(), start, *b"@") < self.out.len() {
            let written = self.out.split_off(start);
            let mut found = Vec::new();
            autolink::emails(written.as_bytes(), &mut found);
            let mut at = 0;
            for (s, e, mailto) in found {
                self.out.push_str(&written[at..s]);
                self.out.push_str("<a href=\"");
                if mailto {
                    self.out.push_str("mailto:");
                }
                self.out.push_str(&written[s..e]);
                self.out.push_str("\">");
                self.out.push_str(&written[s..e]);
                self.out.push_str("</a>");
                at = e;
            }
            self.out.push_str(&written[at..]);
        }
        j
    }

    #[inline]
    fn wrap_tag(&mut self, tag: u8, close: bool) {
        let s: &str = match (tag, close) {
            (0, false) => "<em>",
            (0, true) => "</em>",
            (1, false) => "<strong>",
            (1, true) => "</strong>",
            _ => {
                if close {
                    "</del>"
                } else {
                    "<del>"
                }
            }
        };
        self.out.push_str(s);
    }

    #[inline]
    fn reclaim(&mut self, mut p: Box<Pay>) {
        p.dest.clear();
        p.title = None;
        self.paypool.push(p);
    }

    fn emit_title(&mut self, ti: &[u8]) {
        self.out.push_str(" title=\"");
        escape_html_to(ti, &mut self.out, ESC_TITLE);
        self.out.push('"');
    }

    /// image alt: the plain text content of the children, escaped for an
    /// attribute (links inside contribute their text, not markup).
    /// emphasis wrappers contribute nothing: their remaining delimiter
    /// chars are already in the node counts.
    fn emit_alt(&mut self, t: &[u8], nodes: &[N], lo: usize, hi: usize, depth: u32) {
        if depth >= super::MAX_DEPTH {
            return; // deeper content contributes nothing to this alt
        }
        let mut i = lo;
        while i < hi {
            let nd = &nodes[i];
            match nd.k {
                Kind::Text => {
                    escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, ESC_TITLE)
                }
                Kind::Esc => {
                    let bytes = [nd.c];
                    escape_html_to(&bytes, &mut self.out, Esc::Raw);
                }
                Kind::Delim => {
                    let bytes = [nd.c];
                    // for '~' the count is pairs; '*' and '_' count chars
                    let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                    for _ in 0..rep {
                        escape_html_to(&bytes, &mut self.out, Esc::Raw);
                    }
                }
                Kind::Open => {
                    if nd.n == 1 {
                        self.out.push_str("![");
                    } else {
                        self.out.push('[');
                    }
                }
                Kind::Code => write_code_content(&mut self.out, &t[nd.s as usize..nd.e as usize]),
                // cmark's render_plain escapes raw HTML into the alt attribute
                // (it is not dropped); an autolink contributes its escaped URL
                Kind::Html => {
                    escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, ESC_TITLE)
                }
                Kind::Autolink => escape_html_to(
                    &t[nd.s as usize..nd.e as usize],
                    &mut self.out,
                    ESC_TITLE,
                ),
                Kind::Bare => escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, Esc::Raw),
                // a nested link or image contributes its children's text, and
                // those children sit right here in the array, so the walk just
                // continues through them: recursing re-walks the range once per
                // nesting level, which is quadratic on a chain of nested
                // images, and cmark's render_plain is one flat pass too
                Kind::Link | Kind::Image => {}
                // a footnote reference in alt text counts (it resolved at
                // scan time) but contributes nothing to the attribute
                Kind::FnRef => {}
                Kind::Soft | Kind::Br => self.out.push(' '),
            }
            i += 1;
        }
    }
}

// ----------------------------------------------------------------------
// emphasis resolution (CommonMark "process emphasis")
// ----------------------------------------------------------------------

/// emphasis class floors (commonmark.js openers_bottom): after a closer
/// fails, openers at or before it are dead for closers of the same class
fn delim_class(nd: &N) -> usize {
    // six distinct buckets per delimiter char: (open|close) x (orig % 3)
    let base = if nd.c == b'_' {
        0
    } else if nd.c == b'*' {
        6
    } else {
        12
    };
    base + if nd.open() { 3 } else { 0 } + (nd.orig % 3) as usize
}

/// resolve emphasis within nodes[lo..hi], appending matches (in match order) to
/// `ms`. no nodes move: openers and closers just lose characters from `n`, and
/// the wrapper tags live in the match list. link/image children form their own
/// ranges with their own opener stack, like cmark's per-container recursion.
/// one left-to-right pass settles the whole range, with no second pass over the
/// inside of a matched pair: a closer that already matched keeps its hop target,
/// so a later closer can only reach an opener outside the pairs to its left, and
/// an opener left inside a pair cannot pair with a closer outside it either
/// (that would cross), so the interior is settled when the pair is recorded
fn process_emphasis(
    nodes: &mut [N],
    lo: usize,
    hi: usize,
    ms: &mut Vec<M>,
    depth: u32,
) {
    if depth >= super::MAX_DEPTH {
        return; // deeper delimiters stay literal rather than overflow
    }
    let mut bottom = [-1isize; 18];
    let mut ci = lo;
    // link/image ranges this walk has passed, in increasing order: their
    // delimiters belong to the child, never to a closer outside, so the search
    // hops over them
    let mut spans: Vec<(u32, u32)> = Vec::new();
    // a closer with characters left matches again at once, and its next opener is left of the one it
    // just took: everything between them is settled. so its search resumes there, where starting
    // from the closer walked past every opener it had already matched, once per match, which made
    // one long closing run over n openers quadratic
    let mut resume_ci = usize::MAX;
    let mut resume_j = 0usize;
    while ci < hi {
        let ck = nodes[ci].k;
        if ck == Kind::Link || ck == Kind::Image {
            let ce = (nodes[ci].e as usize).min(hi);
            process_emphasis(nodes, ci + 1, ce, ms, depth + 1);
            spans.push((ci as u32, ce as u32));
            ci = ce;
            continue;
        }
        if ck != Kind::Delim || !nodes[ci].close() || nodes[ci].n == 0 {
            ci += 1;
            continue;
        }
        let c = nodes[ci].c;
        let cls = delim_class(&nodes[ci]);
        let floor = bottom[cls];
        let mut found = None;
        let mut j = if resume_ci == ci { resume_j } else { ci };
        // the child-range pointer restarts for every closer: `j` only moves
        // left within one search, so ranges behind it can be dropped as it
        // goes, but a pointer popped by this closer must not be there for the
        // next one - sharing them let a closer reach the delimiters inside a
        // child link and match across its boundary
        let mut si = spans.len();
        'search: while j > lo {
            j -= 1;
            if j as isize <= floor {
                break;
            }
            loop {
                // inside a child link/image range: hop to its opener node
                while si > 0 && spans[si - 1].0 as usize >= j {
                    si -= 1;
                }
                if si > 0 && j < spans[si - 1].1 as usize {
                    // land on the link node itself; openers before it are
                    // still reachable, so the class floor is not raised
                    j = spans[si - 1].0 as usize;
                    if (j as isize) <= floor {
                        break 'search;
                    }
                    continue;
                }
                let od = &nodes[j];
                if od.k == Kind::Delim
                    && od.open()
                    && od.c == c
                    && od.n != 0
                {
                    let odd_match = (nodes[ci].open() || od.close())
                        && !nodes[ci].orig.is_multiple_of(3)
                        && (od.orig + nodes[ci].orig).is_multiple_of(3);
                    if !odd_match {
                        found = Some(j);
                        break 'search;
                    }
                }
                // j is the closer of an already matched pair: everything
                // between it and its opener is captured, so hop to the
                // outermost opener and re-check there
                if od.k == Kind::Delim && od.flags & F_SPAN != 0 {
                    // s caches the outermost (smallest) opener matched;
                    // matches for one closer chain strictly leftward
                    let p = od.s as usize;
                    if p < j {
                        j = p;
                        // the hop jumps left, past whatever the outer loop
                        // would have stopped at, so the class floor must be
                        // re-checked here too: following these hops without it
                        // walks the whole chain of earlier pairs on every
                        // closer, quadratic on "***\\" * n
                        if (j as isize) <= floor {
                            break 'search;
                        }
                        continue;
                    }
                }
                break;
            }
        }
        let Some(oi) = found else {
            bottom[delim_class(&nodes[ci])] = ci as isize - 1;
            if !nodes[ci].open() {
                nodes[ci].set_close(false); // dead closer
            }
            ci += 1;
            continue;
        };
        // cmark-gfm: a strikethrough opener and closer of different lengths (`~` and `~~`) give
        // up, and every delimiter between them and both of them are dropped
        if c == b'~' && nodes[oi].flags & F_STRICT != 0 && nodes[oi].orig != nodes[ci].orig {
            for nd in &mut nodes[oi..=ci] {
                if nd.k == Kind::Delim {
                    nd.set_open(false);
                    nd.set_close(false);
                }
            }
            ci += 1;
            continue;
        }

        // for '~' the count is in pairs (2 chars each); for */_ in chars
        let used = if c == b'~' {
            1
        } else if nodes[oi].n >= 2 && nodes[ci].n >= 2 {
            2
        } else {
            1
        };
        let tag = if c == b'~' {
            2
        } else if used == 2 {
            1
        } else {
            0
        };
        nodes[oi].n -= used as u32;
        nodes[ci].n -= used as u32;
        // the closer's `s` caches the outermost opener its run matched
        // (the search hop target); later matches of the same closer
        // chain strictly leftward, so keep the minimum
        if nodes[ci].flags & F_SPAN == 0 {
            nodes[ci].flags |= F_SPAN;
            nodes[ci].s = oi as u32;
        } else if (oi as u32) < nodes[ci].s {
            nodes[ci].s = oi as u32;
        }
        // chain the match onto the opener: `e` heads the chain (newest first).
        // `s` is NOT touched here: a run that closes one pair and opens another
        // (the `***` in `*a***b*c`) keeps its hop target, and overwriting it
        // lets a later closer reach inside the captured range and misnest
        let head = nodes[oi].e;
        nodes[oi].e = ms.len() as u32;
        ms.push(M { ci: ci as u32, tag, next: head });
        // this closer's next search starts at the opener it took, which is looked at again: it may be
        // the closer of an earlier pair, and its hop target is what steps over that pair's interior
        resume_ci = ci;
        resume_j = oi + 1;
        // a closer with characters left can match again immediately
        if nodes[ci].n == 0 {
            ci += 1;
        }
    }
    // and that is the whole pass: no walk back into the ranges that matched
    // (see the doc comment above for why the interior is already settled)
}


// ----------------------------------------------------------------------
// scan helpers
// ----------------------------------------------------------------------

/// decode the codepoint ending just before byte index i
fn char_before(t: &[u8], i: usize) -> Option<char> {
    if i == 0 {
        return None;
    }
    let b = t[i - 1];
    if b.is_ascii() {
        return Some(b as char);
    }
    let mut s = i - 1;
    while s > 0 && (t[s] & 0xC0) == 0x80 {
        s -= 1;
    }
    std::str::from_utf8(&t[s..i]).ok().and_then(|st| st.chars().next())
}

/// decode the codepoint starting at byte index j
pub(crate) fn char_after(t: &[u8], j: usize) -> Option<char> {
    let b = *t.get(j)?;
    if b.is_ascii() {
        return Some(b as char);
    }
    let n: usize = if b >= 0xF0 {
        4
    } else if b >= 0xE0 {
        3
    } else if b >= 0xC0 {
        2
    } else {
        return None; // stray continuation byte
    };
    if j + n > t.len() {
        return None;
    }
    std::str::from_utf8(&t[j..j + n]).ok().and_then(|st| st.chars().next())
}

fn c_ws(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace())
}

/// spec's Unicode punctuation/symbol categories, approximated. the ASCII half
/// is not an approximation: cmark's `cmark_ispunct` is exactly the four
/// printable ranges `is_ascii_punct` encodes, so a control byte is *neither*
/// whitespace nor punctuation - treating every non-alphanumeric non-space char
/// as punctuation made `_>_\x01` emphasize, where cmark keeps both underscores
/// literal because its `can_close` for `_` fails
pub(crate) fn c_punct(c: Option<char>) -> bool {
    c.is_none_or(|c| match c {
        ch if ch.is_ascii() => is_ascii_punct(ch as u8),
        ch => !ch.is_alphanumeric() && !ch.is_whitespace(),
    })
}

/// (left-flanking, right-flanking) for a delimiter run t[i..j]
fn flanking(t: &[u8], i: usize, j: usize) -> (bool, bool) {
    flank_chars(char_before(t, i), char_after(t, j))
}

/// the same from the two characters around the run
fn flank_chars(before: Option<char>, after: Option<char>) -> (bool, bool) {
    flank_with(before, after, c_punct)
}

/// flanking with a choice of what punctuation is
fn flank_with(before: Option<char>, after: Option<char>, punct: fn(Option<char>) -> bool) -> (bool, bool) {
    let left = match after {
        Some(a) => !a.is_whitespace() && (c_ws(before) || punct(before) || !punct(Some(a))),
        None => false,
    };
    let right = match before {
        Some(b) => !b.is_whitespace() && (c_ws(after) || punct(after) || !punct(Some(b))),
        None => false,
    };
    (left, right)
}

/// punctuation as cmark-gfm 0.29 has it: the Unicode P classes only, so a symbol or an emoji is not
/// punctuation. it decides whether a run of tildes can open or close strikethrough
fn p_punct(c: Option<char>) -> bool {
    c.is_none_or(|c| autolink::is_punct_cp(c as u32))
}

/// the character before `t[i]` with any run of tildes in front of it stepped over, as cmark-gfm
/// does for `*` and `_` once strikethrough is on: a tilde is invisible to their flanking.
/// nothing but tildes before it counts as a line start
fn char_before_skip_tilde(t: &[u8], i: usize) -> Option<char> {
    let mut p = i;
    while p > 0 && t[p - 1] == b'~' {
        p -= 1;
    }
    char_before(t, p)
}

fn char_after_skip_tilde(t: &[u8], j: usize) -> Option<char> {
    let mut p = j;
    while p < t.len() && t[p] == b'~' {
        p += 1;
    }
    char_after(t, p)
}

fn precedes_punct(t: &[u8], i: usize) -> bool {
    c_punct(char_before(t, i)) && i > 0
}

fn follows_punct(t: &[u8], j: usize) -> bool {
    j < t.len() && c_punct(char_after(t, j))
}

/// end of t[from..to] with trailing spaces and tabs removed (cmark trims
/// either before a line break; only spaces can make it a hard break)
fn trim_spaces(t: &[u8], from: usize, to: usize) -> usize {
    let mut k = to;
    while k > from && matches!(t[k - 1], b' ' | b'\t') {
        k -= 1;
    }
    k
}

/// code span at t[i]: returns (closing-run start, index past it) or None.
/// `failed` has bit k set once a search for a closing run of length k reached
/// the end of the text: scans only move forward and always start at the end of
/// a backtick run, so no later opener of that length can find one either
/// (without this a flood of unmatched runs rescans the text for each of them)
fn code_span(t: &[u8], i: usize, failed: &mut u64) -> Option<(usize, usize)> {
    let k = run_len(t, i, b'`');
    if k < 64 && *failed >> k & 1 == 1 {
        return None;
    }
    let mut j = i + k;
    while j < t.len() {
        j = simd_find(t, j, [b'`'; 1]);
        if j >= t.len() {
            if k < 64 {
                *failed |= 1 << k;
            }
            return None;
        }
        let r = run_len(t, j, b'`');
        if r == k {
            return Some((j, j + k));
        }
        j += r;
    }
    if k < 64 {
        *failed |= 1 << k;
    }
    None
}

/// content bounds of the code span `i..close` with space stripping
fn code_bounds(t: &[u8], i: usize, close: usize) -> (usize, usize) {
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

/// cmark's MAX_LINK_LABEL_LENGTH: a link label longer than this never
/// matches, so the search for the closing bracket stops instead of
/// running to the end of the input
pub(crate) const MAX_LABEL: usize = 1000;

fn match_bracket(t: &[u8], i: usize, open: u8, close: u8, limit: usize) -> Option<usize> {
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

/// parse `( dest [title] )` starting just past the '('; returns
/// (dest, title, index past the closing ')') as borrowed slices
type Tail<'a> = (&'a [u8], Option<&'a [u8]>, usize);

pub(crate) fn parse_inline_tail(t: &[u8], pos: usize) -> Option<Tail<'_>> {
    let j = skip_ws(t, pos);
    let (dest, after_dest) = if t.get(j) == Some(&b')') {
        (&b""[..], j)
    } else {
        let d = refs::parse_dest(&t[j..])?;
        (d, j + d.len())
    };
    let mut title = None;
    let k = skip_ws(t, after_dest);
    // whitespace before the closing paren is fine without a title too
    let mut m = k;
    if k > after_dest {
        if let Some((inner, end)) = parse_quoted_full(&t[k..]) {
            title = Some(inner);
            m = skip_ws(t, k + end);
        }
    }
    if t.get(m) != Some(&b')') {
        return None;
    }
    Some((dest, title, m + 1))
}

fn skip_ws(t: &[u8], mut j: usize) -> usize {
    while j < t.len() && matches!(t[j], b' ' | b'\t' | b'\n' | b'\r') {
        j += 1;
    }
    j
}

/// a quoted string `"..."`, `'...'`, `(...)` at the start of `s`; (inner, bytes
/// consumed). a parenthesized title may not contain unescaped parens, so
/// `(t(x))` is no title at all (spec, and cmark agrees)
fn parse_quoted_full(s: &[u8]) -> Option<(&[u8], usize)> {
    let close = match s.first()? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let parens = close == b')';
    let mut i = 1;
    while i < s.len() {
        match s[i] {
            b'\\' if i + 1 < s.len() => i += 2,
            b'(' if parens => return None,
            b if b == close => return Some((&s[1..i], i + 1)),
            _ => i += 1,
        }
    }
    None
}

/// cmark's scan_dangerous_url: `javascript:`, `vbscript:`, `file:` and `data:`
/// (except `data:image/` png, gif, jpeg and webp), in any case
fn is_dangerous_url(d: &[u8]) -> bool {
    // the scheme may be written with character references (`&#106;avascript:`):
    // decode the first bytes, which is all the check reads
    let mut buf = Vec::with_capacity(32);
    let mut i = 0;
    while i < d.len() && buf.len() < 32 {
        if d[i] == b'&' {
            if let Some((consumed, decoded)) = try_entity(&d[i..]) {
                buf.extend_from_slice(decoded.bytes());
                i += consumed;
                continue;
            }
        }
        buf.push(d[i]);
        i += 1;
    }
    let u = &buf[..];
    let starts = |p: &[u8]| u.len() >= p.len() && u[..p.len()].eq_ignore_ascii_case(p);
    if starts(b"javascript:") || starts(b"vbscript:") || starts(b"file:") {
        return true;
    }
    starts(b"data:")
        && !(starts(b"data:image/png")
            || starts(b"data:image/gif")
            || starts(b"data:image/jpeg")
            || starts(b"data:image/webp"))
}

/// cmark-style URL output: decode character references, then
/// percent-encode everything outside the URL-safe set
pub(crate) fn encode_dest(out: &mut String, s: &[u8]) {
    let mut i = 0;
    while i < s.len() {
        // a run of bytes that go out as they are (all ASCII), copied whole
        let st = i;
        while i < s.len() && URL_RAW[s[i] as usize] {
            i += 1;
        }
        if i > st {
            push_run(out, &s[st..i]);
        }
        if i >= s.len() {
            break;
        }
        if s[i] == b'&' {
            if let Some((consumed, decoded)) = try_entity(&s[i..]) {
                for &b in decoded.bytes() {
                    push_url_byte(out, b);
                }
                i += consumed;
                continue;
            }
        }
        push_url_byte(out, s[i]);
        i += 1;
    }
}

/// like encode_dest, but the bytes are taken as they are: an extended autolink
/// keeps `&amp;` as written, so its `&` is escaped like any other
fn encode_dest_raw(out: &mut String, s: &[u8]) {
    let mut i = 0;
    while i < s.len() {
        let st = i;
        while i < s.len() && URL_RAW[s[i] as usize] {
            i += 1;
        }
        if i > st {
            push_run(out, &s[st..i]);
        }
        if i < s.len() {
            push_url_byte(out, s[i]);
            i += 1;
        }
    }
}

/// the bytes cmark's URL encoder leaves alone. Neither pointy bracket is one of
/// them: a bare destination may hold a `>` (`[a](x>y)`, and the definition
/// `[d]:>`) and a wrapped one may hold a `<` behind a backslash (`[a](<a\<b>)`),
/// and cmark writes `%3E` and `%3C` for both
fn is_url_safe(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+'
            | b',' | b'-' | b'.' | b'/' | b':' | b';' | b'=' | b'?' | b'@' | b'_'
            | b'~'
        )
}

/// bytes encode_dest copies verbatim: the URL-safe set without `&`, which has
/// its own handling (a character reference, or `&amp;`)
static URL_RAW: [bool; 256] = {
    let mut t = [false; 256];
    let mut b = 0;
    while b < 256 {
        let c = b as u8;
        t[b] = c != b'&'
            && (c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    b'!' | b'#' | b'$' | b'%' | b'\'' | b'(' | b')' | b'*' | b'+'
                    | b',' | b'-' | b'.' | b'/' | b':' | b';' | b'=' | b'?' | b'@' | b'_'
                    | b'~'
                ));
        b += 1;
    }
    t
};

fn push_url_byte(out: &mut String, b: u8) {
    if b == b'&' {
        // a bare & in a destination is escaped (cmark does this for every
        // href/src); only character references decoded above stay raw
        out.push_str("&amp;");
    } else if is_url_safe(b) {
        out.push(b as char);
    } else {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        out.push('%');
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 15) as usize] as char);
    }
}

/// code span content: line endings become spaces, everything else escaped
fn write_code_content(out: &mut String, content: &[u8]) {
    let mut start = 0;
    let mut k = simd_find(content, 0, NL);
    while k < content.len() {
        escape_html_to(&content[start..k], out, Esc::Raw);
        out.push(' ');
        start = k + 1;
        k = simd_find(content, start, NL);
    }
    escape_html_to(&content[start..], out, Esc::Raw);
}

fn run_len(t: &[u8], i: usize, b: u8) -> usize {
    let mut j = i;
    while j < t.len() && t[j] == b {
        j += 1;
    }
    j - i
}

/// `[A-Za-z][A-Za-z0-9.+-]{1,31}:` per the URI autolink grammar
fn has_uri_scheme(s: &[u8]) -> bool {
    if s.is_empty() || !s[0].is_ascii_alphabetic() {
        return false;
    }
    let mut i = 1;
    while i < s.len() && i < 32 && (s[i].is_ascii_alphanumeric() || matches!(s[i], b'.' | b'+' | b'-'))
    {
        i += 1;
    }
    i > 1 && i < s.len() && s[i] == b':'
}

/// a node that is plain text once rendered, with no tag at it: a delimiter run
/// that matched nothing counts, one with a pair does not
fn is_run_node(nd: &N) -> bool {
    match nd.k {
        Kind::Text | Kind::Esc | Kind::Open => true,
        Kind::Delim => nd.flags & F_SPAN == 0 && nd.e == NO_NEXT,
        _ => false,
    }
}

#[cfg(test)]
mod simd_tests {
    use super::{simd_find, simd_find_not, simd_find_stop};

    // the simd scanners are checked against the obvious byte loop at every
    // length and offset around the 16-byte block edges

    #[test]
    fn url_raw_table_is_the_url_safe_set_without_ampersand() {
        for b in 0..=255u8 {
            assert_eq!(super::URL_RAW[b as usize], super::is_url_safe(b) && b != b'&', "byte {b}");
        }
    }

    #[test]
    fn push_run_copies_every_length_and_keeps_what_was_there() {
        for len in 0..=70usize {
            let src: Vec<u8> = (0..len).map(|k| b'a' + (k % 26) as u8).collect();
            for pre in [0usize, 1, 5, 33] {
                let mut out = "x".repeat(pre);
                super::push_run(&mut out, &src);
                super::push_run(&mut out, &src[..len / 2]);
                let want = format!("{}{}{}", "x".repeat(pre), String::from_utf8_lossy(&src), String::from_utf8_lossy(&src[..len / 2]));
                assert_eq!(out, want, "len {len} pre {pre}");
            }
        }
        // multibyte text split at ASCII stays valid
        let mut out = String::new();
        super::push_run(&mut out, "caf\u{e9} \u{4e16}\u{754c}".as_bytes());
        assert_eq!(out, "caf\u{e9} \u{4e16}\u{754c}");
    }

    #[test]
    fn simd_find_matches_the_byte_loop_at_every_boundary() {
        const SET: [u8; 3] = *b"*_<";
        for len in 0..=70usize {
            for hit in 0..=len {
                // hit == len means no needle at all
                let mut s = vec![b'a'; len];
                if hit < len {
                    s[hit] = SET[hit % 3];
                }
                // a hit before `from` must be ignored
                for from in 0..=len {
                    let want_find = (from..len).find(|&k| SET.contains(&s[k])).unwrap_or(len);
                    assert_eq!(simd_find(&s, from, SET), want_find, "find len {len} hit {hit} from {from}");
                    let want_not = (from..len).find(|&k| !SET.contains(&s[k])).unwrap_or(len);
                    assert_eq!(simd_find_not(&s, from, SET), want_not, "find_not len {len} hit {hit} from {from}");
                }
            }
        }
        // needles anywhere in the last partial block, several at once
        for len in 16..=48usize {
            let s: Vec<u8> = (0..len).map(|k| if k % 5 == 0 { b'*' } else { b'x' }).collect();
            for from in 0..=len {
                let want = (from..len).find(|&k| s[k] == b'*').unwrap_or(len);
                assert_eq!(simd_find(&s, from, *b"*"), want);
            }
        }
    }

    #[test]
    fn simd_find_stop_matches_the_byte_loop_at_every_boundary() {
        // stop bytes: the needle and control bytes; near-misses must NOT
        // stop, and they sit exactly on the edges of the signed-compare
        // trick (0x20/0x21 straddle the 0x20 test, 0x7f/0x80 straddle the
        // sign flip, 0xa0 flips to the compare threshold itself,
        // 0x3d/0x3f/0xbe are the needle plus and minus one, raw and flipped)
        const NEEDLE: u8 = b'>';
        for len in 0..=70usize {
            for hit in 0..=len {
                for c in [NEEDLE, 0x00, b'\n', 0x1f, 0x20, 0x21, 0x3d, 0x3f, 0x7f, 0x80, 0xa0, 0xbe, 0xff] {
                    // hit == len means no special byte at all
                    let mut s = vec![b'a'; len];
                    if hit < len {
                        s[hit] = c;
                    }
                    for from in 0..=len {
                        let want = (from..len)
                            .find(|&k| s[k] == NEEDLE || s[k] <= 0x20)
                            .unwrap_or(len);
                        assert_eq!(
                            simd_find_stop(&s, from, NEEDLE),
                            want,
                            "stop len {len} byte {c:#04x} hit {hit} from {from}"
                        );
                    }
                }
            }
        }
        // needle and control bytes interleaved in the last partial block,
        // which this scan has no overlapping tail load for
        for len in 16..=48usize {
            let s: Vec<u8> = (0..len)
                .map(|k| match k % 5 {
                    0 => NEEDLE,
                    3 => b'\n',
                    _ => b'x',
                })
                .collect();
            for from in 0..=len {
                let want = (from..len)
                    .find(|&k| s[k] == NEEDLE || s[k] <= 0x20)
                    .unwrap_or(len);
                assert_eq!(simd_find_stop(&s, from, NEEDLE), want, "mixed len {len} from {from}");
            }
        }
    }
}

