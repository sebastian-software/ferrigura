// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_test.go.

use std::cell::Cell;

use super::{
    Error, Graph, LayoutGraph, MAX_NODES, MAX_TOPOLOGY_DEPTH, ObjectViewError, ObjectViews,
};
use crate::Node;
use crate::limits::{CancelReason, Cancellation};

#[test]
fn adapter_rejects_each_malformed_ordered_object_tree() {
    let mut nil = ObjectViews::new([]);
    nil.objects[0].children.push(None);
    assert_eq!(nil.validate(|| Ok(())), Err(ObjectViewError::NilObject));

    let mut shared = ObjectViews::new(["left", "right", "shared"]);
    attach(&mut shared, 0, 1);
    attach(&mut shared, 0, 2);
    attach(&mut shared, 1, 3);
    shared.objects[2].children.push(Some(3));
    assert_eq!(
        shared.validate(|| Ok(())),
        Err(ObjectViewError::RepeatedChild)
    );

    let mut cyclic = ObjectViews::new(["parent", "child"]);
    attach(&mut cyclic, 0, 1);
    attach(&mut cyclic, 1, 2);
    cyclic.objects[2].children.push(Some(1));
    assert_eq!(cyclic.validate(|| Ok(())), Err(ObjectViewError::ChildCycle));

    let mut mismatch = ObjectViews::new(["child"]);
    attach(&mut mismatch, 0, 1);
    mismatch.objects[1].parent = None;
    assert_eq!(
        mismatch.validate(|| Ok(())),
        Err(ObjectViewError::ParentMismatch)
    );
}

#[test]
fn adapter_requires_coherent_parent_named_child_and_flat_object_views() {
    let mut missing_child = two_objects();
    missing_child.objects[0].named_children.remove("a");
    assert_eq!(
        missing_child.validate(|| Ok(())),
        Err(ObjectViewError::InconsistentChildViews)
    );

    let mut wrong_child = two_objects();
    wrong_child.objects[0]
        .named_children
        .insert("a".into(), Some(2));
    assert_eq!(
        wrong_child.validate(|| Ok(())),
        Err(ObjectViewError::InconsistentChildViews)
    );

    let mut missing_flat = two_objects();
    missing_flat.flat_objects.remove(0);
    assert_eq!(
        missing_flat.validate(|| Ok(())),
        Err(ObjectViewError::DifferentFlatObjectSet)
    );

    let mut duplicate_flat = two_objects();
    duplicate_flat.flat_objects[1] = duplicate_flat.flat_objects[0];
    assert_eq!(
        duplicate_flat.validate(|| Ok(())),
        Err(ObjectViewError::RepeatedFlatObject)
    );

    for owner in [Some(1), None] {
        let mut foreign = two_objects();
        foreign.objects[1].owner = owner;
        assert_eq!(
            foreign.validate(|| Ok(())),
            Err(ObjectViewError::ForeignOwner)
        );
    }
}

#[test]
fn adapter_bounds_scheduled_objects_and_traversal_depth() {
    let mut wide = ObjectViews::new(std::iter::repeat_n("node", MAX_NODES + 1));
    for child in 1..wide.objects.len() {
        attach(&mut wide, 0, child);
    }
    assert_eq!(wide.validate(|| Ok(())), Err(ObjectViewError::ObjectCount));

    let mut deep = ObjectViews::new(std::iter::repeat_n("nested", MAX_TOPOLOGY_DEPTH + 1));
    for child in 1..deep.objects.len() {
        attach(&mut deep, child - 1, child);
    }
    assert_eq!(deep.validate(|| Ok(())), Err(ObjectViewError::NestingDepth));

    let measured = Graph {
        direction: None,
        nodes: (0..=MAX_TOPOLOGY_DEPTH)
            .map(|node| {
                measured_object(
                    node.to_string(),
                    node.checked_sub(1).map(|parent| parent.to_string()),
                )
            })
            .collect(),
        edges: Vec::new(),
    };
    assert!(matches!(
        LayoutGraph::translate(&measured),
        Err(Error::WorkLimit)
    ));
}

#[test]
fn adapter_observes_cancellation_inside_object_tree_preorder() {
    let views = two_objects();
    let checks = Cell::new(0);
    let cancel_at_second_visit = || {
        checks.set(checks.get() + 1);
        if checks.get() == 2 {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    };
    assert_eq!(
        views.validate(cancel_at_second_visit),
        Err(ObjectViewError::Interrupted(Error::Cancelled))
    );
    assert_eq!(checks.get(), 2);
    assert_eq!(views.validate(|| Ok(())), Ok(vec![1, 2]));

    let measured = measured_pair();
    checks.set(0);
    let cancel_after_translation_preflight_and_root = || {
        checks.set(checks.get() + 1);
        (checks.get() == 3).then_some(CancelReason::Cancelled)
    };
    assert!(matches!(
        LayoutGraph::translate_with_cancellation(
            &measured,
            Cancellation::Signal(&cancel_after_translation_preflight_and_root)
        ),
        Err(Error::Cancelled)
    ));
    assert_eq!(checks.get(), 3);
    assert!(LayoutGraph::translate(&measured).is_ok());
}

#[test]
fn solver_reordering_rejects_inconsistent_authored_identity_and_child_views() {
    let input = measured_pair();
    let graph = LayoutGraph::translate(&input).unwrap();
    assert!(graph.reordered(&[1, 0], &[]).is_ok());

    let mut duplicate_object = graph.clone();
    duplicate_object.nodes[1].input_index = duplicate_object.nodes[0].input_index;
    assert!(matches!(
        duplicate_object.reordered(&[1, 0], &[]),
        Err(Error::InvalidGraph)
    ));

    let mut mismatched_parent = graph.clone();
    mismatched_parent.nodes[1].parent = Some(0);
    assert!(matches!(
        mismatched_parent.reordered(&[1, 0], &[]),
        Err(Error::InvalidGraph)
    ));
}

fn two_objects() -> ObjectViews<'static> {
    let mut views = ObjectViews::new(["A", "B"]);
    attach(&mut views, 0, 1);
    attach(&mut views, 0, 2);
    views.index_named_children();
    views
}

fn attach(views: &mut ObjectViews<'_>, parent: usize, child: usize) {
    views.objects[parent].children.push(Some(child));
    views.objects[child].parent = Some(parent);
}

fn measured_pair() -> Graph {
    Graph {
        direction: None,
        nodes: vec![
            measured_object("A".to_owned(), None),
            measured_object("B".to_owned(), None),
        ],
        edges: Vec::new(),
    }
}

fn measured_object(id: String, parent_id: Option<String>) -> Node {
    Node {
        id,
        parent_id,
        direction: None,
        is_group: false,
        shape: "rectangle".to_owned(),
        width: 40.0,
        height: 40.0,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    }
}
