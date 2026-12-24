// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{edge,transaction_snapshot}.go.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, RwLock};

use serde::{Serialize, Serializer};

use crate::Point;
use crate::fast_hash::FastHashMap;

/// An edge's visible route can shrink while its initialized backing remains
/// available to an enclosing graph transaction.
#[derive(Debug, Default)]
pub(crate) struct EdgeRoute {
    backing: Vec<Point>,
    len: usize,
    source_points: Option<Arc<Vec<SharedRoutePoint>>>,
}

pub(crate) type SharedRoutePoint = Arc<RwLock<Point>>;

impl EdgeRoute {
    #[cfg(test)]
    pub(crate) fn from_initialized_backing(backing: Vec<Point>, len: usize) -> Self {
        assert!(len <= backing.len());
        Self {
            backing,
            len,
            source_points: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn from_shared_source_points(points: Vec<SharedRoutePoint>, len: usize) -> Self {
        assert!(len <= points.len());
        let mut backing = Vec::with_capacity(points.capacity());
        backing.extend(points.iter().map(|point| {
            *point
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }));
        Self {
            backing,
            len,
            source_points: Some(Arc::new(points)),
        }
    }

    #[cfg(test)]
    pub(crate) fn source_points(&self) -> &[SharedRoutePoint] {
        self.source_points.as_deref().map_or(&[][..], Vec::as_slice)
    }

    #[cfg(test)]
    pub(crate) fn edit_shared_source_point(&mut self, index: usize, value: Point) {
        let points = self.source_points.as_ref().expect("shared raw route");
        let edited = &points[index];
        *edited
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
        for (slot, point) in points.iter().enumerate() {
            if Arc::ptr_eq(point, edited) {
                self.backing[slot] = value;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn initialized_backing(&self) -> &[Point] {
        &self.backing
    }

    pub(crate) fn as_slice(&self) -> &[Point] {
        self
    }

    pub(crate) fn capacity(&self) -> usize {
        self.backing.capacity()
    }

    pub(super) fn remove_range(&mut self, range: std::ops::Range<usize>) {
        self.backing.copy_within(range.end..self.len, range.start);
        let removed = range.len();
        if let Some(points) = &mut self.source_points {
            let points = Arc::make_mut(points);
            for source in range.end..self.len {
                points[source - removed] = Arc::clone(&points[source]);
            }
        }
        self.len -= removed;
    }

    #[cfg(test)]
    pub(crate) fn extend_from_slice(&mut self, points: &[Point]) {
        let overlap = points.len().min(self.backing.len() - self.len);
        let (retained, appended) = points.split_at(overlap);
        self.backing[self.len..self.len + overlap].copy_from_slice(retained);
        self.backing.extend_from_slice(appended);
        if let Some(handles) = &mut self.source_points {
            let handles = Arc::make_mut(handles);
            let new_point = |&point: &Point| Arc::new(RwLock::new(point));
            for (slot, point) in handles[self.len..self.len + overlap]
                .iter_mut()
                .zip(retained)
            {
                *slot = new_point(point);
            }
            handles.extend(appended.iter().map(new_point));
        }
        self.len += points.len();
    }

    pub(crate) fn reserve_exact(&mut self, additional: usize) {
        let desired = self.len + additional;
        self.backing
            .reserve_exact(desired.saturating_sub(self.backing.len()));
    }

    #[cfg(test)]
    pub(crate) fn shrink_to_fit(&mut self) {
        self.backing.shrink_to_fit();
    }

    #[cfg(test)]
    pub(crate) fn push(&mut self, point: Point) {
        self.extend_from_slice(&[point]);
    }

    #[cfg(test)]
    pub(crate) fn resize(&mut self, len: usize, point: Point) {
        assert!(self.source_points.is_none());
        if len > self.len {
            let retained = len.min(self.backing.len());
            self.backing[self.len..retained].fill(point);
            if len > self.backing.len() {
                self.backing.resize(len, point);
            }
        }
        self.len = len;
    }

    pub(super) fn restore_contents(&mut self, source: &Self) {
        self.backing.clear();
        self.backing.extend_from_slice(&source.backing);
        self.len = source.len;
        self.source_points.clone_from(&source.source_points);
        self.restore_source_points();
    }

    pub(super) fn restore_source_points(&self) {
        if let Some(handles) = &self.source_points {
            for (slot, value) in handles.iter().zip(&self.backing) {
                *slot
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = *value;
            }
        }
    }

    pub(crate) fn into_points(mut self) -> Vec<Point> {
        self.backing.truncate(self.len);
        self.backing
    }
}

impl From<Vec<Point>> for EdgeRoute {
    fn from(backing: Vec<Point>) -> Self {
        let len = backing.len();
        Self {
            backing,
            len,
            source_points: None,
        }
    }
}

impl Clone for EdgeRoute {
    fn clone(&self) -> Self {
        let mut backing = Vec::with_capacity(self.backing.capacity());
        backing.extend_from_slice(&self.backing);
        Self {
            backing,
            len: self.len,
            source_points: self.source_points.clone(),
        }
    }
}

impl<T: AsRef<[Point]>> PartialEq<T> for EdgeRoute {
    fn eq(&self, other: &T) -> bool {
        self.as_slice() == other.as_ref()
    }
}

impl AsRef<[Point]> for EdgeRoute {
    fn as_ref(&self) -> &[Point] {
        self
    }
}

impl Serialize for EdgeRoute {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(serializer)
    }
}

impl Deref for EdgeRoute {
    type Target = [Point];

    fn deref(&self) -> &[Point] {
        &self.backing[..self.len]
    }
}

impl DerefMut for EdgeRoute {
    fn deref_mut(&mut self) -> &mut [Point] {
        &mut self.backing[..self.len]
    }
}

impl<'a> IntoIterator for &'a EdgeRoute {
    type Item = &'a Point;
    type IntoIter = std::slice::Iter<'a, Point>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut EdgeRoute {
    type Item = &'a mut Point;
    type IntoIter = std::slice::IterMut<'a, Point>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl IntoIterator for EdgeRoute {
    type Item = Point;
    type IntoIter = std::vec::IntoIter<Point>;

    fn into_iter(self) -> Self::IntoIter {
        self.into_points().into_iter()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct EdgeRoutes(FastHashMap<usize, EdgeRoute>);

impl EdgeRoutes {
    pub(crate) fn insert(
        &mut self,
        slot: usize,
        points: impl Into<EdgeRoute>,
    ) -> Option<EdgeRoute> {
        self.0.insert(slot, points.into())
    }
}

impl Deref for EdgeRoutes {
    type Target = FastHashMap<usize, EdgeRoute>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for EdgeRoutes {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[cfg(test)]
impl FromIterator<(usize, Vec<Point>)> for EdgeRoutes {
    fn from_iter<T: IntoIterator<Item = (usize, Vec<Point>)>>(routes: T) -> Self {
        Self(
            routes
                .into_iter()
                .map(|(slot, points)| (slot, points.into()))
                .collect(),
        )
    }
}

#[cfg(test)]
impl IntoIterator for EdgeRoutes {
    type Item = (usize, EdgeRoute);
    type IntoIter = std::collections::hash_map::IntoIter<usize, EdgeRoute>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
