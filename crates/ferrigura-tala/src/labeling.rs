// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde:
// internal/labeling/{model,placement,guard,edge_placement}.go.

use serde::{Deserialize, Serialize};

use crate::geometry::Box;
use crate::label_geometry::PADDING;
use crate::label_geometry::route::source_label_route_length;
use crate::label_geometry::shared_segments::{SharedSegments, shared_segment_boxes};
use crate::layout_graph::geometry::{
    box_covers as covers, box_overlaps_line, boxes_overlap as overlaps,
};
use crate::limits::Cancellation;
use crate::route_output::{Anchor, RoutedLabel, guarded_route_length};
use crate::{Error, Point};

mod guard;
mod ordinary;
pub(crate) use guard::{LabelWork, MAX_WORK};
pub(crate) use ordinary::clusters::{
    ClusterSearch, Endpoint as ClusterEndpoint, intervals_overlap as cluster_intervals_overlap,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use ordinary::place_new_edges;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use ordinary::{OrdinaryLabels, place_compound};
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use ordinary::{initialized_caption, place_shaped_ordinary};

pub(crate) fn best_clear_pair(
    next: &[LabelCandidate],
    previous: &[LabelCandidate],
    work: &mut LabelWork<'_>,
) -> Result<Option<(LabelCandidate, LabelCandidate)>, Error> {
    let mut best = None;
    let mut score = f64::INFINITY;
    for &old in previous {
        for &new in next {
            work.add(1)?;
            if overlaps(old.body, new.body, 0.0) {
                continue;
            }
            let combined = old.score + new.score + f64::from(overlaps(old.body, new.body, PADDING));
            if combined < score {
                score = combined;
                best = Some((new, old));
            }
        }
    }
    Ok(best)
}

const STROKE_WIDTH: f64 = 3.0;
const SEARCH_INTERVAL: f64 = 0.025;
const PREFERRED: [Anchor; 9] = [
    Anchor::OutsideTopCenter,
    Anchor::OutsideBottomCenter,
    Anchor::OutsideTopLeft,
    Anchor::OutsideTopRight,
    Anchor::OutsideBottomLeft,
    Anchor::OutsideBottomRight,
    Anchor::InsideMiddleCenter,
    Anchor::InsideMiddleLeft,
    Anchor::InsideMiddleRight,
];

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeObstacle {
    pub body: Box,
    pub is_container: bool,
}

/// A non-cluster edge and the geometry present when its label is placed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelScenario {
    pub route: usize,
    pub routes: Vec<Vec<Point>>,
    pub hint: Option<Anchor>,
    pub percentage: f64,
    pub width: f64,
    pub height: f64,
    pub ancestors: Vec<NodeObstacle>,
    pub others: Vec<NodeObstacle>,
    pub labels: Vec<Box>,
    pub shared: Vec<Box>,
    pub repair_conflicts: Option<u32>,
}

#[derive(Clone, Copy)]
struct Scenario<'a> {
    route: usize,
    routes: LabelRoutes<'a>,
    hint: Option<Anchor>,
    percentage: f64,
    width: f64,
    height: f64,
    ancestors: &'a [NodeObstacle],
    others: &'a [NodeObstacle],
    labels: &'a [Box],
    shared: &'a [Box],
    repair_conflicts: Option<u32>,
    cluster: Option<&'a ClusterSearch>,
}

impl<'a> From<&'a LabelScenario> for Scenario<'a> {
    fn from(scenario: &'a LabelScenario) -> Self {
        Self {
            route: scenario.route,
            routes: LabelRoutes::Projected(&scenario.routes),
            hint: scenario.hint,
            percentage: scenario.percentage,
            width: scenario.width,
            height: scenario.height,
            ancestors: &scenario.ancestors,
            others: &scenario.others,
            labels: &scenario.labels,
            shared: &scenario.shared,
            repair_conflicts: scenario.repair_conflicts,
            cluster: None,
        }
    }
}

#[derive(Clone, Copy)]
enum LabelRoutes<'a> {
    Projected(&'a [Vec<Point>]),
    Source(&'a [&'a [Point]]),
}

impl<'a> LabelRoutes<'a> {
    fn get(self, index: usize) -> Option<&'a [Point]> {
        match self {
            Self::Projected(routes) => routes.get(index).map(Vec::as_slice),
            Self::Source(routes) => routes.get(index).copied(),
        }
    }

    fn len(self) -> usize {
        match self {
            Self::Projected(routes) => routes.len(),
            Self::Source(routes) => routes.len(),
        }
    }

    fn iter(self) -> impl Iterator<Item = &'a [Point]> {
        (0..self.len()).map(move |index| self.get(index).expect("valid route index"))
    }

    fn length(self, index: usize, work: &mut LabelWork<'_>) -> Result<f64, Error> {
        let points = self.get(index).ok_or(Error::InvalidGraph)?;
        match self {
            Self::Projected(_) => guarded_route_length(points, || work.add(1)),
            Self::Source(_) => source_label_route_length(points, || work.add(1)),
        }
    }

    fn top_left(self, index: usize, label: RoutedLabel) -> Result<Point, Error> {
        let points = self.get(index).ok_or(Error::InvalidGraph)?;
        let value = match self {
            Self::Projected(_) => label.top_left(points, STROKE_WIDTH),
            Self::Source(_) => label.source_top_left(points, STROKE_WIDTH),
        };
        value.ok_or(Error::InvalidGraph)
    }
}

pub(crate) struct SourceEdgeLabelSearch<'a> {
    pub(crate) route: usize,
    pub(crate) routes: &'a [&'a [Point]],
    pub(crate) hint: Option<Anchor>,
    pub(crate) percentage: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) ancestors: &'a [NodeObstacle],
    pub(crate) others: &'a [NodeObstacle],
    pub(crate) labels: &'a [Box],
    pub(crate) shared: &'a [Box],
    pub(crate) repair_conflicts: Option<u32>,
    pub(crate) cluster: Option<&'a ClusterSearch>,
}

impl SourceEdgeLabelSearch<'_> {
    pub(crate) fn pick(self, work: &mut LabelWork<'_>) -> Result<LabelSelection, Error> {
        select_with_budget(
            Scenario {
                route: self.route,
                routes: LabelRoutes::Source(self.routes),
                hint: self.hint,
                percentage: self.percentage,
                width: self.width,
                height: self.height,
                ancestors: self.ancestors,
                others: self.others,
                labels: self.labels,
                shared: self.shared,
                repair_conflicts: self.repair_conflicts,
                cluster: self.cluster,
            },
            work,
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct LabelCandidate {
    pub anchor: Anchor,
    pub percentage: f64,
    pub body: Box,
    pub score: f64,
    pub conflicts: u32,
    pub blocker: Option<usize>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct LabelSelection {
    pub best: LabelCandidate,
    pub choices: Vec<LabelCandidate>,
}

/// Chooses the edge label with the fewest exact shape and label intersections.
/// Equal candidates are ordered by clearance penalties and source preference.
/// When repairing a collision, it also returns the admissible alternatives.
///
/// # Errors
/// Rejects invalid geometry or a search that exceeds the label work limit.
pub fn select(scenario: &LabelScenario) -> Result<LabelSelection, Error> {
    let scenario = Scenario::from(scenario);
    let route = scenario
        .routes
        .get(scenario.route)
        .ok_or(Error::InvalidGraph)?;
    if route.len() < 2
        || !scenario.width.is_finite()
        || !scenario.height.is_finite()
        || scenario.width < 0.0
        || scenario.height < 0.0
        || !(0.0..=1.0).contains(&scenario.percentage)
        || scenario
            .routes
            .iter()
            .flatten()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
        || scenario
            .ancestors
            .iter()
            .chain(scenario.others)
            .any(|node| !node.body.valid())
        || scenario
            .labels
            .iter()
            .chain(scenario.shared)
            .any(|rect| !rect.valid())
    {
        return Err(Error::InvalidGraph);
    }

    let mut work = LabelWork::new(Cancellation::None, MAX_WORK)?;
    select_with_budget(scenario, &mut work)
}

fn select_with_budget(
    scenario: Scenario<'_>,
    work: &mut LabelWork<'_>,
) -> Result<LabelSelection, Error> {
    let mut search = Search {
        scenario,
        work,
        best: None,
        choices: Vec::new(),
    };
    let mut search_range = None;
    for anchor in positions(
        scenario.hint,
        scenario.cluster.and_then(|cluster| cluster.preference),
    ) {
        search.work.add(1)?;
        if search.found_clear_position() {
            break;
        }
        if unlocked(anchor) && scenario.percentage == 0.0 {
            let (mut percentage, end) = match search_range {
                Some(range) => range,
                None => {
                    let path = scenario
                        .routes
                        .get(scenario.route)
                        .ok_or(Error::InvalidGraph)?;
                    let length = scenario.routes.length(scenario.route, search.work)?;
                    let range = scenario.cluster.map_or((0.0, 1.0), |cluster| {
                        cluster
                            .endpoint
                            .search_range(path, length, scenario.width, scenario.height)
                    });
                    search_range = Some(range);
                    range
                }
            };
            while percentage < end {
                search.work.add(1)?;
                search.consider(anchor, percentage)?;
                if search.found_clear_position() {
                    break;
                }
                percentage += SEARCH_INTERVAL;
            }
        } else {
            search.consider(anchor, scenario.percentage)?;
        }
    }
    search.work.finish()?;
    Ok(LabelSelection {
        best: search.best.ok_or(Error::InvalidGraph)?,
        choices: search.choices,
    })
}

/// Computes the obstacles where a caption could be ambiguous because routes share a leg.
/// # Errors
/// Returns an error if the shared-segment search exceeds the work limit.
pub fn shared_obstacles(paths: &[Vec<Point>]) -> Result<Vec<Box>, Error> {
    let mut work = LabelWork::new(Cancellation::None, MAX_WORK)?;
    guarded_shared_obstacles(paths, || work.add(1))
}

pub(crate) fn guarded_shared_obstacles(
    paths: &[impl AsRef<[Point]>],
    step: impl FnMut() -> Result<(), Error>,
) -> Result<Vec<Box>, Error> {
    shared_segment_boxes(
        paths.iter().map(AsRef::as_ref),
        SharedSegments::LabelPlacement,
        step,
    )
}

fn positions(hint: Option<Anchor>, cluster_preference: Option<Anchor>) -> Vec<Anchor> {
    let mut positions = Vec::with_capacity(12);
    match (hint, cluster_preference) {
        (Some(Anchor::UnlockedMiddle), _) => {
            positions.extend([
                Anchor::UnlockedMiddle,
                Anchor::UnlockedTop,
                Anchor::UnlockedBottom,
            ]);
            positions.extend(PREFERRED);
        }
        (Some(anchor), _) if unlocked(anchor) => {
            positions.extend([anchor, anchor.mirrored(), Anchor::UnlockedMiddle]);
            positions.extend(PREFERRED);
        }
        (_, Some(preferred)) => {
            if preferred != Anchor::UnlockedMiddle {
                positions.push(preferred);
            }
            positions.push(Anchor::UnlockedMiddle);
            positions.extend(PREFERRED);
        }
        _ => {
            positions.extend(PREFERRED);
            positions.extend([
                Anchor::UnlockedTop,
                Anchor::UnlockedBottom,
                Anchor::UnlockedMiddle,
            ]);
        }
    }
    positions
}

pub(crate) fn unlocked(anchor: Anchor) -> bool {
    matches!(
        anchor,
        Anchor::UnlockedTop | Anchor::UnlockedMiddle | Anchor::UnlockedBottom
    )
}

fn on_route(anchor: Anchor) -> bool {
    matches!(
        anchor,
        Anchor::InsideMiddleLeft
            | Anchor::InsideMiddleCenter
            | Anchor::InsideMiddleRight
            | Anchor::UnlockedMiddle
    )
}

struct Search<'scene, 'budget, 'cancel> {
    scenario: Scenario<'scene>,
    work: &'budget mut LabelWork<'cancel>,
    best: Option<LabelCandidate>,
    choices: Vec<LabelCandidate>,
}

impl Search<'_, '_, '_> {
    fn found_clear_position(&self) -> bool {
        self.scenario.repair_conflicts.is_none()
            && self
                .best
                .is_some_and(|candidate| candidate.conflicts == 0 && candidate.score == 0.0)
    }

    fn consider(&mut self, anchor: Anchor, percentage: f64) -> Result<(), Error> {
        let scenario = self.scenario;
        let route = scenario
            .routes
            .get(scenario.route)
            .ok_or(Error::InvalidGraph)?;
        self.work.add(1)?;
        for _ in 0..2 {
            self.work.add(route.len())?;
        }
        let label = RoutedLabel {
            anchor,
            percentage,
            width: scenario.width,
            height: scenario.height,
        };
        let point = scenario.routes.top_left(scenario.route, label)?;
        self.work.finish()?;
        let body = Box {
            x: point.x,
            y: point.y,
            width: label.width,
            height: label.height,
        };
        let area = label.width * label.height;
        if !body.valid() || !area.is_finite() {
            return Err(Error::InvalidGraph);
        }

        if scenario.cluster.is_some() {
            for _ in 1..scenario.routes.len() {
                self.work.add(1)?;
            }
        }
        let ancestors = shape_overlaps(body, scenario.ancestors, true, self.work)?;
        let others = shape_overlaps(body, scenario.others, false, self.work)?;
        let edge_overlaps = self.edge_overlaps(body, anchor)?;
        let (padded_labels, exact_labels, blocker) = self.label_overlaps(body)?;
        let mut shared = 0;
        for &rect in scenario.shared {
            self.work.add(1)?;
            shared += u32::from(overlaps(body, rect, PADDING));
        }

        let mut score = 0.0;
        if area > 0.0 {
            score = (ancestors.area + others.area) / area * 2.0;
        }
        score += f64::from(exact_labels) * 10.0;
        score += f64::from(padded_labels + exact_labels.div_ceil(2));
        score += f64::from(ancestors.count + others.count) * 2.0;
        score += f64::from(edge_overlaps) * 2.0;
        score += f64::from(shared);
        let exact_shapes = ancestors.exact + others.exact;
        let mut candidate = LabelCandidate {
            anchor,
            percentage,
            body,
            score,
            conflicts: exact_shapes + exact_labels,
            blocker: None,
        };
        if self.best.is_none_or(|best| {
            candidate.conflicts < best.conflicts
                || candidate.conflicts == best.conflicts && candidate.score < best.score
        }) {
            self.best = Some(candidate);
        }
        if exact_shapes == 0 && scenario.repair_conflicts == Some(exact_labels) {
            candidate.blocker = blocker;
            self.choices.push(candidate);
        }
        Ok(())
    }

    fn edge_overlaps(&mut self, body: Box, anchor: Anchor) -> Result<u32, Error> {
        let scenario = self.scenario;
        let mut totals = [0u32; 2];
        for (count, padding) in totals.iter_mut().zip([PADDING, 0.0]) {
            let weighted = scenario
                .cluster
                .map_or([].as_slice(), |cluster| cluster.weighted_routes.as_slice());
            let routes = scenario
                .routes
                .iter()
                .enumerate()
                .filter(|&(index, _)| index != scenario.route || !on_route(anchor))
                .map(|(_, route)| route)
                .chain(
                    weighted
                        .iter()
                        .map(|&index| scenario.routes.get(index).expect("valid weighted route")),
                );
            for route in routes {
                self.work.add(1)?;
                for pair in route.windows(2) {
                    self.work.add(1)?;
                    *count += u32::from(box_overlaps_line(body, pair[0], pair[1], padding));
                }
            }
        }
        Ok(totals[0] + totals[1].div_ceil(2))
    }

    fn label_overlaps(&mut self, body: Box) -> Result<(u32, u32, Option<usize>), Error> {
        let labels = self.scenario.labels;
        let (mut padded, mut exact, mut blocker) = (0, 0, None);
        for (index, &rect) in labels.iter().enumerate() {
            self.work.add(1)?;
            if overlaps(body, rect, PADDING) {
                padded += 1;
                if overlaps(body, rect, 0.0) {
                    exact += 1;
                    blocker = Some(index);
                }
            }
        }
        Ok((padded, exact, blocker))
    }
}

#[derive(Default)]
struct Overlap {
    area: f64,
    count: u32,
    exact: u32,
}

fn shape_overlaps(
    body: Box,
    nodes: &[NodeObstacle],
    partial: bool,
    work: &mut LabelWork<'_>,
) -> Result<Overlap, Error> {
    let mut total = Overlap::default();
    for node in nodes {
        work.add(1)?;
        let other = node.body;
        if !overlaps(body, other, PADDING) || partial && covers(other, body) {
            continue;
        }
        if overlaps(body, other, 0.0) {
            let width = body.right().min(other.right()) - body.x.max(other.x);
            let height = body.bottom().min(other.bottom()) - body.y.max(other.y);
            total.area += width * height;
            total.count += 1;
            total.exact += 1;
        }
        if !node.is_container {
            total.area += body.width * body.height;
            total.count += 1;
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_pinned_go_edge_label_repair_search() {
        #[derive(Deserialize)]
        struct Fixture {
            input: LabelScenario,
            expected: LabelSelection,
        }
        let fixture: Fixture =
            serde_json::from_str(include_str!("labeling/library-repair.json")).unwrap();
        assert_eq!(select(&fixture.input).unwrap(), fixture.expected);
    }
}
