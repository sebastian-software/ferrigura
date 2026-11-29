// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA: internal/placement/{cluster_connections,cluster_optimization}.go.

use std::collections::HashMap;

use crate::layout_graph::{Arrangement, leaf_clusters::NODE_GAP};
use crate::{Error, Point};

use super::super::precision_compare;
use super::{Axis, Bounds, ClusterLink, Refinement, Work, end, start};

#[derive(Clone, Copy)]
pub(crate) struct ClusterMember {
    pub id: i64,
    pub offset: Point,
    pub width: f64,
    pub height: f64,
}

impl ClusterMember {
    fn bounds(self) -> Bounds {
        Bounds::rectangle(self.offset, self.width, self.height)
    }
}

#[derive(Clone)]
pub(crate) struct ClusterRefinement {
    pub vessel: usize,
    pub arrangement: Arrangement,
    pub desired: Arrangement,
    pub external: Vec<usize>,
    pub members: Vec<ClusterMember>,
    pub padding: f64,
}

impl ClusterRefinement {
    pub(super) fn synchronize_members(
        &mut self,
        width: f64,
        height: f64,
        links: &mut [Option<ClusterLink>],
    ) -> Result<(), Error> {
        let mut cursor = 0.0;
        let mut offsets = HashMap::with_capacity(self.members.len());
        for member in &mut self.members {
            let (offset, length) = match self.arrangement {
                Arrangement::Row => (
                    Point {
                        x: cursor,
                        y: member.offset.y
                            + ((height - member.height) / 2.0 - member.offset.y).round(),
                    },
                    member.width,
                ),
                Arrangement::Column => (
                    Point {
                        x: member.offset.x
                            + ((width - member.width) / 2.0 - member.offset.x).round(),
                        y: cursor,
                    },
                    member.height,
                ),
            };
            member.offset = offset;
            offsets.insert(member.id, offset);
            cursor += length + self.padding;
        }
        for link in links
            .iter_mut()
            .flatten()
            .filter(|link| link.vessel == self.vessel)
        {
            link.arrangement = self.arrangement;
            link.member_offset = offsets
                .get(&link.member)
                .copied()
                .ok_or(Error::InvalidGraph)?;
        }
        Ok(())
    }

    pub(crate) fn mirror_members(&mut self, vessel: &crate::NodeGeometry, axes: (bool, bool)) {
        for member in &mut self.members {
            if axes.0 {
                member.offset.x = vessel.width - member.offset.x - member.width;
            }
            if axes.1 {
                member.offset.y = vessel.height - member.offset.y - member.height;
            }
        }
    }
}

impl Refinement<'_> {
    pub(super) fn optimize_clusters(
        &mut self,
        clusters: &mut [ClusterRefinement],
        links: &mut [Option<ClusterLink>],
        only_flip: bool,
        work: &mut Work,
    ) -> Result<bool, Error> {
        let mut changed = false;
        for cluster in clusters {
            cluster.desired = self.desired_arrangement(cluster);
            if cluster.arrangement != cluster.desired {
                if !self.flip_cluster(cluster, links, work)? {
                    continue;
                }
                changed = true;
            }
            if only_flip || cluster.external.is_empty() {
                continue;
            }
            changed |= self.align_cluster(cluster, work)?;
        }
        Ok(changed)
    }

    fn flip_cluster(
        &mut self,
        cluster: &mut ClusterRefinement,
        links: &mut [Option<ClusterLink>],
        work: &mut Work,
    ) -> Result<bool, Error> {
        let before = self.nodes.clone();
        let vessel = cluster.vessel;
        let old = &before[vessel];
        let arrangement = cluster.desired;
        let [width, height, padding] = cluster.rotated_dimensions()?;
        let body = &mut self.nodes[vessel];
        body.width = width;
        body.height = height;
        match arrangement {
            Arrangement::Row => body.x += ((old.width - width) / 2.0).round(),
            Arrangement::Column => body.y += ((old.height - height) / 2.0).round(),
        }
        let trial = self
            .validate_move(&before, &[vessel], work)
            .and_then(|valid| {
                if valid {
                    return Ok(true);
                }
                self.nodes[vessel].x = old.x;
                self.nodes[vessel].y = old.y;
                self.validate_move(&before, &[vessel], work)
            });
        if trial != Ok(true) {
            self.nodes[vessel] = old.clone();
            return trial;
        }

        work.add(cluster.members.len() + links.len())?;
        cluster.arrangement = arrangement;
        cluster.padding = padding;
        cluster.synchronize_members(width, height, links)?;
        self.scorer.set_clusters(links);
        Ok(true)
    }

    fn desired_arrangement(&self, cluster: &ClusterRefinement) -> Arrangement {
        let center = self.center(cluster.vessel);
        let mut horizontal = 0;
        let mut vertical = 0;
        for &external in &cluster.external {
            match self.orientation(cluster.vessel, external) {
                Some(-2 | 2) => horizontal += 1,
                Some(0 | 4) => vertical += 1,
                Some(_) => {
                    let other = self.center(external);
                    let x = (center.x - other.x).abs();
                    let y = (center.y - other.y).abs();
                    horizontal += usize::from(x > y);
                    vertical += usize::from(y > x);
                }
                None => {}
            }
        }
        match horizontal.cmp(&vertical) {
            std::cmp::Ordering::Less => Arrangement::Row,
            std::cmp::Ordering::Equal => cluster.desired,
            std::cmp::Ordering::Greater => Arrangement::Column,
        }
    }

    fn align_cluster(
        &mut self,
        cluster: &ClusterRefinement,
        work: &mut Work,
    ) -> Result<bool, Error> {
        let across = match cluster.arrangement {
            Arrangement::Row => Axis::Horizontal,
            Arrangement::Column => Axis::Vertical,
        };
        let coordinate = |point: Point| match across {
            Axis::Horizontal => point.x,
            Axis::Vertical => point.y,
        };
        let shift = |distance: f64| match across {
            Axis::Horizontal => Point {
                x: distance.round(),
                y: 0.0,
            },
            Axis::Vertical => Point {
                x: 0.0,
                y: distance.round(),
            },
        };
        let vessel = cluster.vessel;
        let vessel_center = coordinate(self.center(vessel));
        let mut total = 0.0;
        let mut external_moves = Vec::new();
        for &external in &cluster.external {
            let body = &self.nodes[external];
            let group = &self.nodes[vessel];
            let center = coordinate(self.center(external));
            total += center;
            if start(across, body) <= end(across, group)
                && end(across, body) >= start(across, group)
            {
                external_moves.push((external, shift(vessel_center - center)));
            }
        }
        let count = u32::try_from(cluster.external.len()).map_err(|_| Error::WorkLimit)?;
        let vessel_moves = [(vessel, shift(total / f64::from(count) - vessel_center))];
        let before = self.nodes.clone();
        let mut best_score = self.score(work)?;
        let mut best = None;
        for moves in [vessel_moves.as_slice(), &external_moves] {
            let indexes = moves.iter().map(|&(node, _)| node).collect::<Vec<_>>();
            self.apply_cluster_moves(moves);
            let score = self
                .validate_move(&before, &indexes, work)
                .and_then(|valid| {
                    if valid {
                        self.score(work).map(Some)
                    } else {
                        Ok(None)
                    }
                });
            self.nodes.clone_from(&before);
            if let Some(score) = score?
                && precision_compare(score, best_score).is_lt()
            {
                best_score = score;
                best = Some(moves);
            }
        }
        let Some(moves) = best else { return Ok(false) };
        self.apply_cluster_moves(moves);
        self.reduce_cluster_gap(vessel, across.opposite(), work)?;
        Ok(true)
    }

    fn apply_cluster_moves(&mut self, moves: &[(usize, Point)]) {
        for &(node, delta) in moves {
            let body = &self.nodes[node];
            self.move_subtree(
                node,
                Point {
                    x: body.x + delta.x,
                    y: body.y + delta.y,
                },
            );
        }
        self.wrap_containers();
    }
}

impl ClusterRefinement {
    fn rotated_dimensions(&self) -> Result<[f64; 3], Error> {
        let count = f64::from(u32::try_from(self.members.len()).map_err(|_| Error::WorkLimit)?);
        if count < 2.0 {
            return Err(Error::InvalidGraph);
        }
        let mut maximum_width: f64 = 0.0;
        let mut maximum_height: f64 = 0.0;
        let mut axis_measurement = 0.0;
        for member in &self.members {
            maximum_width = maximum_width.max(member.width);
            maximum_height = maximum_height.max(member.height);
            axis_measurement += match self.desired {
                Arrangement::Row => member.width,
                Arrangement::Column => member.height,
            };
        }
        let requested = NODE_GAP.max((axis_measurement / count).round().ceil() * 0.1);
        let positioned = self
            .members
            .windows(2)
            .map(|pair| pair[0].bounds().distance_to(pair[1].bounds()))
            .sum::<f64>()
            / (count - 1.0);
        let padding = if positioned > 0.0 {
            positioned.min(requested)
        } else {
            requested
        }
        .round();
        let spaces = (count - 1.0) * padding;
        Ok(match self.desired {
            Arrangement::Row => [maximum_width * count + spaces, maximum_height, padding],
            Arrangement::Column => [maximum_width, maximum_height * count + spaces, padding],
        })
    }
}
