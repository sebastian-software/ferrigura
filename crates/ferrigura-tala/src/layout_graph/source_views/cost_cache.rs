// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/placement_cost.go.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use super::{GraphView, RoutingCosts};

/// A view owns one optional placement memo. Snapshots retain the same map,
/// even if the view's current cache is replaced before rollback.
pub(crate) struct EdgeLengthCache(Option<Arc<RwLock<HashMap<u64, f64>>>>);

impl Default for EdgeLengthCache {
    fn default() -> Self {
        Self(Some(Arc::new(RwLock::new(HashMap::new()))))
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

    pub(super) fn contents(&self) -> HashMap<u64, f64> {
        self.0.as_ref().map_or_else(HashMap::new, |cache| {
            cache.read().unwrap_or_else(PoisonError::into_inner).clone()
        })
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
    values: HashMap<u64, f64>,
    costs: RoutingCosts,
}

impl GraphView {
    pub(crate) fn routing_costs(&self) -> RoutingCosts {
        *self
            .routing_costs
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn routing_costs_mut(&mut self) -> &mut RoutingCosts {
        self.routing_costs
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn initialize_routing_cost(
        &self,
        field: fn(&mut RoutingCosts) -> &mut f64,
        compute: impl FnOnce() -> f64,
    ) -> f64 {
        let cached = *field(&mut self.routing_costs());
        if cached != 0.0 {
            return cached;
        }
        let mut costs = self
            .routing_costs
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let value = field(&mut costs);
        if *value == 0.0 {
            *value = compute();
        }
        *value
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
