// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_lines.go.

use super::{SourceOvg, coordinate};
use crate::fast_hash::FastHashMap;
use crate::{
    ovg_seed::point_key,
    ovg_seed::scratch_pool::{MAX_POOLED_ROUTE_SEARCH_NODES, RouteScratchPool},
};

static OVG_LINE_SCRATCH: RouteScratchPool<LineScratch> = RouteScratchPool::new();

pub(super) struct LineScratchLease(Option<LineScratch>);

impl LineScratchLease {
    pub(super) fn take() -> Self {
        Self(Some(OVG_LINE_SCRATCH.take()))
    }

    pub(super) fn scratch(&mut self) -> &mut LineScratch {
        self.0.as_mut().expect("line scratch is leased")
    }
}

impl Drop for LineScratchLease {
    fn drop(&mut self) {
        if let Some(scratch) = self.0.take() {
            scratch.release(&OVG_LINE_SCRATCH);
        }
    }
}

#[derive(Default)]
pub(super) struct LineScratch {
    pub(super) eligible: Vec<usize>,
    grouping: LineGrouping,
    pub(super) horizontal: LineGroups,
    pub(super) vertical: LineGroups,
}

impl LineScratch {
    pub(super) fn group(&mut self, ovg: &SourceOvg) {
        self.grouping
            .group(ovg, &self.eligible, 1, &mut self.horizontal);
        self.grouping
            .group(ovg, &self.eligible, 0, &mut self.vertical);
    }

    fn retainable(&self) -> bool {
        [
            self.eligible.capacity(),
            self.grouping.assignment.capacity(),
            // Rust exposes the actual retained table storage.
            self.grouping.index.capacity(),
            self.grouping.lines.capacity(),
            self.grouping.order.capacity(),
            self.horizontal.storage(),
            self.vertical.storage(),
        ]
        .into_iter()
        .all(|capacity| capacity <= MAX_POOLED_ROUTE_SEARCH_NODES)
    }

    fn release(mut self, pool: &RouteScratchPool<Self>) {
        if self.retainable() {
            self.eligible.clear();
            self.grouping.reset();
            self.horizontal.clear();
            self.vertical.clear();
            pool.put(self);
        }
    }
}

#[derive(Default)]
pub(super) struct LineGroups {
    positions: Vec<f64>,
    starts: Vec<usize>,
    nodes: Vec<usize>,
}

impl LineGroups {
    pub(super) fn len(&self) -> usize {
        self.positions.len()
    }

    pub(super) fn line(&mut self, index: usize) -> (f64, &mut [usize]) {
        (
            self.positions[index],
            &mut self.nodes[self.starts[index]..self.starts[index + 1]],
        )
    }

    fn storage(&self) -> usize {
        self.positions
            .capacity()
            .max(self.starts.capacity())
            .max(self.nodes.capacity())
    }

    fn clear(&mut self) {
        self.positions.clear();
        self.starts.clear();
        self.nodes.clear();
    }
}

struct CountedLine {
    position: f64,
    count: usize,
    cursor: usize,
}

#[derive(Default)]
struct LineGrouping {
    assignment: Vec<Option<usize>>,
    index: FastHashMap<u64, usize>,
    lines: Vec<CountedLine>,
    order: Vec<usize>,
}

impl LineGrouping {
    fn group(&mut self, ovg: &SourceOvg, eligible: &[usize], axis: usize, result: &mut LineGroups) {
        self.reset();
        result.clear();
        for &slot in eligible {
            let point = ovg.vertices[slot].point;
            let position = coordinate(point, axis);
            if position.is_nan() {
                // Go sorts one empty row for each NaN insertion.
                self.lines.push(CountedLine {
                    position,
                    count: 0,
                    cursor: 0,
                });
                self.assignment.push(None);
                continue;
            }
            let (x, y) = point_key(point);
            let key = [x, y][axis];
            let index = *self.index.entry(key).or_insert_with(|| {
                let index = self.lines.len();
                self.lines.push(CountedLine {
                    position,
                    count: 0,
                    cursor: 0,
                });
                index
            });
            self.lines[index].position = position;
            self.lines[index].count += 1;
            self.assignment.push(Some(index));
        }
        self.order.extend(0..self.lines.len());
        self.order.sort_unstable_by(|&a, &b| {
            let [left, right] = [self.lines[a].position, self.lines[b].position];
            left.partial_cmp(&right)
                .unwrap_or_else(|| right.is_nan().cmp(&left.is_nan()))
                .then(a.cmp(&b))
        });
        result.starts.push(0);
        let mut cursor = 0;
        for &index in &self.order {
            let line = &mut self.lines[index];
            result.positions.push(line.position);
            line.cursor = cursor;
            cursor += line.count;
            result.starts.push(cursor);
        }
        result.nodes.resize(cursor, 0);
        for (&slot, &index) in eligible.iter().zip(&self.assignment) {
            if let Some(index) = index {
                let line = &mut self.lines[index];
                result.nodes[line.cursor] = slot;
                line.cursor += 1;
            }
        }
    }

    fn reset(&mut self) {
        self.assignment.clear();
        self.index.clear();
        self.lines.clear();
        self.order.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Point, layout_graph::source_views::route_stage::tree_lane::TreeVisibility};

    #[test]
    fn source_ovg_line_pool_rejects_oversized_eligible_and_vertical_buffers() {
        let pool = RouteScratchPool::<LineScratch>::new();
        let mut lines = pool.take();
        assert!(lines.retainable());
        println!(
            "TALA_SOURCE_ROUTING_BOUND empty-line {}",
            lines.retainable()
        );
        lines
            .eligible
            .reserve_exact(MAX_POOLED_ROUTE_SEARCH_NODES + 1);
        assert!(!lines.retainable());
        println!("TALA_SOURCE_ROUTING_BOUND eligible {}", lines.retainable());
        lines.release(&pool);

        let mut lines = pool.take();
        assert_eq!(lines.eligible.capacity(), 0);
        lines
            .vertical
            .nodes
            .resize(MAX_POOLED_ROUTE_SEARCH_NODES + 1, 0);
        assert!(!lines.retainable());
        println!("TALA_SOURCE_ROUTING_BOUND vertical {}", lines.retainable());
        lines.release(&pool);
        let lines = pool.take();
        assert_eq!(lines.vertical.storage(), 0);
    }

    #[test]
    fn source_ovg_line_pool_reuses_clean_contiguous_groups() {
        let pool = RouteScratchPool::<LineScratch>::new();
        let mut ovg = SourceOvg::new(Vec::new());
        for (x, y) in [(0.0, 10.0), (10.0, 20.0), (10.0, 10.0)] {
            ovg.insert_vertex(Point { x, y });
        }
        let mut lines = pool.take();
        lines.eligible.extend(&ovg.active);
        lines.group(&ovg);
        assert_eq!(lines.horizontal.line(0), (10.0, &mut [0, 2][..]));
        assert_eq!(lines.vertical.line(1), (10.0, &mut [1, 2][..]));
        let addresses = (
            lines.horizontal.nodes.as_ptr(),
            lines.vertical.nodes.as_ptr(),
        );
        lines.release(&pool);
        let mut lines = pool.take();
        assert!(lines.eligible.is_empty());
        assert!(lines.grouping.index.is_empty());
        assert!(lines.horizontal.nodes.is_empty());
        assert!(lines.vertical.nodes.is_empty());

        let mut next = SourceOvg::new(Vec::new());
        next.insert_vertex(Point { x: 30.0, y: 30.0 });
        lines.eligible.extend(&next.active);
        lines.group(&next);
        assert_eq!(lines.horizontal.line(0), (30.0, &mut [0][..]));
        assert_eq!(lines.vertical.line(0), (30.0, &mut [0][..]));
        assert_eq!(
            (
                lines.horizontal.nodes.as_ptr(),
                lines.vertical.nodes.as_ptr()
            ),
            addresses
        );
    }
}
