//! NTMapp: a list that its copies share until one of them is changed.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// A `Vec` whose clones are one list until one of them is changed, which then gets its own. Every
/// undo step keeps a copy of the project, and the effects are most of what a clip holds: a step
/// that turned one clip kept those of every other clip of the timeline a second time (8 MB for
/// 1000 cuts). Used and saved like the `Vec` it holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SharedVec<T>(Arc<Vec<T>>);

impl<T> Default for SharedVec<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> From<Vec<T>> for SharedVec<T> {
    fn from(list: Vec<T>) -> Self {
        Self(Arc::new(list))
    }
}

impl<T> FromIterator<T> for SharedVec<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        items.into_iter().collect::<Vec<T>>().into()
    }
}

impl<T> Deref for SharedVec<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

/// Reaching for the list to change it is what makes it this copy's own.
impl<T: Clone> DerefMut for SharedVec<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        Arc::make_mut(&mut self.0)
    }
}

impl<T: Clone> IntoIterator for SharedVec<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.0).into_iter()
    }
}

impl<'a, T> IntoIterator for &'a SharedVec<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T: Clone> IntoIterator for &'a mut SharedVec<T> {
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
    fn copies_share_the_list_until_one_is_changed() {
        let first: SharedVec<i32> = vec![1, 2, 3].into();
        let mut second = first.clone();
        assert!(std::ptr::eq(first.as_ptr(), second.as_ptr()), "a copy holds no list of its own");
        second.push(4);
        assert_eq!((first.to_vec(), second.to_vec()), (vec![1, 2, 3], vec![1, 2, 3, 4]));
        for n in &mut second {
            *n *= 10;
        }
        assert_eq!(second.iter().sum::<i32>(), 100);
        assert_eq!(first.into_iter().collect::<SharedVec<_>>(), vec![1, 2, 3].into());
    }

    #[test]
    fn it_is_saved_as_the_list_it_holds() {
        let list: SharedVec<i32> = vec![1, 2].into();
        assert_eq!(serde_json::to_string(&list).unwrap(), "[1,2]");
        assert_eq!(serde_json::from_str::<SharedVec<i32>>("[1,2]").unwrap(), list);
        assert_eq!(serde_json::from_str::<SharedVec<i32>>("[]").unwrap(), SharedVec::default());
    }
}
