// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/connected_set_test.go.

use std::convert::Infallible;

use super::{OwnerViews, Ownership};
use crate::go_rand::GoRand;

#[test]
fn indexed_connected_nodes_match_ordered_traversal_with_excluded_members() {
    let mut digest = Digest::new();
    for count in [4_u64, 12, 128] {
        let children = (2..=count + 1).collect::<Vec<_>>();
        let containers = [(None, &[1][..]), (Some(1), children.as_slice())];
        let views = OwnerViews {
            node_count: usize::try_from(count + 1).unwrap(),
            containers: &containers,
            clusters: &[],
        };
        for excluded in [&[][..], &[1], &[2], &[count + 1], &[3, 4]] {
            compare(
                views,
                2,
                excluded,
                |node| Ownership::contained((node > 1).then_some(1)),
                &mut digest,
            );
        }
    }
    assert_eq!(digest.0, 0x1194_c4c6_9b69_01af);
}

#[test]
fn indexed_connected_nodes_preserve_overlapping_container_and_cluster_views() {
    let mut random = GoRand::new(1);
    let mut digest = Digest::new();
    let children = (2..=41).collect::<Vec<_>>();
    for _ in 0..30 {
        let overlapping = (0..20)
            .map(|_| children[random.int31n(40)])
            .collect::<Vec<_>>();
        let containers = [
            (None, &[1, 100, 101][..]),
            (Some(1), children.as_slice()),
            (Some(100), overlapping.as_slice()),
        ];
        let clusters = [(101, &[100][..])];
        let views = OwnerViews {
            node_count: 43,
            containers: &containers,
            clusters: &clusters,
        };
        for node in (1..=41).chain([100, 101]) {
            for excluded in [&[][..], &[12], &[100], &[101], &[41]] {
                compare(
                    views,
                    node,
                    excluded,
                    |node| Ownership::contained((2..=41).contains(&node).then_some(1)),
                    &mut digest,
                );
            }
        }
    }
    assert_eq!(digest.0, 0x5816_a7ff_eeae_a18b);
}

fn compare(
    views: OwnerViews<'_, u64>,
    node: u64,
    excluded: &[u64],
    ownership: impl Copy + FnMut(u64) -> Ownership<u64>,
    digest: &mut Digest,
) {
    // The pinned fixture records g.Edges only; Node.Edges is empty.
    let mut indexed = views
        .connected_set(node, excluded, |_| &[], ownership, no_charge)
        .unwrap();
    let mut ordered = views
        .connected(node, excluded, |_| &[], ownership, no_charge)
        .unwrap();
    indexed.sort_unstable();
    ordered.sort_unstable();
    assert_eq!(indexed, ordered, "node {node}, excluded {excluded:?}");
    digest.add(indexed.len().try_into().unwrap());
    for id in indexed {
        digest.add(id);
    }
}

const fn no_charge() -> Result<(), Infallible> {
    Ok(())
}

struct Digest(u64);

impl Digest {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, value: u64) {
        self.0 = (self.0 ^ value).wrapping_mul(0x0100_0000_01b3);
    }
}

#[test]
fn source_layout_scratch_aborted_connected_walk_clears_queue() {
    use super::{CONNECTED_SCRATCH, Cell, ConnectedScratch, ScratchLease};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    drop(CONNECTED_SCRATCH.with(Cell::take));
    let children = (1..40).collect::<Vec<usize>>();
    let views = OwnerViews {
        node_count: 40,
        containers: &[(None, &[0]), (Some(0), &children)],
        clusters: &[],
    };
    let owner = |node| Ownership::contained((node != 0).then_some(0));
    let mut checked = 0;
    let result = catch_unwind(AssertUnwindSafe(|| {
        views
            .source_connected_set(
                1,
                &[],
                |_| Vec::<usize>::new(),
                owner,
                || {
                    checked += 1;
                    assert!(checked < 3, "abort after the owner queued its children");
                    Ok::<_, Infallible>(())
                },
            )
            .unwrap();
    }));
    assert!(result.is_err());
    assert_eq!(checked, 3);
    let retained = ScratchLease::<ConnectedScratch<usize>>::new();
    assert!(retained.queue.capacity() >= 40);
    assert!(retained.queue.is_empty());
    assert!(retained.queued.is_empty());
    assert!(retained.first_owner.is_empty());
    drop(retained);
    assert_eq!(
        views
            .source_connected_set(1, &[], |_| Vec::<usize>::new(), owner, no_charge)
            .unwrap()
            .len(),
        40
    );
    println!("TALA_SOURCE_LAYOUT_SCRATCH aborted connected set queue cleared");
}

#[test]
fn source_layout_scratch_bounds_connected_owner_buffers() {
    use super::{CONNECTED_SCRATCH, Cell, ConnectedScratch, MAX_RETAINED_ENTRIES, ScratchLease};

    let over = MAX_RETAINED_ENTRIES + 1;
    for index in 0..4 {
        drop(CONNECTED_SCRATCH.with(Cell::take));
        let mut large = ScratchLease::<ConnectedScratch<usize>>::new();
        match index {
            0 => large.queue.reserve_exact(over),
            1 => large.excluded.extend(0..over),
            2 => large
                .excluded_children
                .extend((0..over).map(|slot| (slot, true))),
            3 => large
                .extra_owners
                .extend((0..over).map(|slot| (slot, Vec::new()))),
            _ => unreachable!(),
        }
        drop(large);
        assert!(CONNECTED_SCRATCH.with(Cell::take).is_none());
        println!("TALA_SOURCE_LAYOUT_SCRATCH bounded connected {index} dropped");
    }
}
