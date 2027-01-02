//! Sixteen, eight or four cells at once. A kernel is written once for any
//! width, and [`wide!`] picks the widest that the processor has. No version
//! fuses a product with a sum, so all of them give the same bits.

/// One width. Everything here needs the instructions it is made of.
pub trait Lanes: Copy {
    const N: usize;
    type V: Copy;
    type M: Copy;
    /// # Safety
    /// Target features for `Self` must be enabled and `p` must be valid for unaligned reads of `Self::N` contiguous `f32` values.
    // SAFETY: trait contract requires CPU target features for `Self` and `p` valid for `Self::N` `f32` reads.
    unsafe fn load(p: *const f32) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled and `p` must be valid for unaligned writes of `Self::N` contiguous `f32` values.
    // SAFETY: trait contract requires CPU target features for `Self` and `p` valid for `Self::N` `f32` writes.
    unsafe fn store(p: *mut f32, v: Self::V);
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn splat(v: f32) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn add(a: Self::V, b: Self::V) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn sub(a: Self::V, b: Self::V) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn mul(a: Self::V, b: Self::V) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn div(a: Self::V, b: Self::V) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn min(a: Self::V, b: Self::V) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn max(a: Self::V, b: Self::V) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn above(a: Self::V, b: Self::V) -> Self::M;
    /// `a` where the mask is set and `b` elsewhere.
    ///
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn pick(m: Self::M, a: Self::V, b: Self::V) -> Self::V;
    /// # Safety
    /// Target features for `Self` must be enabled.
    // SAFETY: trait contract requires CPU target features for `Self`.
    unsafe fn any(m: Self::M) -> bool;
}

#[cfg(target_arch = "x86_64")]
pub use x86::*;
#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::Lanes;
    use std::arch::x86_64::*;

    macro_rules! lanes {
        ($name:ident, $n:literal, $v:ty, $m:ty, $load:ident, $store:ident, $splat:ident, $add:ident, $sub:ident, $mul:ident, $div:ident,
         $min:ident, $max:ident, |$a:ident, $b:ident| $above:expr, |$k:ident, $c:ident, $d:ident| $pick:expr, |$e:ident| $any:expr) => {
            #[derive(Clone, Copy)]
            pub struct $name;
            impl Lanes for $name {
                const N: usize = $n;
                type V = $v;
                type M = $m;
                // SAFETY: caller guarantees `$name` target features are enabled and `p` is valid for `$n` `f32` reads.
                #[inline(always)]
                unsafe fn load(p: *const f32) -> $v {
                    // SAFETY: `$load` performs an unaligned SIMD read; target features and pointer validity are guaranteed by caller.
                    unsafe { $load(p) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled and `p` is valid for `$n` `f32` writes.
                #[inline(always)]
                unsafe fn store(p: *mut f32, v: $v) {
                    // SAFETY: `$store` performs an unaligned SIMD write; target features and pointer validity are guaranteed by caller.
                    unsafe { $store(p, v) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn splat(v: f32) -> $v {
                    // SAFETY: `$splat` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $splat(v) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn add(a: $v, b: $v) -> $v {
                    // SAFETY: `$add` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $add(a, b) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn sub(a: $v, b: $v) -> $v {
                    // SAFETY: `$sub` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $sub(a, b) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn mul(a: $v, b: $v) -> $v {
                    // SAFETY: `$mul` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $mul(a, b) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn div(a: $v, b: $v) -> $v {
                    // SAFETY: `$div` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $div(a, b) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn min(a: $v, b: $v) -> $v {
                    // SAFETY: `$min` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $min(a, b) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn max(a: $v, b: $v) -> $v {
                    // SAFETY: `$max` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $max(a, b) }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn above($a: $v, $b: $v) -> $m {
                    // SAFETY: `$above` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $above }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn pick($k: $m, $c: $v, $d: $v) -> $v {
                    // SAFETY: `$pick` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $pick }
                }
                // SAFETY: caller guarantees `$name` target features are enabled.
                #[inline(always)]
                unsafe fn any($e: $m) -> bool {
                    // SAFETY: `$any` is a pure register intrinsic requiring `$name` target features, guaranteed by caller.
                    unsafe { $any }
                }
            }
        };
    }
    lanes!(
        Sixteen,
        16,
        __m512,
        __mmask16,
        _mm512_loadu_ps,
        _mm512_storeu_ps,
        _mm512_set1_ps,
        _mm512_add_ps,
        _mm512_sub_ps,
        _mm512_mul_ps,
        _mm512_div_ps,
        _mm512_min_ps,
        _mm512_max_ps,
        |a, b| _mm512_cmp_ps_mask::<_CMP_GT_OQ>(a, b),
        |m, a, b| _mm512_mask_blend_ps(m, b, a),
        |m| _mm512_kortestz(m, m) == 0
    );
    lanes!(
        Eight,
        8,
        __m256,
        __m256,
        _mm256_loadu_ps,
        _mm256_storeu_ps,
        _mm256_set1_ps,
        _mm256_add_ps,
        _mm256_sub_ps,
        _mm256_mul_ps,
        _mm256_div_ps,
        _mm256_min_ps,
        _mm256_max_ps,
        |a, b| _mm256_cmp_ps::<_CMP_GT_OQ>(a, b),
        |m, a, b| _mm256_blendv_ps(b, a, m),
        |m| _mm256_movemask_ps(m) != 0
    );
    lanes!(
        Four,
        4,
        __m128,
        __m128,
        _mm_loadu_ps,
        _mm_storeu_ps,
        _mm_set1_ps,
        _mm_add_ps,
        _mm_sub_ps,
        _mm_mul_ps,
        _mm_div_ps,
        _mm_min_ps,
        _mm_max_ps,
        |a, b| _mm_cmpgt_ps(a, b),
        |m, a, b| _mm_or_ps(_mm_and_ps(m, a), _mm_andnot_ps(m, b)),
        |m| _mm_movemask_ps(m) != 0
    );
}

#[cfg(not(target_arch = "x86_64"))]
pub use plain::*;
#[cfg(not(target_arch = "x86_64"))]
mod plain {
    use super::Lanes;
    /// For processors without a version of their own. The compiler makes
    /// vectors of it where it can.
    #[derive(Clone, Copy)]
    pub struct Four;
    pub type Eight = Four;
    pub type Sixteen = Four;
    macro_rules! map {
        ($a:ident, $b:ident, $f:expr) => {{
            let f = $f;
            std::array::from_fn(|i| f($a[i], $b[i]))
        }};
    }
    impl Lanes for Four {
        const N: usize = 4;
        type V = [f32; 4];
        type M = [bool; 4];
        // SAFETY: caller guarantees `p` is valid for 4 contiguous `f32` reads.
        #[inline(always)]
        unsafe fn load(p: *const f32) -> [f32; 4] {
            // SAFETY: `p` is valid for unaligned read of `[f32; 4]` by `Lanes::load` contract.
            unsafe { p.cast::<[f32; 4]>().read_unaligned() }
        }
        // SAFETY: caller guarantees `p` is valid for 4 contiguous `f32` writes.
        #[inline(always)]
        unsafe fn store(p: *mut f32, v: [f32; 4]) {
            // SAFETY: `p` is valid for unaligned write of `[f32; 4]` by `Lanes::store` contract.
            unsafe { p.cast::<[f32; 4]>().write_unaligned(v) }
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn splat(v: f32) -> [f32; 4] {
            [v; 4]
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn add(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            map!(a, b, |a, b| a + b)
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn sub(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            map!(a, b, |a, b| a - b)
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            map!(a, b, |a, b| a * b)
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn div(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            map!(a, b, |a, b| a / b)
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn min(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            map!(a, b, |a, b| if a < b { a } else { b })
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn max(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            map!(a, b, |a, b| if a > b { a } else { b })
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn above(a: [f32; 4], b: [f32; 4]) -> [bool; 4] {
            map!(a, b, |a: f32, b: f32| a > b)
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn pick(m: [bool; 4], a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            std::array::from_fn(|i| if m[i] { a[i] } else { b[i] })
        }
        // SAFETY: scalar fallback requires no special target features.
        #[inline(always)]
        unsafe fn any(m: [bool; 4]) -> bool {
            m.iter().any(|m| *m)
        }
    }
}

/// Writes a function that runs a kernel, `fn kernel<S: Lanes>(..)`, for the
/// widest lanes at hand. `most` says how wide they may be.
macro_rules! wide {
    ($(#[$doc:meta])* $see:vis fn $name:ident($($arg:ident: $kind:ty),* $(,)?) = $inner:ident, $most:expr) => {
        $(#[$doc])*
        #[inline]
        $see fn $name($($arg: $kind),*) {
            use $crate::whitewater::lanes::*;
            #[cfg(target_arch = "x86_64")]
            {
                // SAFETY: caller must detect avx512f/vl/dq/bw and uphold `$inner::<Sixteen>`'s memory and divisibility preconditions.
                #[target_feature(enable = "avx512f,avx512vl,avx512dq,avx512bw")]
                unsafe fn sixteen($($arg: $kind),*) {
                    // SAFETY: avx512f/vl/dq/bw are enabled here; remaining preconditions are forwarded from caller.
                    unsafe { $inner::<Sixteen>($($arg),*) }
                }
                // SAFETY: caller must detect avx2 (implying avx) and uphold `$inner::<Eight>`'s memory and divisibility preconditions.
                #[target_feature(enable = "avx,avx2")]
                unsafe fn eight($($arg: $kind),*) {
                    // SAFETY: avx and avx2 are enabled here; remaining preconditions are forwarded from caller.
                    unsafe { $inner::<Eight>($($arg),*) }
                }
                if $most >= 16 && is_x86_feature_detected!("avx512f") && is_x86_feature_detected!("avx512vl")
                    && is_x86_feature_detected!("avx512dq") && is_x86_feature_detected!("avx512bw") {
                    // SAFETY: avx512f/vl/dq/bw detected and `$most >= 16`; relies on caller upholding `$inner`'s memory and lane-divisibility preconditions.
                    return unsafe { sixteen($($arg),*) };
                }
                if $most >= 8 && is_x86_feature_detected!("avx2") {
                    // SAFETY: avx2 (and therefore avx) detected and `$most >= 8`; relies on caller upholding `$inner`'s memory and lane-divisibility preconditions.
                    return unsafe { eight($($arg),*) };
                }
            }
            // SAFETY: SSE is baseline on x86_64 and `Four` is scalar elsewhere; relies on caller upholding `$inner`'s memory and lane-divisibility preconditions.
            unsafe { $inner::<Four>($($arg),*) }
        }
    };
}
pub(crate) use wide;
