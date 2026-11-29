// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction.go.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;

use super::{
    GraphArena, PlacementCandidate, PlacementOperationError, PlacementTransaction, WorkGuard,
};
use crate::{Error, limits::Cancellation};

type Operation<'a> = dyn Fn(
        &mut PlacementOperations<'a>,
        &mut PlacementTransaction,
        &mut GraphArena,
        Cancellation<'_>,
        &mut WorkGuard<'_>,
    ) -> Result<(), PlacementOperationError>
    + 'a;

#[derive(Default)]
pub(crate) struct PlacementOperations<'a> {
    pending: Rc<Vec<Rc<Operation<'a>>>>,
    running: usize,
}

impl<'a> PlacementOperations<'a> {
    pub(crate) fn add(
        &mut self,
        operation: impl Fn(
            &mut Self,
            &mut PlacementTransaction,
            &mut GraphArena,
            Cancellation<'_>,
            &mut WorkGuard<'_>,
        ) -> Result<(), PlacementOperationError>
        + 'a,
    ) {
        Rc::make_mut(&mut self.pending).push(Rc::new(operation));
    }

    pub(crate) fn clear(&mut self) {
        if self.running != 0 {
            self.pending = Rc::default();
        } else {
            Rc::get_mut(&mut self.pending)
                .expect("no running operations")
                .clear();
        }
    }

    pub(crate) fn commit(
        &mut self,
        transaction: &mut PlacementTransaction,
        arena: &mut GraphArena,
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<PlacementCandidate, Error> {
        // Each Commit traverses the callbacks it started with. An operation
        // may clear or re-arm the pending list or commit that list recursively.
        let running = Rc::clone(&self.pending);
        self.running += 1;
        let result = catch_unwind(AssertUnwindSafe(|| {
            transaction.commit_operations_with(
                arena,
                cancellation,
                work,
                running.iter(),
                |transaction, arena, work, operation| {
                    operation(self, transaction, arena, cancellation, work)
                },
            )
        }));
        self.running -= 1;
        match result {
            Ok(outcome) => outcome,
            Err(payload) => resume_unwind(payload),
        }
    }
}

#[cfg(test)]
mod tests;
