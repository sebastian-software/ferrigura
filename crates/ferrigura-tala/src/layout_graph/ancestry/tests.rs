use std::cell::Cell;

use super::*;
use crate::go_rand::GoRand;
use crate::limits::{CancelReason, Cancellation, WorkErrorKind, WorkGuard};

#[test]
fn cluster_vessel_is_the_ancestor_of_a_member_and_its_child() {
    let owners = [
        Ownership::contained(None),
        Ownership {
            container: None,
            cluster: Some(Vessel { node: Some(0) }),
            sequence: None,
        },
        Ownership::contained(Some(1)),
    ];
    for node in [1, 2] {
        assert!(is_descendant_of(Some(node), Some(0), |index| owners[index]));
    }
}

#[test]
fn guarded_ancestry_matches_legacy_ownership_precedence() {
    let mut owners = [Ownership::contained(None); 8];
    owners[4].container = Some(0);
    owners[5].cluster = Some(Vessel { node: Some(2) });
    owners[6].sequence = Some(Vessel { node: Some(3) });
    owners[7].container = Some(0);
    owners[7].cluster = Some(Vessel { node: Some(2) });
    for (node, ancestor) in [
        (None, None),
        (None, Some(0)),
        (Some(0), Some(0)),
        (Some(0), None),
        (Some(0), Some(1)),
        (Some(4), Some(0)),
        (Some(5), Some(2)),
        (Some(6), Some(3)),
        (Some(7), Some(0)),
        (Some(7), Some(2)),
    ] {
        let mut work = WorkGuard::new(Cancellation::None, "reachability", 10_000).unwrap();
        let actual = guarded_descendant_of(node, ancestor, |index| owners[index], |_| work.step());
        assert_eq!(
            actual.unwrap(),
            legacy_descendant_of(node, ancestor, &owners)
        );
    }
}

#[test]
fn ancestry_walk_charges_the_shared_limit_at_every_parent_hop() {
    let owners = chain(200);
    let mut work = WorkGuard::new(Cancellation::None, "reachability", 32).unwrap();
    let error = guarded_descendant_of(Some(199), Some(0), |index| owners[index], |_| work.step())
        .unwrap_err();
    assert_eq!(error.kind, WorkErrorKind::Limit(32));
    assert_eq!(work.used(), 33);
}

#[test]
fn ancestry_walk_observes_cancellation_inside_parent_hops() {
    let owners = chain(3);
    let original = owners.clone();
    let canceled = Cell::new(false);
    let observed = Cell::new(None);
    let signal = || canceled.get().then_some(CancelReason::Cancelled);
    let mut work = WorkGuard::new(Cancellation::Signal(&signal), "reachability", 10_000).unwrap();
    let error = guarded_descendant_of(
        Some(2),
        Some(0),
        |index| owners[index],
        |node| {
            work.step()?;
            observed.set(node);
            if work.used() > 1 {
                canceled.set(true);
            }
            work.check()
        },
    )
    .unwrap_err();
    assert_eq!(
        error.kind,
        WorkErrorKind::Cancelled(CancelReason::Cancelled)
    );
    assert_eq!(observed.get(), Some(1));
    assert_eq!(work.used(), 2);
    assert_eq!(owners, original);
}

#[test]
fn iterative_ancestry_matches_legacy_recursion() {
    let mut random = GoRand::new(5);
    for trial in 0..300 {
        let mut owners = Vec::new();
        while owners.len() <= random.int31n(30) {
            let mut node = Ownership::contained(None);
            if !owners.is_empty() {
                let parent = Some(random.int31n(owners.len()));
                match random.int31n(4) {
                    0 => node.container = parent,
                    1 => node.cluster = Some(Vessel { node: parent }),
                    2 => node.sequence = Some(Vessel { node: parent }),
                    _ => {}
                }
            }
            owners.push(node);
        }
        let candidates = std::iter::once(None).chain((0..owners.len()).map(Some));
        for node in candidates.clone() {
            for ancestor in candidates.clone() {
                assert_eq!(
                    is_descendant_of(node, ancestor, |index| owners[index]),
                    legacy_descendant_of(node, ancestor, &owners),
                    "trial {trial}, node {node:?}, ancestor {ancestor:?}",
                );
            }
        }
    }
}

fn chain(count: usize) -> Vec<Ownership<usize>> {
    (0..count)
        .map(|index| Ownership::contained(index.checked_sub(1)))
        .collect()
}

fn legacy_descendant_of(
    node: Option<usize>,
    ancestor: Option<usize>,
    owners: &[Ownership<usize>],
) -> bool {
    if node == ancestor {
        return true;
    }
    let Some(index) = node else { return false };
    let record = owners[index];
    if let Some(container) = record.container {
        return legacy_descendant_of(Some(container), ancestor, owners);
    }
    if let Some(cluster) = record.cluster {
        return legacy_descendant_of(cluster.node, ancestor, owners);
    }
    if let Some(sequence) = record.sequence {
        return legacy_descendant_of(sequence.node, ancestor, owners);
    }
    ancestor.is_none()
}
