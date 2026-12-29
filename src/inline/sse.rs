//! the SSE2 intrinsics the byte scans use, under the names they carry on
//! x86_64, so one copy of the scans runs there and on wasm32 with simd128;
//! empty without either, where the scalar scans are used

#[cfg(target_arch = "x86_64")]
pub(crate) use std::arch::x86_64::{
    __m128i, _mm_and_si128, _mm_cmpeq_epi8, _mm_cmpgt_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_or_si128,
    _mm_set1_epi8, _mm_set_epi32, _mm_set_epi64x, _mm_setzero_si128, _mm_xor_si128,
};

/// the same names on wasm32's 128 bit vectors. the intrinsics need simd128,
/// which the cfg on this module is: the crate is built with it
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
mod wasm {
    use core::arch::wasm32::*;

    #[allow(non_camel_case_types)] // the SSE name, so the scans read the same on both targets
    pub(crate) type __m128i = v128;

    /// SAFETY: simd128 is on for the crate, and `p` must be valid for 16 byte reads
    #[inline(always)]
    pub(crate) unsafe fn _mm_loadu_si128(p: *const __m128i) -> __m128i {
        v128_load(p)
    }

    /// SAFETY: simd128 is on for the crate
    #[inline(always)]
    pub(crate) unsafe fn _mm_set1_epi8(b: i8) -> __m128i {
        i8x16_splat(b)
    }

    /// SAFETY: simd128 is on for the crate
    #[inline(always)]
    pub(crate) unsafe fn _mm_cmpeq_epi8(a: __m128i, b: __m128i) -> __m128i {
        i8x16_eq(a, b)
    }

    /// SAFETY: simd128 is on for the crate
    #[inline(always)]
    pub(crate) unsafe fn _mm_cmpgt_epi8(a: __m128i, b: __m128i) -> __m128i {
        i8x16_gt(a, b)
    }

    /// SAFETY: simd128 is on for the crate
    #[inline(always)]
    pub(crate) unsafe fn _mm_or_si128(a: __m128i, b: __m128i) -> __m128i {
        v128_or(a, b)
    }

    /// SAFETY: simd128 is on for the crate
    #[inline(always)]
    pub(crate) unsafe fn _mm_and_si128(a: __m128i, b: __m128i) -> __m128i {
        v128_and(a, b)
    }

    /// SAFETY: simd128 is on for the crate
    #[inline(always)]
    pub(crate) unsafe fn _mm_xor_si128(a: __m128i, b: __m128i) -> __m128i {
        v128_xor(a, b)
    }

    /// SAFETY: simd128 is on for the crate
    #[inline(always)]
    pub(crate) unsafe fn _mm_setzero_si128() -> __m128i {
        i8x16_splat(0)
    }

    /// SAFETY: simd128 is on for the crate
    #[inline(always)]
    pub(crate) unsafe fn _mm_movemask_epi8(a: __m128i) -> i32 {
        i8x16_bitmask(a) as i32
    }

    /// SAFETY: simd128 is on for the crate. SSE takes the high lane first,
    /// wasm's i64x2 the low one
    #[inline(always)]
    pub(crate) unsafe fn _mm_set_epi64x(hi: i64, lo: i64) -> __m128i {
        i64x2(lo, hi)
    }

    /// SAFETY: simd128 is on for the crate. SSE takes the high lane first,
    /// wasm's i32x4 the low one
    #[inline(always)]
    pub(crate) unsafe fn _mm_set_epi32(e3: i32, e2: i32, e1: i32, e0: i32) -> __m128i {
        i32x4(e0, e1, e2, e3)
    }
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
pub(crate) use wasm::*;
