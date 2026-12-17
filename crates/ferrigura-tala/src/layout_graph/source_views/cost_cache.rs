// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/placement_cost.go.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use super::{AtomicRoutingCosts, GraphView, RoutingCosts};
use crate::fast_hash::{FastBuildHasher, FastHashMap};

/// A view owns one optional placement memo. Snapshots retain the same map,
/// even if the view's current cache is replaced before rollback.
pub(crate) struct EdgeLengthCache(Option<Arc<RwLock<FastHashMap<u64, f64>>>>);

impl Default for EdgeLengthCache {
    fn default() -> Self {
        Self(Some(Arc::new(RwLock::new(HashMap::with_hasher(
            FastBuildHasher,
        )))))
    }
}

impl EdgeLengthCache {
    fn alias(&self) -> Self {
        Self(self.0.clone())
    }

    pub(crate) fn get(&self, key: &u64) -> Option<f64> {
        self.0.as_ref().and_then(|cache| {
            cache
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .get(key)
                .copied()
        })
    }

    pub(crate) fn insert(&self, key: u64, value: f64) {
        if let Some(cache) = &self.0 {
            cache
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, value);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |cache| {
            cache.read().unwrap_or_else(PoisonError::into_inner).len()
        })
    }

    pub(super) fn contents(&self) -> FastHashMap<u64, f64> {
        self.0.as_ref().map_or_else(
            || HashMap::with_hasher(FastBuildHasher),
            |cache| cache.read().unwrap_or_else(PoisonError::into_inner).clone(),
        )
    }

    pub(super) fn extend(&self, entries: impl IntoIterator<Item = (u64, f64)>) {
        if let Some(cache) = &self.0 {
            cache
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(entries);
        }
    }

    pub(super) fn clear(&self) {
        if let Some(cache) = &self.0 {
            cache
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        }
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub(crate) struct PlacementCostSnapshot {
    cache: EdgeLengthCache,
    values: FastHashMap<u64, f64>,
    costs: RoutingCosts,
}

pub(crate) struct RoutingCostsGuard<'a> {
    target: &'a mut AtomicRoutingCosts,
    value: RoutingCosts,
}

impl Deref for RoutingCostsGuard<'_> {
    type Target = RoutingCosts;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.value
    }
}

impl DerefMut for RoutingCostsGuard<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.value
    }
}

impl Drop for RoutingCostsGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        *self.target.crossing.get_mut() = self.value.crossing.to_bits();
        *self.target.turn.get_mut() = self.value.turn.to_bits();
        *self.target.non_center_port.get_mut() = self.value.non_center_port.to_bits();
    }
}

impl GraphView {
    #[inline]
    pub(crate) fn routing_costs(&self) -> RoutingCosts {
        RoutingCosts {
            crossing: f64::from_bits(self.routing_costs.crossing.load(Ordering::Acquire)),
            turn: f64::from_bits(self.routing_costs.turn.load(Ordering::Acquire)),
            non_center_port: f64::from_bits(
                self.routing_costs.non_center_port.load(Ordering::Acquire),
            ),
        }
    }

    #[inline]
    pub(crate) fn routing_costs_mut(&mut self) -> RoutingCostsGuard<'_> {
        let value = RoutingCosts {
            crossing: f64::from_bits(*self.routing_costs.crossing.get_mut()),
            turn: f64::from_bits(*self.routing_costs.turn.get_mut()),
            non_center_port: f64::from_bits(*self.routing_costs.non_center_port.get_mut()),
        };
        RoutingCostsGuard {
            target: &mut self.routing_costs,
            value,
        }
    }

    #[inline]
    pub(super) fn initialize_routing_cost(
        &self,
        slot: fn(&AtomicRoutingCosts) -> &AtomicU64,
        compute: impl FnOnce() -> f64,
    ) -> f64 {
        let atomic = slot(&self.routing_costs);
        let current_bits = atomic.load(Ordering::Acquire);
        let cached = f64::from_bits(current_bits);
        if cached != 0.0 {
            return cached;
        }
        let computed = compute();
        match atomic.compare_exchange(
            current_bits,
            computed.to_bits(),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => computed,
            Err(existing) => {
                let value = f64::from_bits(existing);
                if value != 0.0 {
                    value
                } else {
                    atomic.store(computed.to_bits(), Ordering::Release);
                    computed
                }
            }
        }
    }

    pub(crate) fn reset_placement_costs(&mut self) {
        self.edge_length_cache.clear();
        *self.routing_costs_mut() = RoutingCosts::default();
    }

    pub(crate) fn snapshot_placement_costs(&self) -> PlacementCostSnapshot {
        PlacementCostSnapshot {
            cache: self.edge_length_cache.alias(),
            values: self.edge_length_cache.contents(),
            costs: self.routing_costs(),
        }
    }
}

impl PlacementCostSnapshot {
    pub(crate) fn restore(&self, graph: &mut GraphView) {
        if let Some(cache) = &self.cache.0 {
            let mut map = cache.write().unwrap_or_else(PoisonError::into_inner);
            map.clear();
            map.extend(self.values.iter().map(|(&key, &value)| (key, value)));
        }
        graph.edge_length_cache = self.cache.alias();
        *graph.routing_costs_mut() = self.costs;
    }
}

#[cfg(test)]
mod tests;
