// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/slingshot.go (findSShapedRoute).

use std::cmp::Ordering;

use super::*;
use crate::fast_hash::FastHashMap;
use crate::ovg_seed::search::{TurnAxis, ideal_turn_axes};

#[derive(Default)]
struct Anchors {
    order: Vec<usize>,
    ports: FastHashMap<usize, usize>,
}

impl<H> FlightSearch<'_, '_, H> {
    pub(super) fn find_s_shaped_route<W: SlingshotWork>(
        &mut self,
        work: &mut W,
    ) -> Result<SlingshotResult, Error>
    where
        H: SlingshotHistory<W>,
    {
        work.bind()?;
        work.step()?;
        let mut best = SlingshotResult::empty(f64::INFINITY);
        for vertical in [self.vertical, !self.vertical] {
            work.step()?;
            let [source_ports, target_ports] = self.ports(vertical, false, work)?;
            let mut source = self.find_anchors(&source_ports, self.diagonal, vertical, 1, work)?;
            let target =
                self.find_anchors(&target_ports, self.diagonal.opposite(), vertical, 0, work)?;

            let axes = ideal_turn_axes(&self.nodes[0], &self.nodes[1]);
            let ideal = match axes[usize::from(vertical)] {
                TurnAxis::X(value) | TurnAxis::Y(value) => value,
            };
            reserve_sort(source.order.len(), work)?;
            source.order.sort_by(|&a, &b| {
                let distance = |slot| (self.axis(slot, vertical) - ideal).abs();
                distance(a)
                    .partial_cmp(&distance(b))
                    .unwrap_or(Ordering::Equal)
            });

            let mut target_by_axis: FastHashMap<u64, Vec<usize>> = FastHashMap::default();
            for &vertex in &target.order {
                work.step()?;
                target_by_axis
                    .entry(axis_key(self.axis(vertex, vertical)))
                    .or_default()
                    .push(vertex);
            }
            for source_anchor in source.order {
                work.step()?;
                let source_port = source.ports[&source_anchor];
                if let Some(aligned) =
                    target_by_axis.get(&axis_key(self.axis(source_anchor, vertical)))
                {
                    for &target_anchor in aligned {
                        work.step()?;
                        let target_port = target.ports[&target_anchor];
                        if let Some(result) = self.s_candidate(
                            [source_port, source_anchor, target_anchor, target_port],
                            vertical,
                            best.distance,
                            work,
                        )? {
                            best = result;
                        }
                    }
                }
            }
        }
        if best.distance != f64::INFINITY {
            best.distance += self.geometry.turn_cost * 2.0;
        }
        Ok(best)
    }

    fn find_anchors<W: SlingshotWork>(
        &mut self,
        ports: &[usize],
        orientation: Diagonal,
        vertical: bool,
        other_end: usize,
        work: &mut W,
    ) -> Result<Anchors, Error>
    where
        H: SlingshotHistory<W>,
    {
        let flight = orientation.flight(vertical);
        let mut anchors = Anchors::default();
        for &port in ports {
            work.step()?;
            let mut current = port;
            while let Some(next) = self.next(current, flight, work)? {
                if flight.overshot(self.point(next), &self.nodes[other_end], false)
                    || self.occupies([current, next], work)?
                {
                    break;
                }
                anchors.ports.insert(next, port);
                anchors.order.push(next);
                current = next;
            }
        }
        Ok(anchors)
    }

    fn s_candidate<W: SlingshotWork>(
        &mut self,
        [source, first, last, target]: [usize; 4],
        vertical: bool,
        best: f64,
        work: &mut W,
    ) -> Result<Option<SlingshotResult>, Error>
    where
        H: SlingshotHistory<W>,
    {
        let mut distance = 0.0;
        for pair in [[source, first], [first, last], [last, target]] {
            work.step()?;
            if self.hits_node(pair, work)? {
                return Ok(None);
            }
            distance += self.distance(pair);
            if self.crosses(pair, work)? {
                distance += self.geometry.crossing_cost;
            }
        }
        distance = self.add_preference(distance, vertical);
        if distance.partial_cmp(&best) != Some(Ordering::Less) {
            return Ok(None);
        }
        let Some(launch) = self.fill(source, first, work)? else {
            return Ok(None);
        };
        let Some(mut middle) = self.fill(first, last, work)? else {
            return Ok(None);
        };
        middle.push(last);
        if self.shares(&middle, work)? {
            return Ok(None);
        }
        middle.pop();
        let Some(landing) = self.fill(last, target, work)? else {
            return Ok(None);
        };
        let mut path = vec![self.centers[0]];
        path.extend(launch);
        path.extend(middle);
        path.extend(landing);
        path.extend([target, self.centers[1]]);

        distance += self.label_penalty(&path, work)?;
        Ok((distance < best).then_some(SlingshotResult {
            vertices: path,
            distance,
        }))
    }

    fn axis(&self, slot: usize, vertical: bool) -> f64 {
        let point = self.point(slot);
        if vertical { point.y } else { point.x }
    }
}

fn axis_key(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

fn reserve_sort(length: usize, work: &mut impl RouteScan) -> Result<(), Error> {
    if length < 2 {
        return work.step();
    }
    let levels = (length - 1).ilog2() + 1;
    if let Some(units) = length.checked_mul(levels as usize) {
        work.add(units)
    } else {
        work.check()?;
        Err(Error::WorkLimit)
    }
}
