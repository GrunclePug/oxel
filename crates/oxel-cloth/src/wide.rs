//! Eight numbers at once. A processor with AVX does them in one go, any other
//! one after the other, and both get the same bits: only operations that are
//! exact to the last bit are here, and nothing is fused.
#![expect(
    unsafe_code,
    reason = "vector instructions, called only where the processor has them"
)]
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

pub const N: usize = 8;

/// An array of 2, 3, 4 or 8, written out. The closures of `map` and `from_fn` become
/// functions of their own where they are large, and those are not made for AVX.
macro_rules! each {
    (2, $k:ident => $e:expr) => { [each!(@ 0 $k $e), each!(@ 1 $k $e)] };
    (3, $k:ident => $e:expr) => { [each!(@ 0 $k $e), each!(@ 1 $k $e), each!(@ 2 $k $e)] };
    (4, $k:ident => $e:expr) => {
        [each!(@ 0 $k $e), each!(@ 1 $k $e), each!(@ 2 $k $e), each!(@ 3 $k $e)]
    };
    (8, $k:ident => $e:expr) => {
        [
            each!(@ 0 $k $e), each!(@ 1 $k $e), each!(@ 2 $k $e), each!(@ 3 $k $e),
            each!(@ 4 $k $e), each!(@ 5 $k $e), each!(@ 6 $k $e), each!(@ 7 $k $e),
        ]
    };
    (@ $n:literal $k:ident $e:expr) => {{ let $k: usize = $n; $e }};
}
pub(crate) use each;

pub trait Wide:
    Copy
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
    + AddAssign
    + SubAssign
{
    fn all(x: f32) -> Self;
    fn of(x: [f32; N]) -> Self;
    fn array(self) -> [f32; N];
    /// The second where the first is not a number.
    fn min(self, o: Self) -> Self;
    fn max(self, o: Self) -> Self;
    fn root(self) -> Self;
    /// `a` where `self < o`, `b` elsewhere.
    fn below(self, o: Self, a: Self, b: Self) -> Self;
    /// Lanes below 0 as bits, also -0.
    fn signs(self) -> u32;
    /// Rows to columns.
    fn turn(rows: [Self; N]) -> [Self; N];
    /// Eight of `from`, each in a lane.
    fn four(from: &[[f32; 4]], at: &[u32; N]) -> [Self; 4];
    #[inline(always)]
    fn read(from: &[f32], at: usize) -> Self {
        Self::of(from[at..at + N].try_into().expect("one for each lane"))
    }
    #[inline(always)]
    fn write(self, to: &mut [f32], at: usize) {
        to[at..at + N].copy_from_slice(&self.array());
    }
}

#[derive(Clone, Copy)]
pub struct Plain([f32; N]);
macro_rules! plain {
    ($($t:ident $f:ident $op:tt),*) => { $(
        impl $t for Plain {
            type Output = Self;
            #[inline(always)]
            fn $f(self, o: Self) -> Self { Self(std::array::from_fn(|k| self.0[k] $op o.0[k])) }
        }
    )* };
}
plain!(Add add +, Sub sub -, Mul mul *, Div div /);
impl Wide for Plain {
    #[inline(always)]
    fn all(x: f32) -> Self {
        Self([x; N])
    }
    #[inline(always)]
    fn of(x: [f32; N]) -> Self {
        Self(x)
    }
    #[inline(always)]
    fn array(self) -> [f32; N] {
        self.0
    }
    #[inline(always)]
    fn min(self, o: Self) -> Self {
        self.below(o, self, o)
    }
    #[inline(always)]
    fn max(self, o: Self) -> Self {
        o.below(self, self, o)
    }
    #[inline(always)]
    fn root(self) -> Self {
        Self(self.0.map(f32::sqrt))
    }
    #[inline(always)]
    fn below(self, o: Self, a: Self, b: Self) -> Self {
        Self(std::array::from_fn(|k| {
            if self.0[k] < o.0[k] { a.0[k] } else { b.0[k] }
        }))
    }
    #[inline(always)]
    fn signs(self) -> u32 {
        self.0
            .iter()
            .enumerate()
            .fold(0, |m, (k, x)| m | (x.to_bits() >> 31) << k)
    }
    #[inline(always)]
    fn turn(rows: [Self; N]) -> [Self; N] {
        std::array::from_fn(|i| Self(std::array::from_fn(|j| rows[j].0[i])))
    }
    #[inline(always)]
    fn four(from: &[[f32; 4]], at: &[u32; N]) -> [Self; 4] {
        let all = at.map(|k| from[k as usize]);
        std::array::from_fn(|i| Self(all.map(|a| a[i])))
    }
}

#[cfg(target_arch = "x86_64")]
pub use x86::Avx;
#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::*;
    use std::arch::x86_64::*;

    /// Only [`with`] makes one, after it asked the processor.
    #[derive(Clone, Copy)]
    pub struct Avx(__m256);
    macro_rules! avx {
        ($($t:ident $f:ident $op:ident),*) => { $(
            impl $t for Avx {
                type Output = Self;
                #[inline(always)]
                // SAFETY: an `Avx` exists only where the processor has AVX.
                fn $f(self, o: Self) -> Self { Self(unsafe { $op(self.0, o.0) }) }
            }
        )* };
    }
    avx!(Add add _mm256_add_ps, Sub sub _mm256_sub_ps, Mul mul _mm256_mul_ps, Div div _mm256_div_ps);
    // SAFETY of all below: as above.
    impl Wide for Avx {
        #[inline(always)]
        fn all(x: f32) -> Self {
            Self(unsafe { _mm256_set1_ps(x) })
        }
        #[inline(always)]
        fn of(x: [f32; N]) -> Self {
            Self(unsafe { _mm256_loadu_ps(x.as_ptr()) })
        }
        #[inline(always)]
        fn array(self) -> [f32; N] {
            let mut out = [0.; N];
            unsafe { _mm256_storeu_ps(out.as_mut_ptr(), self.0) };
            out
        }
        #[inline(always)]
        fn min(self, o: Self) -> Self {
            Self(unsafe { _mm256_min_ps(self.0, o.0) })
        }
        #[inline(always)]
        fn max(self, o: Self) -> Self {
            Self(unsafe { _mm256_max_ps(self.0, o.0) })
        }
        #[inline(always)]
        fn root(self) -> Self {
            Self(unsafe { _mm256_sqrt_ps(self.0) })
        }
        #[inline(always)]
        fn below(self, o: Self, a: Self, b: Self) -> Self {
            Self(unsafe { _mm256_blendv_ps(b.0, a.0, _mm256_cmp_ps::<_CMP_LT_OQ>(self.0, o.0)) })
        }
        #[inline(always)]
        fn signs(self) -> u32 {
            unsafe { _mm256_movemask_ps(self.0) as u32 }
        }
        #[inline(always)]
        fn turn(r: [Self; N]) -> [Self; N] {
            unsafe {
                let low = each!(4, k => _mm256_unpacklo_ps(r[2 * k].0, r[2 * k + 1].0));
                let high = each!(4, k => _mm256_unpackhi_ps(r[2 * k].0, r[2 * k + 1].0));
                // Four columns of the upper and of the lower four rows.
                macro_rules! half {
                    ($a:expr, $b:expr) => {
                        [
                            _mm256_shuffle_ps::<0x44>(low[$a], low[$b]),
                            _mm256_shuffle_ps::<0xee>(low[$a], low[$b]),
                            _mm256_shuffle_ps::<0x44>(high[$a], high[$b]),
                            _mm256_shuffle_ps::<0xee>(high[$a], high[$b]),
                        ]
                    };
                }
                let (s, t) = (half!(0, 1), half!(2, 3));
                each!(8, k => Self(if k < 4 {
                    _mm256_permute2f128_ps::<0x20>(s[k], t[k])
                } else {
                    _mm256_permute2f128_ps::<0x31>(s[k - 4], t[k - 4])
                }))
            }
        }
        #[inline(always)]
        fn four(from: &[[f32; 4]], at: &[u32; N]) -> [Self; 4] {
            // Not closures: large ones would not be made for AVX.
            macro_rules! two {
                ($k:literal) => {
                    _mm256_insertf128_ps::<1>(
                        _mm256_castps128_ps256(_mm_loadu_ps(from[at[$k] as usize].as_ptr())),
                        _mm_loadu_ps(from[at[$k + 4] as usize].as_ptr()),
                    )
                };
            }
            unsafe {
                let (a, b, c, d) = (two!(0), two!(1), two!(2), two!(3));
                let (e, f) = (_mm256_unpacklo_ps(a, b), _mm256_unpackhi_ps(a, b));
                let (g, h) = (_mm256_unpacklo_ps(c, d), _mm256_unpackhi_ps(c, d));
                [
                    Self(_mm256_shuffle_ps::<0x44>(e, g)),
                    Self(_mm256_shuffle_ps::<0xee>(e, g)),
                    Self(_mm256_shuffle_ps::<0x44>(f, h)),
                    Self(_mm256_shuffle_ps::<0xee>(f, h)),
                ]
            }
        }
    }
    #[target_feature(enable = "avx")]
    pub(super) fn run<J: Job>(job: J) -> J::Out {
        job.run::<Avx>()
    }
}

macro_rules! rest {
    ($($w:ty),*) => { $(
        impl Neg for $w {
            type Output = Self;
            #[inline(always)]
            fn neg(self) -> Self { Self::all(0.) - self }
        }
        impl AddAssign for $w {
            #[inline(always)]
            fn add_assign(&mut self, o: Self) { *self = *self + o; }
        }
        impl SubAssign for $w {
            #[inline(always)]
            fn sub_assign(&mut self, o: Self) { *self = *self - o; }
        }
    )* };
}
rest!(Plain);
#[cfg(target_arch = "x86_64")]
rest!(Avx);

/// Work that is written once for every width of processor. Mark `run` and all
/// that it calls `#[inline(always)]`, or that part is not made for AVX.
pub trait Job {
    type Out;
    fn run<W: Wide>(self) -> Self::Out;
}
pub fn with<J: Job>(job: J) -> J::Out {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx") {
        // SAFETY: the line above asked for it.
        return unsafe { x86::run(job) };
    }
    job.run::<Plain>()
}

/// Three of them: eight points or eight ways.
#[derive(Clone, Copy)]
pub struct Way<W>(pub W, pub W, pub W);
impl<W: Wide> Way<W> {
    #[inline(always)]
    pub fn zero() -> Self {
        Self(W::all(0.), W::all(0.), W::all(0.))
    }
    #[inline(always)]
    pub fn read(from: &Trio, at: usize) -> Self {
        Self(
            W::read(&from.x, at),
            W::read(&from.y, at),
            W::read(&from.z, at),
        )
    }
    #[inline(always)]
    pub fn write(self, to: &mut Trio, at: usize) {
        self.0.write(&mut to.x, at);
        self.1.write(&mut to.y, at);
        self.2.write(&mut to.z, at);
    }
    #[inline(always)]
    pub fn dot(self, o: Self) -> W {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    /// This where `a < b`, `o` elsewhere.
    #[inline(always)]
    pub fn below(self, a: W, b: W, o: Self) -> Self {
        Self(
            a.below(b, self.0, o.0),
            a.below(b, self.1, o.1),
            a.below(b, self.2, o.2),
        )
    }
    #[inline(always)]
    pub fn cross(self, o: Self) -> Self {
        Self(
            self.1 * o.2 - self.2 * o.1,
            self.2 * o.0 - self.0 * o.2,
            self.0 * o.1 - self.1 * o.0,
        )
    }
}
impl<W: Wide> Add for Way<W> {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        Self(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}
impl<W: Wide> Sub for Way<W> {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        Self(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
}
impl<W: Wide> Mul<W> for Way<W> {
    type Output = Self;
    #[inline(always)]
    fn mul(self, s: W) -> Self {
        Self(self.0 * s, self.1 * s, self.2 * s)
    }
}

/// Ways of many points, each axis for itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trio {
    pub x: Vec<f32>,
    pub y: Vec<f32>,
    pub z: Vec<f32>,
}
impl Trio {
    pub fn new(n: usize) -> Self {
        Self {
            x: vec![0.; n],
            y: vec![0.; n],
            z: vec![0.; n],
        }
    }
    pub fn len(&self) -> usize {
        self.x.len()
    }
    pub fn is_empty(&self) -> bool {
        self.x.is_empty()
    }
    pub fn get(&self, i: usize) -> glam::Vec3A {
        glam::Vec3A::new(self.x[i], self.y[i], self.z[i])
    }
    pub fn set(&mut self, i: usize, v: glam::Vec3A) {
        (self.x[i], self.y[i], self.z[i]) = v.into();
    }
    pub fn fill(&mut self, v: f32) {
        self.x.fill(v);
        self.y.fill(v);
        self.z.fill(v);
    }
}

/// Swap rows and columns: `rows` of `wide` numbers, both multiples of 8.
#[inline(always)]
pub fn flip<W: Wide>(from: &[f32], rows: usize, wide: usize, to: &mut [f32]) {
    assert!(from.len() >= rows * wide && to.len() >= rows * wide);
    for j in (0..rows).step_by(N) {
        for i in (0..wide).step_by(N) {
            let block = W::turn(each!(8, k => W::read(from, (j + k) * wide + i)));
            for (k, b) in block.into_iter().enumerate() {
                b.write(to, (i + k) * rows + j);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct All([f32; 8], [f32; 8]);
    impl Job for All {
        type Out = Vec<[f32; 8]>;
        #[inline(always)]
        fn run<W: Wide>(self) -> Self::Out {
            let (a, b) = (W::of(self.0), W::of(self.1));
            let mut m = [a, b, a + b, a - b, a * b, a / b, a.min(b), a.max(b)];
            m = W::turn(m);
            let rows: Vec<[f32; 4]> = self.0.iter().map(|x| [*x, 1., 2. * x, -x]).collect();
            let four = W::four(&rows, &[3, 1, 4, 1, 5, 0, 2, 6]);
            m.into_iter()
                .chain([a.root(), a.below(b, a, b), -a])
                .chain(four)
                .map(W::array)
                .collect()
        }
    }
    #[test]
    fn both_widths_give_the_same_bits() {
        let a = [1.1, 2.7, 0.3, 1e-39, 5e20, 7.7, 0., 3.3];
        let b = [3.1, -2.7, 0.7, 1e-3, 5e19, 7.7, 1., -0.];
        let bits = |v: Vec<[f32; 8]>| v.concat().iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(with(All(a, b))), bits(All(a, b).run::<Plain>()));
    }
    #[test]
    fn flipping_twice_changes_nothing() {
        let from: Vec<f32> = (0..16 * 24).map(|k| k as f32).collect();
        let (mut to, mut back) = (vec![0.; from.len()], vec![0.; from.len()]);
        flip::<Plain>(&from, 16, 24, &mut to);
        assert_eq!(to[5 * 16 + 3], from[3 * 24 + 5]);
        flip::<Plain>(&to, 24, 16, &mut back);
        assert_eq!(from, back);
    }
}
