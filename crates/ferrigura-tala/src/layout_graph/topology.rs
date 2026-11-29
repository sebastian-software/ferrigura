// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_validate.go.

use std::borrow::Cow;
use std::collections::HashMap;

use super::{LayoutGraph, MAX_NODES, MAX_TOPOLOGY_DEPTH, valid_measurement};
use crate::{Error, Graph};

const ROOT: usize = 0;
const GRAPH: usize = 0;

mod authored;
pub(crate) use authored::{
    AuthoredEdge, AuthoredEdgeError, AuthoredObjectConstraints, AuthoredObjectError,
    AuthoredObjectUpdate, AuthoredPaintState, AuthoredRouteUpdate, paint_alpha_bounds,
};
pub use authored::{AuthoredObjectState, AuthoredRouteDestination, AuthoredRouteState};

#[cfg(test)]
mod tests;

pub(super) struct Topology<'a> {
    pub(super) indices: HashMap<&'a str, usize>,
    pub(super) parents: Vec<Option<usize>>,
    pub(super) preorder: Vec<usize>,
    pub(super) object_keys: Vec<String>,
}

impl<'a> Topology<'a> {
    pub(super) fn new(
        graph: &'a Graph,
        check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Self, Error> {
        let mut indices = HashMap::with_capacity(graph.nodes.len());
        for (index, node) in graph.nodes.iter().enumerate() {
            if node.id.is_empty()
                || indices.insert(node.id.as_str(), index).is_some()
                || !node.is_group && (node.width == 0.0 || node.height == 0.0)
                || ![node.width, node.height, node.label_width, node.label_height]
                    .into_iter()
                    .all(valid_measurement)
            {
                return Err(Error::InvalidGraph);
            }
        }

        let parents = graph
            .nodes
            .iter()
            .map(|node| {
                node.parent_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .map(|id| indices.get(id).copied().ok_or(Error::InvalidGraph))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let object_keys = graph
            .nodes
            .iter()
            .map(|node| super::object_key(&node.id))
            .collect::<Vec<_>>();
        let mut views = ObjectViews::new(object_keys.iter().map(String::as_str));
        for (index, parent) in parents.iter().enumerate() {
            let slot = index + 1;
            let parent = parent.map_or(ROOT, |parent| parent + 1);
            views.objects[slot].parent = Some(parent);
            views.objects[parent].children.push(Some(slot));
        }
        views.index_named_children();
        let preorder = views
            .validate(check)
            .map_err(ObjectViewError::into_layout_error)?
            .into_iter()
            .map(|slot| slot - 1)
            .collect();
        Ok(Self {
            indices,
            parents,
            preorder,
            object_keys,
        })
    }
}

/// Reordering takes ownership and endpoint indices from an already translated
/// graph. Check its independent references before indexing the new slot map.
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) fn validate_solver_objects(graph: &LayoutGraph) -> Result<(), Error> {
    solver_object_views(
        graph,
        graph
            .nodes
            .iter()
            .map(|node| node.absolute_id.rsplit('.').next().unwrap_or_default()),
    )?
    .validate(|| Ok(()))
    .map_err(ObjectViewError::into_layout_error)?;
    Ok(())
}

fn solver_object_views<'a>(
    graph: &LayoutGraph,
    ids: impl IntoIterator<Item = &'a str>,
) -> Result<ObjectViews<'a>, Error> {
    let mut views = ObjectViews::new(ids);
    if views.objects.len() != graph.nodes.len() + 1 {
        return Err(Error::InvalidGraph);
    }
    views.objects[ROOT].children = graph.roots.iter().map(|&index| solver_ref(index)).collect();
    views.flat_objects.fill(None);
    for (index, node) in graph.nodes.iter().enumerate() {
        let slot = index + 1;
        let object = &mut views.objects[slot];
        object.parent = node.parent.map_or(Some(ROOT), solver_ref);
        object.children = node
            .children
            .iter()
            .map(|&index| solver_ref(index))
            .collect();
        let input = views
            .flat_objects
            .get_mut(node.input_index)
            .ok_or(Error::InvalidGraph)?;
        if input.replace(slot).is_some() {
            return Err(Error::InvalidGraph);
        }
    }
    views.index_named_children();
    Ok(views)
}

fn solver_ref(index: usize) -> Option<usize> {
    index.checked_add(1)
}

struct ObjectViews<'a> {
    root: Option<usize>,
    owner: usize,
    objects: Vec<Object<'a>>,
    flat_objects: Vec<Option<usize>>,
}

struct Object<'a> {
    id: &'a str,
    owner: Option<usize>,
    parent: Option<usize>,
    children: Vec<Option<usize>>,
    named_children: HashMap<Cow<'a, str>, Option<usize>>,
}

struct ObjectVisits {
    order: Vec<usize>,
    parents: Vec<Option<Option<usize>>>,
}

impl<'a> ObjectViews<'a> {
    fn new(ids: impl IntoIterator<Item = &'a str>) -> Self {
        let objects = std::iter::once("")
            .chain(ids)
            .map(|id| Object {
                id,
                owner: Some(GRAPH),
                parent: None,
                children: Vec::new(),
                named_children: HashMap::new(),
            })
            .collect::<Vec<_>>();
        Self {
            root: Some(ROOT),
            owner: GRAPH,
            flat_objects: (1..objects.len()).map(Some).collect(),
            objects,
        }
    }

    fn index_named_children(&mut self) {
        for parent in 0..self.objects.len() {
            self.objects[parent].named_children = self.objects[parent]
                .children
                .iter()
                .filter_map(|&child| {
                    let id = self.objects.get(child?)?.id;
                    Some((object_lookup_key(id), child))
                })
                .collect();
        }
    }

    fn validate(
        &self,
        check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Vec<usize>, ObjectViewError> {
        let ObjectVisits {
            order: visits,
            parents,
        } = self.collect(check)?;
        let root = self.root.ok_or(ObjectViewError::MissingRoot)?;
        for slot in std::iter::once(root).chain(visits.iter().copied()) {
            let object = &self.objects[slot];
            if object.owner != Some(self.owner) {
                return Err(ObjectViewError::ForeignOwner);
            }
            if object.named_children.len() != object.children.len() {
                return Err(ObjectViewError::InconsistentChildViews);
            }
            for child in object.children.iter().flatten().copied() {
                let key = object_lookup_key(self.objects[child].id);
                if object.named_children.get(&key) != Some(&Some(child)) {
                    return Err(ObjectViewError::InconsistentChildViews);
                }
            }
        }

        if self.flat_objects.len() != visits.len() {
            return Err(ObjectViewError::DifferentFlatObjectSet);
        }
        let mut seen = vec![false; self.objects.len()];
        for &slot in &self.flat_objects {
            let slot = slot.ok_or(ObjectViewError::NilFlatObject)?;
            if parents
                .get(slot)
                .is_none_or(|parent| !matches!(parent, Some(Some(_))))
            {
                return Err(ObjectViewError::FlatObjectOutsideTree);
            }
            if std::mem::replace(&mut seen[slot], true) {
                return Err(ObjectViewError::RepeatedFlatObject);
            }
        }
        Ok(visits)
    }

    fn collect(
        &self,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<ObjectVisits, ObjectViewError> {
        let root = self.root.ok_or(ObjectViewError::MissingRoot)?;
        let mut pending = vec![(Some(root), None::<usize>, 0)];
        // None means the object has not been visited. The root's parent is nil.
        let mut parents = vec![None; self.objects.len()];
        let mut visits = Vec::new();
        let mut scheduled = 0;
        while !pending.is_empty() {
            check().map_err(ObjectViewError::Interrupted)?;
            let (slot, parent, depth) = pending.pop().expect("pending contains the next object");
            let slot = slot.ok_or(ObjectViewError::NilObject)?;
            let object = self.objects.get(slot).ok_or(ObjectViewError::NilObject)?;
            if parents[slot].is_some() {
                let is_ancestor =
                    std::iter::successors(parent, |&ancestor| parents[ancestor].flatten())
                        .any(|ancestor| ancestor == slot);
                return Err(if is_ancestor {
                    ObjectViewError::ChildCycle
                } else {
                    ObjectViewError::RepeatedChild
                });
            }
            if object.parent != parent {
                return Err(ObjectViewError::ParentMismatch);
            }
            if depth > MAX_TOPOLOGY_DEPTH {
                return Err(ObjectViewError::NestingDepth);
            }
            parents[slot] = Some(parent);
            if parent.is_some() {
                visits.push(slot);
            }

            if object.children.len() > MAX_NODES - scheduled {
                return Err(ObjectViewError::ObjectCount);
            }
            scheduled += object.children.len();
            pending.extend(
                object
                    .children
                    .iter()
                    .rev()
                    .map(|&child| (child, Some(slot), depth + 1)),
            );
        }
        Ok(ObjectVisits {
            order: visits,
            parents,
        })
    }
}

pub(crate) fn object_lookup_key(id: &str) -> Cow<'_, str> {
    if id.is_ascii() && !id.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Borrowed(id)
    } else {
        // Go's strings.ToLower uses simple Unicode case mapping.
        Cow::Owned(
            id.chars()
                .filter_map(|ch| ch.to_lowercase().next())
                .collect(),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ObjectViewError {
    MissingRoot,
    NilObject,
    ChildCycle,
    RepeatedChild,
    ParentMismatch,
    NestingDepth,
    ObjectCount,
    ForeignOwner,
    InconsistentChildViews,
    DifferentFlatObjectSet,
    NilFlatObject,
    RepeatedFlatObject,
    FlatObjectOutsideTree,
    Interrupted(Error),
}

impl ObjectViewError {
    fn into_layout_error(self) -> Error {
        match self {
            Self::ObjectCount | Self::NestingDepth => Error::WorkLimit,
            Self::Interrupted(error) => error,
            _ => Error::InvalidGraph,
        }
    }
}
