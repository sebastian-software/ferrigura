// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_unoccupied_test.go.

use super::*;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::Cancellation;

const CELL: f64 = 10.0;
const VALUES: [f64; 9] = [
    0.0,
    -0.0,
    10.0,
    10.0,
    20.0,
    -5.0,
    7.5,
    f64::from_bits(0x7ff8_0000_0000_0001),
    f64::INFINITY,
];

struct Request {
    pool: usize,
    list: Vec<usize>,
    include_sizes: bool,
    limit: u64,
}

fn seeded_request(graph: &mut GraphArena, random: &mut GoRand) -> Request {
    let count = 2 + random.int31n(10);
    let mut list = Vec::new();
    let mut pool = 0;
    while list.len() < count {
        if pool != 0 && random.int31n(4) == 0 {
            list.push(random.int31n(pool));
            continue;
        }
        let node = &mut graph.ordered_graph.nodes[pool];
        node.id = 1 + random.int31n(6) as i64;
        node.width = VALUES[random.int31n(VALUES.len())];
        node.height = VALUES[random.int31n(VALUES.len())];
        let point = Point {
            x: VALUES[random.int31n(VALUES.len())],
            y: VALUES[random.int31n(VALUES.len())],
        };
        graph.node_state[pool].top_left = (random.int31n(200) != 0).then_some(point);
        list.push(pool);
        pool += 1;
    }
    let include_sizes = random.int31n(2) == 0;
    let limit = if random.int31n(4) == 0 {
        random.int31n(40) as u64
    } else {
        u64::MAX
    };
    Request {
        pool,
        list,
        include_sizes,
        limit,
    }
}

fn legacy_median(
    graph: &GraphArena,
    request: &Request,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<Point, GuardedOptimizerError> {
    for &node in &request.list {
        work.step()?;
        if graph.node_state[node].top_left.is_none() {
            return Err(Error::InvalidGraph.into());
        }
    }
    let mut dimension = |horizontal| {
        let mut ordered = request.list.clone();
        work.add_sort(ordered.len() as i64)?;
        let coordinate = |slot: usize| {
            let point: Point = graph.node_state[slot].top_left.unwrap();
            let node: &crate::layout_graph::LayoutNode = &graph.ordered_graph.nodes[slot];
            if horizontal {
                (point.x, node.width)
            } else {
                (point.y, node.height)
            }
        };
        let key = |slot| {
            let (origin, size) = coordinate(slot);
            if request.include_sizes {
                origin + size / 2.0
            } else {
                origin
            }
        };
        let less = |a: usize, b: usize| {
            let (a_key, b_key) = (key(a), key(b));
            a_key < b_key
                || a_key == b_key
                    && graph.ordered_graph.nodes[a].id < graph.ordered_graph.nodes[b].id
        };
        // Every original request is at most 11 nodes, so Go's reference
        // sort.Slice enters the small insertion-sort branch directly.
        for index in 1..ordered.len() {
            let mut slot = index;
            while slot > 0 && less(ordered[slot], ordered[slot - 1]) {
                ordered.swap(slot, slot - 1);
                slot -= 1;
            }
        }
        let middle = ordered.len() / 2;
        let (high, high_size) = coordinate(ordered[middle]);
        let mut median = if request.include_sizes {
            high + high_size / 2.0
        } else {
            high + 0.5
        };
        if ordered.len().is_multiple_of(2) {
            let (low, low_size) = coordinate(ordered[middle - 1]);
            let sum = median + low;
            let sum = if request.include_sizes {
                sum + low_size / 2.0
            } else {
                sum
            };
            median = sum / 2.0;
        }
        if request.include_sizes {
            median /= CELL;
        }
        Ok::<_, GuardedOptimizerError>(median)
    };
    Ok(Point {
        x: dimension(true)?,
        y: dimension(false)?,
    })
}

struct Witness {
    digest: u64,
    rows: usize,
    limited: usize,
    missing: usize,
    nan: usize,
}

impl Default for Witness {
    fn default() -> Self {
        Self {
            digest: 0xcbf2_9ce4_8422_2325,
            rows: 0,
            limited: 0,
            missing: 0,
            nan: 0,
        }
    }
}

impl Witness {
    fn add(&mut self, cells: impl IntoIterator<Item = u64>) {
        self.digest = cells.into_iter().fold(self.digest, |digest, cell| {
            (digest ^ cell).wrapping_mul(1_099_511_628_211)
        });
    }

    fn record(
        &mut self,
        trial: usize,
        graph: &GraphArena,
        request: &Request,
        actual: Result<Point, GuardedOptimizerError>,
        used: u64,
    ) {
        self.rows += 1;
        let (status, bits) = match actual {
            Ok(point) => {
                self.nan += usize::from(point.x.is_nan() || point.y.is_nan());
                (0, [point.x.to_bits(), point.y.to_bits()])
            }
            Err(GuardedOptimizerError::Work(OptimizationError {
                kind: OptimizationErrorKind::Limit(_),
                ..
            })) => {
                self.limited += 1;
                (1, [0, 0])
            }
            Err(GuardedOptimizerError::Graph(Error::InvalidGraph)) => {
                self.missing += 1;
                (2, [0, 0])
            }
            Err(error) => panic!("unexpected median result {error:?}"),
        };
        self.add([
            trial as u64,
            request.pool as u64,
            request.list.len() as u64,
            u64::from(request.include_sizes),
            request.limit,
        ]);
        for slot in 0..request.pool {
            let node = &graph.ordered_graph.nodes[slot];
            self.add([node.id as u64, node.width.to_bits(), node.height.to_bits()]);
            if let Some(point) = graph.node_state[slot].top_left {
                self.add([1, point.x.to_bits(), point.y.to_bits()]);
            } else {
                self.add([0]);
            }
        }
        self.add(request.list.iter().map(|&slot| slot as u64));
        self.add([used, status, bits[0], bits[1]]);
        if std::env::var_os("TALA_LEGACY_MEDIAN_RAW").is_some() {
            println!(
                "TALA_LEGACY_MEDIAN_RAW {trial} work={used} status={status} result={:016x}/{:016x}",
                bits[0], bits[1]
            );
        }
    }

    fn trace(&self, block: usize) -> String {
        format!(
            "{block} rows={} limited={} missing={} nan={} digest={:016x}",
            self.rows, self.limited, self.missing, self.nan, self.digest,
        )
    }
}

#[test]
fn source_optimizer_median_matches_pinned_legacy_bits_and_work() {
    let mut random = GoRand::new(29);
    let mut graph = arena(11, &[]);
    graph.view_mut(graph.root()).cell_size = CELL;
    let mut witness = Witness::default();
    let mut receipts = Vec::new();
    for trial in 0..20_000 {
        let request = seeded_request(&mut graph, &mut random);
        let make_work = || {
            OptimizationWorkGuard::new(Cancellation::None, "LocalOptimize", request.limit).unwrap()
        };
        let mut actual_work = make_work();
        let mut reference_work = make_work();
        let actual = graph.optimizer_median(&request.list, request.include_sizes, &mut actual_work);
        let reference = legacy_median(&graph, &request, &mut reference_work);
        let bits = |point: &Point| [point.x.to_bits(), point.y.to_bits()];
        assert_eq!(
            actual.as_ref().map(bits),
            reference.as_ref().map(bits),
            "trial {trial}"
        );
        assert_eq!(actual_work.used(), reference_work.used(), "trial {trial}");
        witness.record(trial, &graph, &request, actual, actual_work.used());
        if (trial + 1) % 1_000 == 0 {
            receipts.push(witness.trace(trial / 1_000));
            witness = Witness::default();
        }
    }
    assert_eq!(
        receipts,
        include_str!("median-receipts.txt")
            .lines()
            .collect::<Vec<_>>()
    );
    if std::env::var_os("TALA_LEGACY_MEDIAN_TRACE").is_some() {
        for receipt in receipts {
            println!("TALA_SOURCE_LEGACY_MEDIAN {receipt}");
        }
    }
}
