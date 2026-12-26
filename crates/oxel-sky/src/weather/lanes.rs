//! Cells in plain arrays, one flat array for each quantity, so that a graphics
//! card could take them as they are.

/// A quantity of a cell, seen as plain numbers.
pub trait Flat {
    fn flat(&mut self) -> &mut [f64];
}
impl Flat for f64 {
    fn flat(&mut self) -> &mut [f64] {
        std::slice::from_mut(self)
    }
}
impl<const N: usize> Flat for [f64; N] {
    fn flat(&mut self) -> &mut [f64] {
        self
    }
}
impl<const N: usize, const M: usize> Flat for [[f64; N]; M] {
    fn flat(&mut self) -> &mut [f64] {
        self.as_flattened_mut()
    }
}

/// Makes `$one`, a cell to work on, and `$all`, the arrays that store many. An attribute
/// after the names goes to the methods of both.
macro_rules! lanes {
    ($(#[$about:meta])* $one:ident, $all:ident $(<$L:ident>)? $(, #[$rest:meta])? {
        $($(#[$doc:meta])* $lane:ident: $type:ty,)+
    }) => {
        $(#[$about])*
        #[derive(Clone)]
        pub struct $one $(<const $L: usize>)? {
            $($(#[$doc])* pub $lane: $type,)+
        }

        #[derive(Clone, Default)]
        pub struct $all $(<const $L: usize>)? {
            $(pub $lane: Vec<$type>,)+
        }

        $(#[$rest])?
        impl $(<const $L: usize>)? $one $(<$L>)? {
            pub fn read(($($lane,)+): &($(&mut $type,)+)) -> Self {
                Self { $($lane: **$lane,)+ }
            }

            pub fn write(self, ($($lane,)+): ($(&mut $type,)+)) {
                $(*$lane = self.$lane;)+
            }
        }

        $(#[$rest])?
        impl $(<const $L: usize>)? $all $(<$L>)? {
            pub fn new(cells: impl IntoIterator<Item = $one $(<$L>)?>) -> Self {
                let mut all = Self { $($lane: Vec::new(),)+ };
                for one in cells {
                    $(all.$lane.push(one.$lane);)+
                }
                all
            }

            pub fn at(&self, c: usize) -> $one $(<$L>)? {
                $one { $($lane: self.$lane[c],)+ }
            }

            /// The places of each cell in the arrays, for `read` and `write`.
            pub fn cells(
                &mut self,
            ) -> impl rayon::iter::IndexedParallelIterator<Item = ($(&mut $type,)+)> {
                use rayon::prelude::*;
                ($(self.$lane.par_iter_mut(),)+).into_par_iter()
            }

            pub fn numbers(&mut self) -> impl Iterator<Item = &mut f64> {
                std::iter::empty()$(.chain(self.$lane.iter_mut().flat_map($crate::weather::lanes::Flat::flat)))+
            }
        }
    };
}
pub(super) use lanes;
