// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_resource,ovg_stepped_test,ovg_fastpath}.go.

use std::collections::HashMap;

use crate::limits::{CancelReason, Cancellation};
use crate::{Error, Point};

use super::{Bounds, MIN_PORT_CLEARANCE, MIN_ROUTE_NODE_CLEARANCE, VisibilitySeed, key};

const MAX_CANDIDATES: u64 = 1_000_000;
const MAX_VERTICES: u64 = 200_000;
const MAX_LINKS: u64 = 500_000;
const MAX_WORK: u64 = 250_000_000;
const POLL_STRIDE: u64 = 1_024;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum IndexError {
    Candidates { requested: u64, limit: u64 },
    Work { requested: u64, limit: u64 },
    Aggregate { limit: u64 },
    Cancelled(CancelReason),
    Nodes { requested: u64, limit: u64 },
    Edges { requested: u64, limit: u64 },
    EdgeCapacity,
    AllocationCapacity { requested: u64, limit: u64 },
    InvalidGeometry,
}

impl IndexError {
    pub(super) fn layout_error(self) -> Error {
        match self {
            Self::Cancelled(_) => Error::Cancelled,
            Self::InvalidGeometry => Error::InvalidGraph,
            _ => Error::WorkLimit,
        }
    }
}

pub(super) struct IndexWork<'a> {
    limit: u64,
    candidate_limit: u64,
    candidates: u64,
    node_limit: u64,
    edge_limit: u64,
    pub(super) nodes: u64,
    pub(super) edges: u64,
    pub(super) used: u64,
    aggregate: Option<(usize, &'a mut usize)>,
    cancellation: Cancellation<'a>,
    #[cfg(test)]
    observe: Option<&'a dyn Fn(u64, u64, u64) -> bool>,
}

impl Default for IndexWork<'_> {
    fn default() -> Self {
        Self::new(MAX_WORK, None, Cancellation::None)
    }
}

impl<'a> IndexWork<'a> {
    pub(super) fn new(
        limit: u64,
        aggregate: Option<&'a mut usize>,
        cancellation: Cancellation<'a>,
    ) -> Self {
        Self {
            limit,
            candidate_limit: MAX_CANDIDATES,
            candidates: 0,
            node_limit: MAX_VERTICES,
            edge_limit: MAX_LINKS,
            nodes: 0,
            edges: 0,
            used: 0,
            aggregate: aggregate.map(|remaining| (*remaining, remaining)),
            cancellation,
            #[cfg(test)]
            observe: None,
        }
    }

    pub(super) fn check(&self) -> Result<(), IndexError> {
        #[cfg(test)]
        if self
            .observe
            .is_some_and(|observe| observe(self.used, self.nodes, self.edges))
        {
            return Err(IndexError::Cancelled(CancelReason::Cancelled));
        }
        match self.cancellation {
            Cancellation::None => Ok(()),
            Cancellation::Signal(check) | Cancellation::Poll(check) => {
                check().map_or(Ok(()), |reason| Err(IndexError::Cancelled(reason)))
            }
        }
    }

    pub(super) fn reserve_intersections(&mut self, xs: usize, ys: usize) -> Result<(), IndexError> {
        self.check()?;
        let amount = (xs as u64).saturating_mul(ys as u64);
        let requested = self.candidates.saturating_add(amount);
        if requested > self.candidate_limit {
            return Err(IndexError::Candidates {
                requested,
                limit: self.candidate_limit,
            });
        }
        self.candidates = requested;
        self.add(amount)
    }

    pub(super) fn add(&mut self, count: u64) -> Result<(), IndexError> {
        let requested = self.used.saturating_add(count);
        if requested > self.limit || count > self.limit - self.used {
            self.check()?;
            return Err(IndexError::Work {
                requested,
                limit: self.limit,
            });
        }
        if self.poll_every_step()
            || count == 0
            || self.used / POLL_STRIDE != requested / POLL_STRIDE
        {
            self.check()?;
        }
        self.used = requested;
        if let Some((limit, aggregate)) = &mut self.aggregate {
            let remainder = u64::try_from(**aggregate).unwrap_or(u64::MAX);
            if count > remainder {
                let limit = *limit as u64;
                self.check()?;
                return Err(IndexError::Aggregate { limit });
            }
            **aggregate -= usize::try_from(count).expect("count fits remaining work");
        }
        Ok(())
    }

    fn poll_every_step(&self) -> bool {
        #[cfg(test)]
        if self.observe.is_some() {
            return true;
        }
        matches!(self.cancellation, Cancellation::Poll(_))
    }

    pub(super) fn step(&mut self) -> Result<(), IndexError> {
        self.add(1)
    }

    // Counted source sweeps reserve each consecutive unit up to the same
    // limits and cancellation polls as their stepped implementations.
    pub(super) fn steps(&mut self, mut count: u64) -> Result<(), IndexError> {
        while count > 0 {
            let mut span = 1;
            if !self.poll_every_step() {
                let remaining = self.limit - self.used;
                let stride_room = POLL_STRIDE - self.used % POLL_STRIDE - 1;
                let aggregate_room = self
                    .aggregate
                    .as_ref()
                    .map_or(u64::MAX, |(_, left)| **left as u64);
                span = count
                    .min(remaining)
                    .min(stride_room)
                    .min(aggregate_room)
                    .max(1);
            }
            self.add(span)?;
            count -= span;
        }
        Ok(())
    }

    pub(super) fn reserve_node(&mut self) -> Result<(), IndexError> {
        self.check()?;
        let requested = self.nodes.checked_add(1).ok_or(IndexError::Nodes {
            requested: u64::MAX,
            limit: self.node_limit,
        })?;
        if requested > self.node_limit {
            return Err(IndexError::Nodes {
                requested,
                limit: self.node_limit,
            });
        }
        self.nodes = requested;
        Ok(())
    }

    fn reserve_edges(&mut self, count: u64) -> Result<(), IndexError> {
        self.check()?;
        let requested = self.edges.saturating_add(count);
        if requested > self.edge_limit {
            return Err(IndexError::Edges {
                requested,
                limit: self.edge_limit,
            });
        }
        self.edges = requested;
        Ok(())
    }

    pub(super) fn connect(
        &mut self,
        links: &mut Vec<[usize; 2]>,
        pair: [usize; 2],
    ) -> Result<(), IndexError> {
        self.step()?;
        self.reserve_edges(1)?;
        links.push(pair);
        Ok(())
    }

    pub(super) fn account_existing_links(&mut self, existing: usize) -> Result<(), IndexError> {
        let existing = existing as u64;
        if existing > self.edges {
            self.reserve_edges(existing - self.edges)?;
        }
        Ok(())
    }

    pub(super) fn prepare_links(
        &mut self,
        links: &mut Vec<[usize; 2]>,
        vertices: usize,
        horizontal: usize,
        vertical: usize,
    ) -> Result<(), IndexError> {
        self.check()?;
        let existing = links.len() as u64;
        let capacity = checked_edge_capacity(
            existing,
            vertices as u64,
            horizontal as u64,
            vertical as u64,
            self.edge_limit,
            isize::MAX as u64,
        )?;
        links
            .try_reserve_exact(capacity.saturating_sub(links.len()))
            .map_err(|_| IndexError::AllocationCapacity {
                requested: capacity as u64,
                limit: isize::MAX as u64,
            })
    }

    pub(super) fn sort(&mut self, length: usize) -> Result<(), IndexError> {
        if length < 2 {
            return self.check();
        }
        let levels = u64::from(usize::BITS - (length - 1).leading_zeros());
        self.add((length as u64).saturating_mul(levels))
    }
}

fn checked_edge_capacity(
    existing: u64,
    vertices: u64,
    horizontal: u64,
    vertical: u64,
    edge_limit: u64,
    int_limit: u64,
) -> Result<usize, IndexError> {
    let twice = vertices.checked_mul(2).ok_or(IndexError::EdgeCapacity)?;
    let lines = horizontal
        .checked_add(vertical)
        .ok_or(IndexError::EdgeCapacity)?;
    let extra = twice.checked_sub(lines).ok_or(IndexError::EdgeCapacity)?;
    let requested = existing
        .checked_add(extra)
        .ok_or(IndexError::EdgeCapacity)?
        .min(edge_limit);
    if requested > int_limit {
        return Err(IndexError::AllocationCapacity {
            requested,
            limit: int_limit,
        });
    }
    usize::try_from(requested).map_err(|_| IndexError::AllocationCapacity {
        requested,
        limit: usize::MAX as u64,
    })
}

#[derive(Clone, Copy)]
pub(super) struct IndexBounds<'a> {
    pub(super) bounds: &'a [Bounds],
    pub(super) nearby: usize,
    pub(super) containers: Option<&'a [bool]>,
    pub(super) entity_ids: Option<&'a [i64]>,
}

impl<'a> IndexBounds<'a> {
    fn blockers(self) -> impl Iterator<Item = (usize, Bounds)> + 'a {
        self.bounds.iter().copied().enumerate().skip(self.nearby)
    }

    fn blocks(self, index: usize) -> bool {
        self.containers.is_none_or(|containers| !containers[index])
    }
}

#[derive(Default)]
struct Axis {
    coordinates: Vec<f64>,
    owners: Vec<usize>,
    blockers: Vec<usize>,
}

pub(super) struct PortIndex {
    columns: HashMap<u64, Axis>,
    rows: HashMap<u64, Axis>,
    owners: Vec<usize>,
}

impl PortIndex {
    pub(super) fn new(
        seed: &VisibilitySeed,
        scope: IndexBounds<'_>,
        index_obstacles: bool,
        work: &mut IndexWork<'_>,
    ) -> Result<Self, IndexError> {
        let mut columns = HashMap::new();
        let mut rows = HashMap::new();
        let owners = ordered_port_owners(seed, scope);
        for (rank, &owner) in owners.iter().enumerate() {
            work.step()?;
            for &port in &seed.ports_by_node[owner] {
                work.step()?;
                let point = seed.vertices[port].point;
                insert_axis(&mut columns, point.x, point.y, rank);
                insert_axis(&mut rows, point.y, point.x, rank);
            }
        }
        reserve_axis_sorts(&mut rows, work)?;
        reserve_axis_sorts(&mut columns, work)?;
        if index_obstacles {
            index_blockers(&mut columns, scope, |body| (body.left, body.right), work)?;
            index_blockers(&mut rows, scope, |body| (body.top, body.bottom), work)?;
        }
        Ok(Self {
            columns,
            rows,
            owners,
        })
    }

    fn on_axes(&self, point: Point) -> [Option<&Axis>; 2] {
        [
            self.columns.get(&key(point.x)),
            self.rows.get(&key(point.y)),
        ]
    }

    fn aligned_owners(&self, point: Point) -> Aligned<'_> {
        let [by_x, by_y] = self
            .on_axes(point)
            .map(|axis| axis.map_or(&[][..], |a| a.owners.as_slice()));
        Aligned { by_x, by_y }
    }

    pub(super) fn too_close(
        &self,
        point: Point,
        work: &mut IndexWork<'_>,
    ) -> Result<bool, IndexError> {
        let [column, row] = self.on_axes(point);
        if coordinate_within(row, point.x, work)? {
            return Ok(true);
        }
        coordinate_within(column, point.y, work)
    }

    pub(super) fn visible(
        &self,
        seed: &VisibilitySeed,
        scope: IndexBounds<'_>,
        point: Point,
        required: usize,
        work: &mut IndexWork<'_>,
    ) -> Result<bool, IndexError> {
        work.check()?;
        let [column, row] = self
            .on_axes(point)
            .map(|axis| axis.map_or(&[][..], |a| a.blockers.as_slice()));
        let mut aligned = self.aligned_owners(point);
        let no_aligned_port = aligned.by_x.is_empty() && aligned.by_y.is_empty();
        let mut visible = 0;
        while let Some(rank) = aligned.next(work)? {
            let owner = self.owners[rank];
            let body = scope.bounds[owner];
            for &port in &seed.ports_by_node[owner] {
                work.step()?;
                let port = seed.vertices[port].point;
                if port.x != point.x && port.y != point.y {
                    continue;
                }
                if port.x == point.x && (point.x == body.left || point.x == body.right)
                    || port.y == point.y && (point.y == body.top || point.y == body.bottom)
                {
                    continue;
                }
                let blockers = if port.x == point.x { column } else { row };
                let mut clear = true;
                for &index in blockers {
                    work.step()?;
                    if index != owner && scope.bounds[index].blocks_axis_segment(port, point) {
                        clear = false;
                        break;
                    }
                }
                if clear {
                    visible += 1;
                    if visible == required {
                        return Ok(true);
                    }
                    break;
                }
            }
        }
        work.check()?;
        Ok(no_aligned_port)
    }
}

pub(super) fn ordered_port_owners(seed: &VisibilitySeed, scope: IndexBounds<'_>) -> Vec<usize> {
    let mut owners: Vec<_> = (0..seed.ports_by_node.len())
        .filter(|&owner| !seed.ports_by_node[owner].is_empty())
        .collect();
    if let Some(ids) = scope.entity_ids {
        let numeric_order = |a: f64, b: f64| a.partial_cmp(&b).expect("finite node bounds");
        owners.sort_by(|&a, &b| {
            ids[a].cmp(&ids[b]).then_with(|| {
                let [a, b] = [a, b].map(|node| scope.bounds[node]);
                numeric_order(a.left, b.left)
                    .then_with(|| numeric_order(a.top, b.top))
                    .then_with(|| numeric_order(a.right - a.left, b.right - b.left))
                    .then_with(|| numeric_order(a.bottom - a.top, b.bottom - b.top))
            })
        });
    }
    owners
}

fn insert_axis(axes: &mut HashMap<u64, Axis>, coordinate: f64, member: f64, owner: usize) {
    let axis = axes.entry(key(coordinate)).or_default();
    axis.coordinates.push(member);
    axis.owners.push(owner);
}

fn reserve_axis_sorts(
    axes: &mut HashMap<u64, Axis>,
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    let mut counts: Vec<_> = axes.values().map(|axis| axis.coordinates.len()).collect();
    counts.sort_unstable();
    for count in counts {
        work.sort(count)?;
    }
    for axis in axes.values_mut() {
        axis.coordinates.sort_unstable_by(f64::total_cmp);
    }
    Ok(())
}

fn index_blockers(
    axes: &mut HashMap<u64, Axis>,
    scope: IndexBounds<'_>,
    extent: impl Fn(Bounds) -> (f64, f64),
    work: &mut IndexWork<'_>,
) -> Result<(), IndexError> {
    // Coordinates do not change the construction charge. Keep blocker lists
    // in input graph order so short-circuiting queries retain the source work.
    let mut keys: Vec<_> = axes.keys().copied().collect();
    keys.sort_unstable_by(|&a, &b| f64::from_bits(a).total_cmp(&f64::from_bits(b)));
    for key in keys {
        work.step()?;
        let coordinate = f64::from_bits(key);
        let axis = axes.get_mut(&key).expect("indexed coordinate");
        for (node, bounds) in scope.blockers() {
            work.step()?;
            let (start, end) = extent(bounds);
            if scope.blocks(node) && start <= coordinate && coordinate <= end {
                axis.blockers.push(node);
            }
        }
    }
    Ok(())
}

fn coordinate_within(
    axis: Option<&Axis>,
    coordinate: f64,
    work: &mut IndexWork<'_>,
) -> Result<bool, IndexError> {
    let coordinates = axis.map_or(&[][..], |axis| axis.coordinates.as_slice());
    let (mut low, mut high) = (0, coordinates.len());
    while low < high {
        work.step()?;
        let mid = low + (high - low) / 2;
        if coordinates[mid] < coordinate - MIN_PORT_CLEARANCE {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    work.check()?;
    Ok(coordinates
        .get(low)
        .is_some_and(|&v| v <= coordinate + MIN_PORT_CLEARANCE))
}

struct Aligned<'a> {
    by_x: &'a [usize],
    by_y: &'a [usize],
}

impl Aligned<'_> {
    fn next(&mut self, work: &mut IndexWork<'_>) -> Result<Option<usize>, IndexError> {
        work.step()?;
        let owner = match (self.by_x.first(), self.by_y.first()) {
            (Some(a), Some(b)) => *a.min(b),
            (Some(a), None) | (None, Some(a)) => *a,
            (None, None) => return Ok(None),
        };
        for axis in [&mut self.by_x, &mut self.by_y] {
            while axis.first() == Some(&owner) {
                work.step()?;
                *axis = &axis[1..];
            }
        }
        Ok(Some(owner))
    }
}

pub(super) struct ProximityIndex {
    columns: HashMap<u64, Vec<usize>>,
}

impl ProximityIndex {
    pub(super) fn new(
        xs: &[f64],
        scope: IndexBounds<'_>,
        work: &mut IndexWork<'_>,
    ) -> Result<Self, IndexError> {
        let mut columns = HashMap::with_capacity(xs.len());
        for &x in xs {
            work.step()?;
            let mut nearby = Vec::new();
            for (node, bounds) in scope.blockers() {
                work.step()?;
                if scope.blocks(node)
                    && bounds.left - MIN_ROUTE_NODE_CLEARANCE <= x
                    && x <= bounds.right + MIN_ROUTE_NODE_CLEARANCE
                {
                    nearby.push(node);
                }
            }
            columns.insert(key(x), nearby);
        }
        work.check()?;
        Ok(Self { columns })
    }

    pub(super) fn near(
        &self,
        bounds: &[Bounds],
        point: Point,
        work: &mut IndexWork<'_>,
    ) -> Result<bool, IndexError> {
        work.step()?;
        if let Some(nodes) = self.columns.get(&key(point.x)) {
            for &node in nodes {
                work.step()?;
                if bounds[node].near(point) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests;
