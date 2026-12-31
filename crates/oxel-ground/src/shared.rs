//! Values that a picture of the world keeps while the world goes on.
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// Cloning shares the value. The first write while it is shared makes a copy
/// for the writer, so whoever else holds it never sees the change. Without a
/// second holder a write costs one uncontended atomic operation: take the
/// reference once in front of a loop over cells.
#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Shared<T>(Arc<T>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> From<T> for Shared<T> {
    fn from(value: T) -> Self {
        Self(Arc::new(value))
    }
}
impl<T> Shared<T> {
    #[inline]
    pub(crate) fn ptr_eq(a: &Self, b: &Self) -> bool {
        Arc::ptr_eq(&a.0, &b.0)
    }
}
impl<T> Deref for Shared<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T: Clone> DerefMut for Shared<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}
impl<'a, T> IntoIterator for &'a Shared<Vec<T>> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a, T: Clone> IntoIterator for &'a mut Shared<Vec<T>> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_write_copies_only_what_someone_else_still_holds() {
        let mut a = Shared::from(vec![1, 2, 3]);
        let at = a.as_ptr();
        a[0] = 7;
        assert_eq!(a.as_ptr(), at, "nobody else holds it");
        let b = a.clone();
        assert_eq!(b.as_ptr(), at);
        a[1] = 8;
        assert_eq!((&*a, &*b), (&vec![7, 8, 3], &vec![7, 2, 3]));
        assert_eq!(b.as_ptr(), at, "the holder keeps its memory");
    }
}
