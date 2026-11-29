// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_test.go.

use super::*;
use crate::layout_graph::topology::{ObjectViews, ROOT};
use crate::limits::CancelReason;
use std::borrow::Cow;
use std::cell::Cell;

#[test]
fn authored_near_lookup_rejects_a_nil_mapped_child() {
    let mut objects = ObjectViews::new(std::iter::empty());
    objects.objects[ROOT]
        .named_children
        .insert(Cow::Borrowed("child"), None);
    assert_eq!(
        objects.find_source_object(&["child"], Cancellation::None),
        Err(AuthoredObjectError::NearKeyNilChild)
    );
    assert_eq!(
        objects.find_source_object(&["missing"], Cancellation::None),
        Ok(None)
    );
}

#[test]
fn near_lookup_observes_cancellation_before_traversing_the_next_key_part() {
    let mut objects = ObjectViews::new(["nested", "child"]);
    objects.objects[ROOT].children.push(Some(1));
    objects.objects[1].children.push(Some(2));
    objects.index_named_children();
    let polls = Cell::new(0);
    let check = || {
        polls.set(polls.get() + 1);
        (polls.get() == 2).then_some(CancelReason::DeadlineExceeded)
    };
    assert_eq!(
        objects.find_source_object(&["nested", "child"], Cancellation::Poll(&check)),
        Err(AuthoredObjectError::Cancelled)
    );
    assert_eq!(polls.get(), 2);
}
