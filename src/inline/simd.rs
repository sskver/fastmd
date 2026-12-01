//! byte scans: the first (or first non-matching) byte of a set, SSE2 on x86_64 and scalar elsewhere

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

pub(super) const ESC_SET: [u8; 4] = *b"&<>\"";

pub(super) const NL: [u8; 1] = *b"\n";

pub(super) const RP: [u8; 1] = *b")";

pub(super) const LT: [u8; 1] = *b"<";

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
