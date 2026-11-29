// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{adapter,adapter_validate}.go.

use serde::{Deserialize, Serialize};

use super::{ObjectViews, ROOT, object_lookup_key, solver_object_views};
use crate::{
    Error, Point,
    layout_graph::{allocate_ids, source_views::GraphArena},
    limits::{Cancellation, MAX_TOPOLOGY_DEPTH},
};

mod edges;
pub(crate) use edges::{AuthoredEdge, AuthoredEdgeError, AuthoredRouteUpdate};
pub use edges::{AuthoredRouteDestination, AuthoredRouteState};
mod geometry;
mod paint;
use geometry::AuthoredObjectGeometry;
pub use geometry::AuthoredObjectState;
pub(crate) use geometry::{AuthoredObjectUpdate, AuthoredPaintState};
pub(crate) use paint::paint_alpha_bounds;

const MAX_COORDINATE: i32 = 1_000_000_000;

#[cfg(test)]
mod tests;

/// Authored D2 object identity and constraints before layout. A near key uses
/// the component strings of d2graph.Key, including quoted reserved IDs.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AuthoredObjectConstraints {
    pub(crate) id: String,
    pub(crate) near: Option<Vec<Option<String>>>,
    #[serde(default)]
    pub(crate) has_grid: bool,
    pub(crate) top: Option<String>,
    pub(crate) left: Option<String>,
    pub(crate) width: Option<String>,
    pub(crate) height: Option<String>,
    pub(crate) geometry: Option<AuthoredObjectGeometry>,
}

impl AuthoredObjectConstraints {
    pub(crate) fn permits_route_refinement(&self) -> bool {
        self.geometry
            .as_ref()
            .is_some_and(AuthoredObjectGeometry::permits_route_refinement)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AuthoredObjectError {
    InvalidTopology,
    Cancelled,
    NearKeyDepth,
    InvalidNearKeyPart,
    EmptyNearKey,
    NearKeyOutsideTree,
    NearKeyNilObject,
    NearKeyNilChild,
    IndependentLockedCoordinates,
    InvalidIntegerTop,
    InvalidIntegerLeft,
    InvalidIntegerWidth,
    InvalidIntegerHeight,
    IntegerTopRange,
    IntegerLeftRange,
    IntegerWidthRange,
    IntegerHeightRange,
    MissingBox,
    MissingPosition,
    WidthRange,
    HeightRange,
    TopLeftXRange,
    TopLeftYRange,
    BottomRightXRange,
    BottomRightYRange,
    NegativeLabelSize,
    LabelSizeRange,
    InvalidOpacity,
    InvalidStrokeWidth,
    InvalidFontSize,
    InvalidAnimated,
    InvalidBold,
    InvalidDoubleBorder,
    InvalidFilled,
    InvalidItalic,
    InvalidMultiple,
    InvalidShadow,
    InvalidThreeDee,
    InvalidUnderline,
    InvalidLabelPosition,
    InvalidIconPosition,
    EffectiveFontSizeRange,
    SqlPayloadOnNonTable,
    SqlColumnCount,
}

struct Constraints {
    fixed: Option<Point>,
    desired: [Option<f64>; 2],
}

impl GraphArena {
    pub(crate) fn bind_source_authored_node_ids(
        &mut self,
        authored: &[AuthoredObjectConstraints],
        root: Option<&str>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let keys = self
            .ordered_graph
            .nodes
            .iter()
            .enumerate()
            .map(|(slot, _)| {
                if cancellation.reason().is_some() {
                    return Err(Error::Cancelled);
                }
                let object_id = |slot: usize| {
                    authored
                        .get(self.ordered_graph.nodes[slot].input_index)
                        .map(|object| object.id.as_str())
                        .ok_or(Error::InvalidGraph)
                };
                let mut parts = vec![object_id(slot)?];
                let mut cursor = self.ordered_graph.nodes[slot].parent;
                loop {
                    let Some(ancestor) = cursor else {
                        parts.extend(root.filter(|root| !root.is_empty()));
                        break;
                    };
                    let id = object_id(ancestor)?;
                    if id.is_empty() {
                        break;
                    }
                    parts.push(id);
                    cursor = self.ordered_graph.nodes[ancestor].parent;
                }
                parts.reverse();
                Ok(parts.join("."))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let ids = allocate_ids(keys.iter().map(String::as_bytes), || {
            check(cancellation).map_err(|_| Error::Cancelled)
        })?;
        for ((node, id), key) in self.ordered_graph.nodes.iter_mut().zip(ids).zip(keys) {
            node.id = id;
            node.absolute_id = key;
        }
        Ok(())
    }

    /// Resolve near membership through the authored child map and install
    /// constraints in their stable arena slots before the first seed clone.
    pub(crate) fn apply_source_object_constraints(
        &mut self,
        authored: &[AuthoredObjectConstraints],
        positioned: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<(), AuthoredObjectError> {
        check(cancellation)?;
        if authored.len() != self.ordered_graph.nodes.len() {
            return Err(AuthoredObjectError::InvalidTopology);
        }
        let fields = self
            .ordered_graph
            .nodes
            .iter()
            .map(|node| {
                authored
                    .get(node.input_index)
                    .ok_or(AuthoredObjectError::InvalidTopology)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let inputs = solver_object_views(
            &self.ordered_graph,
            fields.iter().map(|object| object.id.as_str()),
        )
        .map_err(|_| AuthoredObjectError::InvalidTopology)?;
        let order = inputs
            .validate(|| check(cancellation).map_err(|_| Error::Cancelled))
            .map_err(|err| match err.into_layout_error() {
                Error::Cancelled => AuthoredObjectError::Cancelled,
                _ => AuthoredObjectError::InvalidTopology,
            })?;
        let mut constraints = Vec::with_capacity(authored.len());
        let mut columns = 0;
        for slot in order {
            check(cancellation)?;
            let object = fields[slot - 1];
            if let Some(geometry) = &object.geometry {
                geometry.validate_before_constraints(positioned)?;
            }
            let parsed = parse_constraints(object)?;
            let geometry = object
                .geometry
                .as_ref()
                .map(|geometry| {
                    geometry
                        .validate_after_constraints(&mut columns)
                        .map(|font| (geometry, font))
                })
                .transpose()?;
            constraints.push((slot - 1, parsed, geometry));
        }
        let mut nears = Vec::new();
        for slot in inputs.flat_objects.iter().copied().flatten() {
            check(cancellation)?;
            let object = fields[slot - 1];
            if let Some(near) = &object.near
                && let Some(peer) = inputs.source_near(near, cancellation)?
                && slot != peer
            {
                nears.push((slot - 1, peer - 1));
            }
        }

        for (slot, result, geometry) in constraints {
            if let Some((geometry, font)) = geometry {
                geometry.install(self, slot, positioned, font);
            }
            let object = &mut self.ordered_graph.nodes[slot];
            object.fixed_top_left = result.fixed;
            [object.desired_width, object.desired_height] = result.desired;
        }
        for (slot, peer) in nears {
            self.node_state[slot].nears.insert(peer);
            self.node_state[peer].nears.insert(slot);
        }
        Ok(())
    }
}

impl ObjectViews<'_> {
    fn source_near(
        &self,
        key: &[Option<String>],
        cancellation: Cancellation<'_>,
    ) -> Result<Option<usize>, AuthoredObjectError> {
        if key.len() > MAX_TOPOLOGY_DEPTH {
            return Err(AuthoredObjectError::NearKeyDepth);
        }
        let key = key
            .iter()
            .map(|part| {
                part.as_deref()
                    .ok_or(AuthoredObjectError::InvalidNearKeyPart)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if key.is_empty() {
            return Err(AuthoredObjectError::EmptyNearKey);
        }
        if let Some(object) = self.find_source_object(&key, cancellation)? {
            return (object != ROOT)
                .then_some(Some(object))
                .ok_or(AuthoredObjectError::NearKeyOutsideTree);
        }
        match key.as_slice() {
            [
                "top-left" | "top-center" | "top-right" | "center-left" | "center-right"
                | "bottom-left" | "bottom-center" | "bottom-right",
            ] => Ok(None),
            _ => Err(AuthoredObjectError::NearKeyOutsideTree),
        }
    }

    fn find_source_object(
        &self,
        key: &[&str],
        cancellation: Cancellation<'_>,
    ) -> Result<Option<usize>, AuthoredObjectError> {
        if key.len() > MAX_TOPOLOGY_DEPTH {
            return Err(AuthoredObjectError::NearKeyDepth);
        }
        let mut current = self.root;
        for &part in key {
            check(cancellation)?;
            let object = current
                .and_then(|current| self.objects.get(current))
                .ok_or(AuthoredObjectError::NearKeyNilObject)?;
            match object.named_children.get(&object_lookup_key(part)) {
                None => return Ok(None),
                Some(None) => return Err(AuthoredObjectError::NearKeyNilChild),
                Some(next) => current = *next,
            }
        }
        Ok(current)
    }
}

fn check(cancellation: Cancellation<'_>) -> Result<(), AuthoredObjectError> {
    if cancellation.reason().is_some() {
        return Err(AuthoredObjectError::Cancelled);
    }
    Ok(())
}

fn parse_constraints(
    object: &AuthoredObjectConstraints,
) -> Result<Constraints, AuthoredObjectError> {
    use AuthoredObjectError as E;

    if object.top.is_some() != object.left.is_some() {
        return Err(E::IndependentLockedCoordinates);
    }
    let top = parse_integer(
        &object.top,
        -MAX_COORDINATE,
        E::InvalidIntegerTop,
        E::IntegerTopRange,
    )?;
    let left = parse_integer(
        &object.left,
        -MAX_COORDINATE,
        E::InvalidIntegerLeft,
        E::IntegerLeftRange,
    )?;
    let width = parse_integer(
        &object.width,
        1,
        E::InvalidIntegerWidth,
        E::IntegerWidthRange,
    )?;
    let height = parse_integer(
        &object.height,
        1,
        E::InvalidIntegerHeight,
        E::IntegerHeightRange,
    )?;
    Ok(Constraints {
        fixed: left.zip(top).map(|(x, y)| Point { x, y }),
        desired: [width, height],
    })
}

fn parse_integer(
    raw: &Option<String>,
    minimum: i32,
    invalid: AuthoredObjectError,
    range: AuthoredObjectError,
) -> Result<Option<f64>, AuthoredObjectError> {
    raw.as_ref()
        .map(|raw| {
            let value = raw.parse::<i64>().map_err(|_| invalid)?;
            let value = i32::try_from(value).map_err(|_| range)?;
            if !(minimum..=MAX_COORDINATE).contains(&value) {
                return Err(range);
            }
            Ok(f64::from(value))
        })
        .transpose()
}
