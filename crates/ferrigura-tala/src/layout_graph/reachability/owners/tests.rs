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
