//! The crossings between two layers of a graph in which every edge leaves an eastern port and ends
//! at a western port of the next layer, which is what a graph without north and south port dummies
//! and in-layer edges looks like.
//!
//! Such a graph has no in-layer crossings, and a port position belongs to one hyperedge only. So the
//! counts of `CrossingsCounter` and of [`super::hyperedge`] need no sorting: the hyperedges come out
//! of one walk over the ports of the left layer in the order of their uppermost ports. Both functions
//! return the number their general counterpart returns.

use super::BinaryIndexedTree;
use crate::core::data::enums::PortSide;
use crate::layered::p3order::{Layout, Net};

/// The buffers of the counts.
#[derive(Default)]
pub(super) struct Scratch {
    /// The hyperedge at each position of the left layer, or the one it was merged into.
    hyperedges: Vec<Hyperedge>,
    /// The hyperedge of each position of the right layer, by the position it was created at.
    owners: Vec<usize>,
    /// Which positions of a layer hold the first and the last port of a hyperedge.
    ends: Vec<Ends>,
}

/// A hyperedge, whose uppermost left port is at its own index while it is not merged into another.
#[derive(Clone, Copy)]
struct Hyperedge {
    /// The hyperedge this one was merged into, or its own index.
    merged_into: usize,
    lower_left: usize,
    upper_right: usize,
    lower_right: usize,
}

#[derive(Clone, Copy, Default)]
struct Ends {
    first: bool,
    last: bool,
}

/// A position of the right layer that no edge has reached.
const NONE: usize = usize::MAX;

/// Counts how many of the positions added before lie on one side of a position. No position is added
/// twice.
enum Seen<'t> {
    /// A bit per position, for up to 64 positions.
    Bits(u64),
    Tree(&'t mut BinaryIndexedTree),
}

impl<'t> Seen<'t> {
    fn new(tree: &'t mut BinaryIndexedTree, positions: usize) -> Self {
        if positions <= 64 {
            Seen::Bits(0)
        } else {
            tree.reset(positions);
            Seen::Tree(tree)
        }
    }

    /// The number of added positions before `position`, which is added after the count.
    fn before(&mut self, position: usize) -> i32 {
        match self {
            Seen::Bits(bits) => {
                let bit = 1_u64 << position;
                let count = (*bits & (bit - 1)).count_ones();
                *bits |= bit;
                count as i32
            }
            Seen::Tree(tree) => {
                let count = tree.rank(position);
                tree.add(position);
                count
            }
        }
    }
}

/// Whether every edge at the ports of the layout runs from an eastern port to a western port of the
/// next layer.
pub(super) fn applies(net: &Net, layout: &Layout) -> bool {
    layout.order.iter().enumerate().all(|(layer, nodes)| {
        nodes.iter().all(|&node| {
            layout.node_ports[node].iter().all(|&port| {
                let side = net.side(port);
                (net.incoming(port).is_empty() || (side == PortSide::WEST && layer > 0))
                    && (net.outgoing(port).is_empty() || side == PortSide::EAST)
                    && net.outgoing(port).iter().all(|&edge| {
                        let target = net.target(edge);
                        net.side(target) == PortSide::WEST && net.layer_of_port(target) == layer + 1
                    })
            })
        })
    })
}

/// The crossings where no port has more than one edge (`countCrossingsBetweenLayers`): the right
/// ports are numbered from the bottom up, so two edges cross when the lower one ends at the higher
/// number.
pub(super) fn count_edges(
    net: &Net,
    layout: &Layout,
    port_positions: &mut [usize],
    tree: &mut BinaryIndexedTree,
    left: &[usize],
    right: &[usize],
) -> i32 {
    let mut target_count = 0;
    for &node in right.iter().rev() {
        for &port in &layout.node_ports[node] {
            if !net.incoming(port).is_empty() {
                port_positions[port] = target_count;
                target_count += 1;
            }
        }
    }
    let mut seen = Seen::new(tree, target_count);
    let mut crossings = 0;
    for &node in left {
        for &port in &layout.node_ports[node] {
            for &edge in net.outgoing(port) {
                crossings += seen.before(port_positions[net.target(edge)]);
            }
        }
    }
    crossings
}

/// The crossings where some ports have several edges (`HyperedgeCrossingsCounter.countCrossings`).
pub(super) fn count_hyperedges(
    net: &Net,
    layout: &Layout,
    port_positions: &mut [usize],
    tree: &mut BinaryIndexedTree,
    scratch: &mut Scratch,
    left: &[usize],
    right: &[usize],
) -> i32 {
    let Scratch {
        hyperedges,
        owners,
        ends,
    } = scratch;
    let mut target_count = 0;
    for &node in right {
        for &port in layout.node_ports[node].iter().rev() {
            if !net.incoming(port).is_empty() {
                port_positions[port] = target_count;
                target_count += 1;
            }
        }
    }

    // A port of the left layer starts a hyperedge, which joins those its edges run into. The upper
    // one of two joined hyperedges stays.
    hyperedges.clear();
    owners.clear();
    owners.resize(target_count, NONE);
    for &node in left {
        for &port in &layout.node_ports[node] {
            if net.outgoing(port).is_empty() {
                continue;
            }
            let mut current = hyperedges.len();
            hyperedges.push(Hyperedge {
                merged_into: current,
                lower_left: current,
                upper_right: target_count,
                lower_right: 0,
            });
            for &edge in net.outgoing(port) {
                let position = port_positions[net.target(edge)];
                if owners[position] == NONE {
                    owners[position] = current;
                    let hyperedge = &mut hyperedges[current];
                    hyperedge.upper_right = hyperedge.upper_right.min(position);
                    hyperedge.lower_right = hyperedge.lower_right.max(position);
                    continue;
                }
                let mut other = owners[position];
                while hyperedges[other].merged_into != other {
                    other = hyperedges[other].merged_into;
                }
                if other != current {
                    let (kept, merged) = (other.min(current), other.max(current));
                    let lower = hyperedges[merged];
                    hyperedges[merged].merged_into = kept;
                    let hyperedge = &mut hyperedges[kept];
                    hyperedge.lower_left = hyperedge.lower_left.max(lower.lower_left);
                    hyperedge.upper_right = hyperedge.upper_right.min(lower.upper_right);
                    hyperedge.lower_right = hyperedge.lower_right.max(lower.lower_right);
                    current = kept;
                }
            }
        }
    }

    // From the upper hyperedges to the lower ones: one crosses those above it whose uppermost right
    // port is below its own.
    let mut seen = Seen::new(tree, target_count);
    let mut added = 0;
    let mut crossings = 0;
    ends.clear();
    ends.resize(hyperedges.len(), Ends::default());
    for (index, hyperedge) in hyperedges.iter().enumerate() {
        if hyperedge.merged_into == index {
            crossings += added - seen.before(hyperedge.upper_right);
            added += 1;
            ends[index].first = true;
            ends[hyperedge.lower_left].last = true;
        }
    }
    crossings += overlaps(ends);

    ends.clear();
    ends.resize(target_count, Ends::default());
    for (index, hyperedge) in hyperedges.iter().enumerate() {
        if hyperedge.merged_into == index {
            ends[hyperedge.upper_right].first = true;
            ends[hyperedge.lower_right].last = true;
        }
    }
    crossings + overlaps(ends)
}

/// The crossings where the areas of the hyperedges overlap on one side: each last port counts the
/// hyperedges still open.
fn overlaps(ends: &[Ends]) -> i32 {
    let mut open = 0;
    let mut crossings = 0;
    for end in ends {
        open += i32::from(end.first);
        if end.last {
            open -= 1;
            crossings += open;
        }
    }
    crossings
}
