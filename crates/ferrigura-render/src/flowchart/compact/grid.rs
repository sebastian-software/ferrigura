//! A staggered row can cover the gaps of the next row. Recover the shared
//! columns only when every route connects neighboring cells on one axis.

use std::collections::{HashMap, HashSet};

use crate::unified::data::LayoutData;
use crate::unified::geom::Point;

// A straight connector needs space for arrowheads but no corner radius.
const GAP: f64 = 36.0;

#[derive(Clone, Copy, Default)]
struct Track {
    index: usize,
    center: f64,
}

fn tracks(spans: impl Iterator<Item = (f64, f64)>) -> Option<Vec<Track>> {
    let mut spans: Vec<_> = spans
        .enumerate()
        .map(|(i, (c, size))| (i, c - size / 2.0, c + size / 2.0))
        .collect();
    spans.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    let mut result = vec![Track::default(); spans.len()];
    let mut rest = spans.as_slice();
    let mut offset = 0.0;
    let mut index = 0;
    while let Some(&(_, left, right)) = rest.first() {
        let mut common_end = right;
        let mut extent = right;
        let mut size = right - left;
        let mut count = 1;
        for &(_, start, end) in &rest[1..] {
            if start >= extent {
                break;
            }
            // Chained overlaps do not establish a common row or column.
            if start >= common_end {
                return None;
            }
            common_end = common_end.min(end);
            extent = extent.max(end);
            size = size.max(end - start);
            count += 1;
        }
        for &(i, _, _) in &rest[..count] {
            result[i] = Track {
                index,
                center: offset + size / 2.0,
            };
        }
        offset += size + GAP;
        index += 1;
        rest = &rest[count..];
    }
    Some(result)
}

pub(super) fn align(data: &mut LayoutData) -> Option<()> {
    if data.edges.is_empty()
        || data
            .edges
            .iter()
            .any(|e| e.points.len() != 2 || e.x.is_some() || e.y.is_some())
        || data.nodes.iter().any(|n| {
            n.is_group
                || !matches!(
                    n.shape.as_str(),
                    "squareRect" | "rect" | "rectangle" | "roundedRect"
                )
        })
    {
        return None;
    }
    let columns = tracks(
        data.nodes
            .iter()
            .map(|n| (n.x.unwrap_or_default(), n.width.unwrap_or_default())),
    )?;
    let rows = tracks(
        data.nodes
            .iter()
            .map(|n| (n.y.unwrap_or_default(), n.height.unwrap_or_default())),
    )?;
    let mut cells = HashSet::new();
    let mut ids = HashMap::new();
    for (i, node) in data.nodes.iter().enumerate() {
        if !cells.insert((columns[i].index, rows[i].index)) {
            return None;
        }
        ids.insert(&node.id, i);
    }
    let mut links = HashSet::new();
    let mut routes = Vec::new();
    for edge in &data.edges {
        let a = *ids.get(&edge.start)?;
        let b = *ids.get(&edge.end)?;
        if !links.insert((a.min(b), a.max(b))) {
            return None;
        }
        let dx = columns[a].index.abs_diff(columns[b].index);
        let dy = rows[a].index.abs_diff(rows[b].index);
        let [p, q] = [edge.points[0], edge.points[1]];
        let port = |i: usize, sign: f64| {
            Point::new(
                columns[i].center
                    + sign * dx as f64 * data.nodes[i].width.unwrap_or_default() / 2.0,
                rows[i].center + sign * dy as f64 * data.nodes[i].height.unwrap_or_default() / 2.0,
            )
        };
        let delta = match (dx, dy) {
            (1, 0) if p.y == q.y => q.x - p.x,
            (0, 1) if p.x == q.x => q.y - p.y,
            _ => return None,
        };
        let direction = delta.signum();
        let start = port(a, direction);
        let end = port(b, -direction);
        let length = end.x - start.x + end.y - start.y;
        if length.signum() != direction || length.abs() > delta.abs() {
            return None;
        }
        routes.push([start, end]);
    }
    // Commit only after checking every connector, including the last one.
    for (i, node) in data.nodes.iter_mut().enumerate() {
        node.x = Some(columns[i].center);
        node.y = Some(rows[i].center);
    }
    for (edge, route) in data.edges.iter_mut().zip(routes) {
        edge.points.copy_from_slice(&route);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unified::data::{Edge, Node};

    fn staggered() -> LayoutData {
        let nodes = [
            ("a", 50., 20.),
            ("b", 250., 20.),
            ("c", 100., 120.),
            ("d", 300., 120.),
        ]
        .into_iter()
        .map(|(id, x, y)| Node {
            id: id.into(),
            shape: "squareRect".into(),
            width: Some(100.),
            height: Some(40.),
            x: Some(x),
            y: Some(y),
            ..Default::default()
        })
        .collect();
        let edges = [
            ("a", "b", 100., 20., 200., 20.),
            ("b", "d", 275., 40., 275., 100.),
            ("d", "c", 250., 120., 150., 120.),
        ]
        .into_iter()
        .map(|(start, end, x, y, u, v)| Edge {
            start: start.into(),
            end: end.into(),
            points: vec![Point::new(x, y), Point::new(u, v)],
            ..Default::default()
        })
        .collect();
        LayoutData {
            nodes,
            edges,
            ..Default::default()
        }
    }

    #[test]
    fn aligns_staggered_rows_and_centers_ports_in_both_directions() {
        let mut data = staggered();
        assert_eq!(align(&mut data), Some(()));
        assert_eq!(data.nodes[0].x, data.nodes[2].x);
        assert_eq!(data.nodes[1].x, data.nodes[3].x);
        for (edge, (x, y, u, v)) in data.edges.iter().zip([
            (100., 20., 136., 20.),
            (186., 40., 186., 76.),
            (136., 96., 100., 96.),
        ]) {
            assert_eq!(edge.points, [Point::new(x, y), Point::new(u, v)]);
        }
    }

    #[test]
    fn keeps_original_geometry_for_labels_parallel_edges_and_shorter_routes() {
        let mut labeled = staggered();
        labeled.edges[2].x = Some(200.);
        labeled.edges[2].y = Some(120.);
        let mut parallel = staggered();
        parallel.edges.push(parallel.edges[0].clone());
        let mut short = staggered();
        short.edges[2].points[0].x = 180.;
        for mut data in [labeled, parallel, short] {
            assert_eq!(align(&mut data), None);
            assert_eq!(data.nodes[1].x, Some(250.));
            assert_eq!(data.edges[0].points[1].x, 200.);
        }
        assert!(tracks([(50., 100.), (125., 100.), (200., 100.)].into_iter()).is_none());
    }
}
