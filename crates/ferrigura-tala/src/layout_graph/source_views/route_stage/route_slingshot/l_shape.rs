// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/slingshot.go (findLShapedRoute).

use std::cmp::Ordering;

use super::*;

impl<H> FlightSearch<'_, '_, H> {
    pub(super) fn find_l_shaped_route<W: SlingshotWork>(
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
            let [source_ports, target_ports] = self.ports(vertical, true, work)?;
            let flight = self.diagonal.flight(vertical);
            for from in source_ports {
                work.step()?;
                let mut current = from;
                while let Some(next) = self.next(current, flight, work)? {
                    if flight.overshot(self.point(next), &self.nodes[1], true)
                        || self.occupies([current, next], work)?
                    {
                        break;
                    }
                    current = next;
                    if flight.undershot(self.point(next), &self.nodes[1]) {
                        continue;
                    }
                    for &to in &target_ports {
                        work.step()?;
                        let [anchor, landing] = [self.point(next), self.point(to)];
                        if vertical && anchor.y != landing.y || !vertical && anchor.x != landing.x {
                            continue;
                        }
                        if let Some(result) =
                            self.l_candidate(from, next, to, vertical, best.distance, work)?
                        {
                            best = result;
                        }
                    }
                }
            }
        }
        Ok(best)
    }

    fn l_candidate<W: SlingshotWork>(
        &mut self,
        source: usize,
        anchor: usize,
        target: usize,
        vertical: bool,
        best: f64,
        work: &mut W,
    ) -> Result<Option<SlingshotResult>, Error>
    where
        H: SlingshotHistory<W>,
    {
        if self.hits_node([source, anchor], work)? || self.hits_node([target, anchor], work)? {
            return Ok(None);
        }
        let mut distance = self.distance([source, anchor]) + self.distance([target, anchor]);
        if distance == 0.0 {
            return Ok(None);
        }
        for pair in [[source, anchor], [anchor, target]] {
            if self.crosses(pair, work)? {
                distance += self.geometry.crossing_cost;
            }
        }
        distance = self.add_preference(distance, vertical);
        if distance.partial_cmp(&best) != Some(Ordering::Less) {
            return Ok(None);
        }
        let Some(launch) = self.fill(source, anchor, work)? else {
            return Ok(None);
        };
        let Some(mut landing) = self.fill(anchor, target, work)? else {
            return Ok(None);
        };
        landing.push(target);
        if self.shares(&landing, work)? {
            return Ok(None);
        }
        let mut path = vec![self.centers[0]];
        path.extend(launch);
        path.extend(landing);
        path.push(self.centers[1]);
        if self.duplicate(&path, [source, target], work)? {
            return Ok(None);
        }
        distance += self.label_penalty(&path, work)?;
        Ok((distance < best).then_some(SlingshotResult {
            vertices: path,
            distance,
        }))
    }

    fn duplicate<W: SlingshotWork>(
        &self,
        path: &[usize],
        ports: [usize; 2],
        work: &mut W,
    ) -> Result<bool, Error>
    where
        H: SlingshotHistory<W>,
    {
        let ports = ports.map(|slot| self.point(slot));
        for index in 0..self.history.len() {
            work.step()?;
            let route = self.history.route(index);
            if route.ports != ports || route.points.len() != path.len() {
                continue;
            }
            let mut duplicate = true;
            for (&expected, &vertex) in route.points[2..path.len() - 2]
                .iter()
                .zip(&path[2..path.len() - 2])
            {
                work.step()?;
                if expected != self.point(vertex) {
                    duplicate = false;
                    break;
                }
            }
            if duplicate {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
