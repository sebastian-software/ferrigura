// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/topology_preflight.go.

use std::sync::Mutex;

/// One scratch slot row per canonical node/edge. Take the rows out of the
/// mutex while validating so cancellation can reenter a read-only preflight.
pub(in crate::layout_graph::source_views) struct PreflightHints(Mutex<Option<HintRows>>);

#[derive(Default)]
struct HintRows([Vec<i32>; 2]);

impl Default for PreflightHints {
    fn default() -> Self {
        Self(Mutex::new(Some(HintRows::default())))
    }
}

impl PreflightHints {
    pub(super) fn acquire(&self) -> Option<HintLease<'_>> {
        let rows = self.0.lock().expect("preflight hint rows").take()?;
        Some(HintLease {
            storage: self,
            rows,
        })
    }
}

pub(super) struct HintLease<'a> {
    storage: &'a PreflightHints,
    rows: HintRows,
}

impl HintLease<'_> {
    pub(super) fn row(&self, kind: usize) -> Option<&[i32]> {
        self.rows.0.get(kind).map(Vec::as_slice)
    }

    pub(super) fn record(&mut self, kind: usize, item: usize, slot: usize) -> bool {
        let Some(row) = self.rows.0.get_mut(kind) else {
            return false;
        };
        if item >= row.len() {
            row.resize(item + 1, 0);
        }
        row[item] = i32::try_from(slot).expect("bounded source preflight inventory");
        true
    }
}

impl Drop for HintLease<'_> {
    fn drop(&mut self) {
        *self.storage.0.lock().expect("preflight hint rows") = Some(std::mem::take(&mut self.rows));
    }
}
