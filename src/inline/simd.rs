//! byte scans: the first (or first non-matching) byte of a set, SSE2 on x86_64 and wasm32 with
//! simd128, scalar elsewhere

/// the 4 to 15 bytes `s[i..n]` in one vector without reading past them: two
/// overlapping loads of `h` bytes (8, or 4 under 8 bytes), the head `s[i..i+h]`
/// in lanes `0..h` and the tail `s[n-h..n]` in lanes `h..2h`, the rest zero.
/// short text runs between delimiters are common, and this replaces their
/// byte loop with one classify
///
/// SAFETY: needs `i + 4 <= n <= s.len()` and `n - i < 16`
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
#[inline(always)]
unsafe fn load_short(s: &[u8], i: usize, n: usize) -> (super::sse::__m128i, usize) {
    use super::sse::*;
    let p = s.as_ptr();
    if n - i >= 8 {
        let a = std::ptr::read_unaligned(p.add(i) as *const u64);
        let b = std::ptr::read_unaligned(p.add(n - 8) as *const u64);
        (_mm_set_epi64x(b as i64, a as i64), 8)
    } else {
        let a = std::ptr::read_unaligned(p.add(i) as *const u32);
        let b = std::ptr::read_unaligned(p.add(n - 4) as *const u32);
        (_mm_set_epi32(0, 0, b as i32, a as i32), 4)
    }
}

/// the index in `s` of the first set bit of a `load_short` mask, or `n`
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
#[inline(always)]
fn short_hit(bits: u32, i: usize, n: usize, h: usize) -> usize {
    let bits = bits & ((1u32 << (2 * h)) - 1);
    if bits == 0 {
        return n;
    }
    let t = bits.trailing_zeros() as usize;
    // lane h + j holds s[n - h + j]; written so no step goes below zero (n can be under 2h)
    if t < h { i + t } else { n - h + (t - h) }
}

/// index of the first byte equal to any of `needles` at or after `from`,
/// or `s.len()`; SSE2 on x86_64 (baseline there, no runtime detection),
/// scalar elsewhere
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
#[inline]
pub(crate) fn simd_find<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    use super::sse::*;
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
        // slices under 16 bytes take the overlapping short loads, and only
        // the last 1 to 3 bytes keep the byte loop below
        if i + 4 <= n && n < 16 {
            let (ch, h) = load_short(s, i, n);
            return short_hit(_mm_movemask_epi8(classify(ch)) as u32, i, n, h);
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

/// which of the bytes `s[i..i + 32]` (fewer at the end of `s`) are any of `needles`, bit k for
/// `s[i + k]`
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
#[inline(always)]
pub(crate) fn simd_mask32<const N: usize>(s: &[u8], i: usize, needles: [u8; N]) -> u32 {
    use super::sse::*;
    let s = &s[i..];
    let n = s.len();
    let p = s.as_ptr();
    // SAFETY: sse2 is baseline, and each load is inside `s` by the length test before it
    unsafe {
        let classify = |ch: __m128i| -> u32 {
            let mut m = _mm_setzero_si128();
            for b in needles {
                m = _mm_or_si128(m, _mm_cmpeq_epi8(ch, _mm_set1_epi8(b as i8)));
            }
            _mm_movemask_epi8(m) as u32
        };
        if n >= 16 {
            // two loads, the second one ending at the end of `s` if that is under 32 bytes away
            let at = (n - 16).min(16);
            let a = classify(_mm_loadu_si128(p as *const __m128i));
            let b = classify(_mm_loadu_si128(p.add(at) as *const __m128i));
            return a | b << at;
        }
        if n >= 4 {
            let (ch, h) = load_short(s, 0, n);
            let bits = classify(ch);
            return bits & ((1 << h) - 1) | (bits >> h & ((1 << h) - 1)) << (n - h);
        }
    }
    let mut m = 0;
    for (k, b) in s.iter().enumerate() {
        m |= u32::from(needles.contains(b)) << k;
    }
    m
}

#[cfg(not(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128"))))]
#[inline(always)]
pub(crate) fn simd_mask32<const N: usize>(s: &[u8], i: usize, needles: [u8; N]) -> u32 {
    mask32_portable(s, i, needles)
}

/// `simd_mask32` 8 bytes at a time in a u64, also built for the tests so x86_64 checks it too
#[cfg(any(test, not(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))))]
#[inline(always)]
pub(super) fn mask32_portable<const N: usize>(s: &[u8], i: usize, needles: [u8; N]) -> u32 {
    let s = &s[i..s.len().min(i + 32)];
    const LO: u64 = 0x0101_0101_0101_0101;
    const M7: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    let mut m = 0;
    let mut k = 0;
    while k + 8 <= s.len() {
        let v = u64::from_le_bytes(s[k..k + 8].try_into().unwrap());
        let mut hits = 0u64;
        for n in needles {
            let x = v ^ (LO * n as u64);
            hits |= !(((x & M7) + M7) | x | M7);
        }
        // the top bit of each byte, gathered into the low 8
        m |= (((hits >> 7).wrapping_mul(0x0102_0408_1020_4080) >> 56) as u32) << k;
        k += 8;
    }
    while k < s.len() {
        m |= u32::from(needles.contains(&s[k])) << k;
        k += 1;
    }
    m
}

/// simd_find for a long slice (the whole-input scan), 64 bytes per step
/// with avx2
#[inline]
pub(crate) fn find_long<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    #[cfg(target_arch = "x86_64")]
    if s.len() >= from + 64 && std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: avx2 was detected just above
        return unsafe { find_eq_avx2(s, from, needles) };
    }
    simd_find(s, from, needles)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn find_eq_avx2<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    use std::arch::x86_64::*;
    let n = s.len();
    let p = s.as_ptr();
    let mut i = from;
    let vs: [__m256i; N] = std::array::from_fn(|k| _mm256_set1_epi8(needles[k] as i8));
    let hit = |v: __m256i| -> __m256i {
        let mut m = _mm256_cmpeq_epi8(v, vs[0]);
        let mut k = 1;
        while k < N {
            m = _mm256_or_si256(m, _mm256_cmpeq_epi8(v, vs[k]));
            k += 1;
        }
        m
    };
    while i + 64 <= n {
        let a = hit(_mm256_loadu_si256(p.add(i) as *const __m256i));
        let b = hit(_mm256_loadu_si256(p.add(i + 32) as *const __m256i));
        if _mm256_testz_si256(_mm256_or_si256(a, b), _mm256_or_si256(a, b)) == 0 {
            let lo = _mm256_movemask_epi8(a) as u32 as u64;
            let hi = _mm256_movemask_epi8(b) as u32 as u64;
            return i + (lo | hi << 32).trailing_zeros() as usize;
        }
        i += 64;
    }
    while i + 32 <= n {
        let bits = _mm256_movemask_epi8(hit(_mm256_loadu_si256(p.add(i) as *const __m256i))) as u32;
        if bits != 0 {
            return i + bits.trailing_zeros() as usize;
        }
        i += 32;
    }
    if i < n {
        // callers have at least 64 bytes: the last 32 again, scanned part masked off
        let base = n - 32;
        let bits = _mm256_movemask_epi8(hit(_mm256_loadu_si256(p.add(base) as *const __m256i))) as u32 & (u32::MAX << (i - base));
        return if bits != 0 { base + bits.trailing_zeros() as usize } else { n };
    }
    n
}

/// the inline scanner's byte classes as the two tables of a nibble lookup
/// (byte b is in a class when bit k of `lo[b & 15] & hi[b >> 4]` is set):
/// bits 0-5 are SCAN_SET, one bit per high nibble (0 newline, 2 `!*`,
/// 3 `<`, 5 `[\\]_`, 6 `` ` ``, 7 `~`); bit 6 is `&` and `"` and bit 7 is `>`,
/// the bytes escape_html_to rewrites that are not scanner stops
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
const TEXT_LUT: (u128, u128) = {
    let set = super::scan::SCAN_SET;
    let mut lo = [0u8; 16];
    let mut hi = [0u8; 16];
    let mut k = 0;
    while k < set.len() {
        let b = set[k];
        let bit = 1u8 << match b >> 4 {
            0 => 0,
            2 => 1,
            3 => 2,
            5 => 3,
            6 => 4,
            7 => 5,
            _ => panic!("SCAN_SET byte outside the table"),
        };
        hi[(b >> 4) as usize] |= bit;
        lo[(b & 15) as usize] |= bit;
        k += 1;
    }
    let esc = *b"&\">";
    let mut k = 0;
    while k < esc.len() {
        let b = esc[k];
        let bit = if b >> 4 == 2 { 0x40 } else { 0x80 };
        hi[(b >> 4) as usize] |= bit;
        lo[(b & 15) as usize] |= bit;
        k += 1;
    }
    (u128::from_le_bytes(lo), u128::from_le_bytes(hi))
};

/// the scanner's text search: the first SCAN_SET byte at or after `from`
/// (PLAIN: the first INLINE_SET byte, or a newline right after a space or a
/// tab), and whether a byte escape_html_to would rewrite (`&` `"` `>`) comes
/// before it. one table lookup per byte answers both. `None` without avx2.
/// a PLAIN scan starts at 0 (the newline rule looks back one byte)
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn find_text<const PLAIN: bool>(s: &[u8], from: usize) -> Option<(usize, bool)> {
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: avx2 was detected just above
        Some(unsafe { find_text_avx2::<PLAIN>(s, from) })
    } else {
        None
    }
}

#[cfg(not(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128"))))]
#[inline]
pub(crate) fn find_text<const PLAIN: bool>(_s: &[u8], _from: usize) -> Option<(usize, bool)> {
    None
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn find_text_avx2<const PLAIN: bool>(s: &[u8], from: usize) -> (usize, bool) {
    use std::arch::x86_64::*;
    debug_assert!(!PLAIN || from == 0);
    let n = s.len();
    let p = s.as_ptr();
    let mut i = from;
    let (lo, hi) = TEXT_LUT;
    // newline is a stop of its own only outside PLAIN
    let stop_bits: i8 = if PLAIN { 0x3e } else { 0x3f };
    let lo16 = _mm_set_epi64x((lo >> 64) as i64, lo as i64);
    let hi16 = _mm_set_epi64x((hi >> 64) as i64, hi as i64);
    let nib16 = _mm_set1_epi8(0x0f);
    let stop16 = _mm_set1_epi8(stop_bits);
    // (stop, escape, newline, space-or-tab) bits of 16 bytes
    let blk16 = |v: __m128i| -> (u32, u32, u32, u32) {
        let l = _mm_shuffle_epi8(lo16, _mm_and_si128(v, nib16));
        let h = _mm_shuffle_epi8(hi16, _mm_and_si128(_mm_srli_epi16(v, 4), nib16));
        let r = _mm_and_si128(l, h);
        let z = _mm_setzero_si128();
        let st = !(_mm_movemask_epi8(_mm_cmpeq_epi8(_mm_and_si128(r, stop16), z)) as u32) & 0xffff;
        // bit 7 of r directly, bit 6 after doubling
        let es = (_mm_movemask_epi8(r) | _mm_movemask_epi8(_mm_add_epi8(r, r))) as u32;
        if !PLAIN {
            return (st, es, 0, 0);
        }
        let nl = _mm_movemask_epi8(_mm_cmpeq_epi8(v, _mm_set1_epi8(b'\n' as i8))) as u32;
        let sp = _mm_movemask_epi8(_mm_or_si128(
            _mm_cmpeq_epi8(v, _mm_set1_epi8(b' ' as i8)),
            _mm_cmpeq_epi8(v, _mm_set1_epi8(b'\t' as i8)),
        )) as u32;
        (st, es, nl, sp)
    };
    let mut esc = 0u32;
    // the space-or-tab bit of the byte before the block
    let mut carry = 0u32;
    if i + 32 <= n {
        let lo32 = _mm256_broadcastsi128_si256(lo16);
        let hi32 = _mm256_broadcastsi128_si256(hi16);
        let nib32 = _mm256_set1_epi8(0x0f);
        let stop32 = _mm256_set1_epi8(stop_bits);
        while i + 32 <= n {
            let v = _mm256_loadu_si256(p.add(i) as *const __m256i);
            let l = _mm256_shuffle_epi8(lo32, _mm256_and_si256(v, nib32));
            let h = _mm256_shuffle_epi8(hi32, _mm256_and_si256(_mm256_srli_epi16(v, 4), nib32));
            let r = _mm256_and_si256(l, h);
            let z = _mm256_setzero_si256();
            let mut st = !(_mm256_movemask_epi8(_mm256_cmpeq_epi8(_mm256_and_si256(r, stop32), z)) as u32);
            let es = (_mm256_movemask_epi8(r) | _mm256_movemask_epi8(_mm256_add_epi8(r, r))) as u32;
            if PLAIN {
                let nl = _mm256_movemask_epi8(_mm256_cmpeq_epi8(v, _mm256_set1_epi8(b'\n' as i8))) as u32;
                let sp = _mm256_movemask_epi8(_mm256_or_si256(
                    _mm256_cmpeq_epi8(v, _mm256_set1_epi8(b' ' as i8)),
                    _mm256_cmpeq_epi8(v, _mm256_set1_epi8(b'\t' as i8)),
                )) as u32;
                st |= nl & (sp << 1 | carry);
                carry = sp >> 31;
            }
            if st != 0 {
                let k = st.trailing_zeros();
                return (i + k as usize, (esc | es & ((1u32 << k) - 1)) != 0);
            }
            esc |= es;
            i += 32;
        }
    }
    while i + 16 <= n {
        let (mut st, es, nl, sp) = blk16(_mm_loadu_si128(p.add(i) as *const __m128i));
        if PLAIN {
            st |= nl & (sp << 1 | carry);
            carry = sp >> 15;
        }
        if st != 0 {
            let k = st.trailing_zeros();
            return (i + k as usize, (esc | es & ((1u32 << k) - 1)) != 0);
        }
        esc |= es;
        i += 16;
    }
    if i < n && n >= 16 {
        // the last 16 bytes again, the part already scanned masked off. the
        // byte before the first unscanned one is inside the block, so the
        // newline rule needs no carry here
        let base = n - 16;
        let (mut st, es, nl, sp) = blk16(_mm_loadu_si128(p.add(base) as *const __m128i));
        if PLAIN {
            st |= nl & (sp << 1);
        }
        let valid = (0xffffu32 << (i - base)) & 0xffff;
        let st = st & valid;
        let es = es & valid;
        if st != 0 {
            let k = st.trailing_zeros();
            return (base + k as usize, (esc | es & ((1u32 << k) - 1)) != 0);
        }
        return (n, (esc | es) != 0);
    }
    while i < n {
        let b = *p.add(i);
        let r = (lo >> ((b & 15) * 8)) as u8 & (hi >> ((b >> 4) * 8)) as u8;
        if r & stop_bits as u8 != 0 || PLAIN && b == b'\n' && i > 0 && matches!(*p.add(i - 1), b' ' | b'\t') {
            return (i, esc != 0);
        }
        esc |= (r & 0xc0) as u32;
        i += 1;
    }
    (n, esc != 0)
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[inline]
pub(crate) fn find_text<const PLAIN: bool>(s: &[u8], from: usize) -> Option<(usize, bool)> {
    // SAFETY: simd128 is on for the crate, and find_text_wasm keeps its loads inside `s`
    Some(unsafe { find_text_wasm::<PLAIN>(s, from) })
}

/// the scanner's text search on wasm32 with simd128: the algorithm of
/// `find_text_avx2`, 16 bytes at a time, `i8x16_swizzle` standing in for the
/// byte shuffle and `u8x16_shr` giving the high nibbles directly
///
/// SAFETY: every load stays inside `s`: the block loops read 16 bytes at
/// `i + 16 <= n` and at `n - 16`, the byte loop one at a time
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
unsafe fn find_text_wasm<const PLAIN: bool>(s: &[u8], from: usize) -> (usize, bool) {
    use super::sse::*;
    use core::arch::wasm32::{i8x16_add, i8x16_swizzle, u8x16_shr};
    debug_assert!(!PLAIN || from == 0);
    let n = s.len();
    let p = s.as_ptr();
    let mut i = from;
    let (lo, hi) = TEXT_LUT;
    // newline is a stop of its own only outside PLAIN
    let stop_bits: i8 = if PLAIN { 0x3e } else { 0x3f };
    let lo16 = _mm_set_epi64x((lo >> 64) as i64, lo as i64);
    let hi16 = _mm_set_epi64x((hi >> 64) as i64, hi as i64);
    let nib16 = _mm_set1_epi8(0x0f);
    let stop16 = _mm_set1_epi8(stop_bits);
    // (stop, escape, newline, space-or-tab) bits of 16 bytes
    let blk16 = |v: __m128i| -> (u32, u32, u32, u32) {
        let l = i8x16_swizzle(lo16, _mm_and_si128(v, nib16));
        let h = i8x16_swizzle(hi16, u8x16_shr(v, 4));
        let r = _mm_and_si128(l, h);
        let z = _mm_setzero_si128();
        let st = !(_mm_movemask_epi8(_mm_cmpeq_epi8(_mm_and_si128(r, stop16), z)) as u32) & 0xffff;
        // bit 7 of r directly, bit 6 after doubling
        let es = (_mm_movemask_epi8(r) | _mm_movemask_epi8(i8x16_add(r, r))) as u32;
        if !PLAIN {
            return (st, es, 0, 0);
        }
        let nl = _mm_movemask_epi8(_mm_cmpeq_epi8(v, _mm_set1_epi8(b'\n' as i8))) as u32;
        let sp = _mm_movemask_epi8(_mm_or_si128(
            _mm_cmpeq_epi8(v, _mm_set1_epi8(b' ' as i8)),
            _mm_cmpeq_epi8(v, _mm_set1_epi8(b'\t' as i8)),
        )) as u32;
        (st, es, nl, sp)
    };
    let mut esc = 0u32;
    // the space-or-tab bit of the byte before the block
    let mut carry = 0u32;
    while i + 16 <= n {
        let (mut st, es, nl, sp) = blk16(_mm_loadu_si128(p.add(i) as *const __m128i));
        if PLAIN {
            st |= nl & (sp << 1 | carry);
            carry = sp >> 15;
        }
        if st != 0 {
            let k = st.trailing_zeros();
            return (i + k as usize, (esc | es & ((1u32 << k) - 1)) != 0);
        }
        esc |= es;
        i += 16;
    }
    if i < n && n >= 16 {
        // the last 16 bytes again, the part already scanned masked off. the
        // byte before the first unscanned one is inside the block, so the
        // newline rule needs no carry here
        let base = n - 16;
        let (mut st, es, nl, sp) = blk16(_mm_loadu_si128(p.add(base) as *const __m128i));
        if PLAIN {
            st |= nl & (sp << 1);
        }
        let valid = (0xffffu32 << (i - base)) & 0xffff;
        let st = st & valid;
        let es = es & valid;
        if st != 0 {
            let k = st.trailing_zeros();
            return (base + k as usize, (esc | es & ((1u32 << k) - 1)) != 0);
        }
        return (n, (esc | es) != 0);
    }
    while i < n {
        let b = *p.add(i);
        let r = (lo >> ((b & 15) * 8)) as u8 & (hi >> ((b >> 4) * 8)) as u8;
        if r & stop_bits as u8 != 0 || PLAIN && b == b'\n' && i > 0 && matches!(*p.add(i - 1), b' ' | b'\t') {
            return (i, esc != 0);
        }
        esc |= (r & 0xc0) as u32;
        i += 1;
    }
    (n, esc != 0)
}

#[cfg(not(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128"))))]
#[inline]
pub(crate) fn simd_find<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    let mut i = from;
    const LO: u64 = 0x0101_0101_0101_0101;
    const M7: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    while i + 8 <= s.len() {
        let v = u64::from_le_bytes(s[i..i + 8].try_into().unwrap());
        let mut hits = 0u64;
        for n in needles {
            let x = v ^ (LO * n as u64);
            // exact: high bit set in each byte of x that is zero
            hits |= !(((x & M7) + M7) | x | M7);
        }
        if hits != 0 {
            return i + (hits.trailing_zeros() as usize >> 3);
        }
        i += 8;
    }
    while i < s.len() {
        let b = s[i];
        let mut hit = false;
        for n in needles {
            hit |= b == n;
        }
        if hit {
            return i;
        }
        i += 1;
    }
    s.len()
}

/// like simd_find but looks for the first byte NOT in the set
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
#[inline]
pub(crate) fn simd_find_not<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    use super::sse::*;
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
        if i + 4 <= n && n < 16 {
            let (ch, h) = load_short(s, i, n);
            let mut m = _mm_cmpeq_epi8(ch, vs[0]);
            let mut k = 1;
            while k < N {
                m = _mm_or_si128(m, _mm_cmpeq_epi8(ch, vs[k]));
                k += 1;
            }
            return short_hit(!(_mm_movemask_epi8(m) as u32), i, n, h);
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

#[cfg(not(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128"))))]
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

pub(super) const ESC_SET: [u8; 4] = *b"&<>\"";

/// ESC_SET plus newline, the bytes code span content rewrites
pub(super) const CODE_SET: [u8; 5] = *b"&<>\"\n";

pub(super) const RP: [u8; 1] = *b")";

pub(super) const LT: [u8; 1] = *b"<";

/// first byte equal to `needle` or at or below 0x20, the terminator set
/// of an autolink scan; a monotone cursor over this turns the scan from
/// O(rest of input) per '<' into O(1) amortized
#[cfg(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128")))]
#[inline]
pub(crate) fn simd_find_stop(s: &[u8], from: usize, needle: u8) -> usize {
    use super::sse::*;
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

#[cfg(not(any(target_arch = "x86_64", all(target_arch = "wasm32", target_feature = "simd128"))))]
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
