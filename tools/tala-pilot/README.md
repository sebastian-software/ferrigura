# TALA layout pilot

The pilot measures original Mermaid flowcharts with Ferrigura, lays them out
with ELK Layered and pinned Go TALA, and paints the results with the same SVG
renderer. The checked-in captures use Ferrigura’s default look and SVG text
measurements. The pilot substitutes the Rust port of TALA’s terminal
coordinate normalization into the Go engine and verifies the final geometry
and SVG against the unmodified Go path. This normalization port covers
unpinned graphs.
[Decision 0025](../../docs/decisions/0025-tala-pilot.md) ·
[Source and license provenance](./PROVENANCE.md)

## Replay offline

Run from the repository root. The saved measurements and Go outputs in
`captures/` cover nine original Mermaid flowcharts. When replaying SVGs,
the comparison checks that the current Ferrigura measurements still match
the captures. The Rust check compares ordered IDs and every node position and
route point with the Go result at the normalization boundary.

```sh
cargo build --offline --locked --example tala_pilot
cargo build --offline --locked --manifest-path tools/tala-pilot/rust/Cargo.toml

node tools/tala-pilot/compare.mjs \
  --ferrigura target/debug/examples/tala_pilot \
  --captures tools/tala-pilot/captures \
  --out /tmp/ferrigura-tala-preview

node tools/tala-pilot/check-normalization.mjs \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala \
  --captures tools/tala-pilot/captures/normalization.json
```

Open `/tmp/ferrigura-tala-preview/index.html` for the diagrams, source,
measurements, and raw SVG links. The comparison generator accepts repeated
`--default-case <id>` arguments for fixtures captured with the default seed
plan. With an offline capture directory it reads `<id>.go-default.geometry.json`
for those fixtures.

## Regenerate from Go and check the mixed layout

Use Go 1.27.4 or the toolchain required by the pinned D2 checkout. The runner
uses seed 1, one worker, and the same measured input as the offline replay.

```sh
git clone https://github.com/d2lang/d2.git /tmp/ferrigura-tala-d2
git -C /tmp/ferrigura-tala-d2 checkout --detach b463ea5d47272f4da6e1e08012dbb15a6a4dbcde

tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-reference
node tools/tala-pilot/compare.mjs \
  --ferrigura target/debug/examples/tala_pilot \
  --reference /tmp/ferrigura-tala-reference \
  --out /tmp/ferrigura-tala-preview
node tools/tala-pilot/reference/verify.mjs /tmp/ferrigura-tala-reference /tmp/ferrigura-tala-preview

node tools/tala-pilot/trace-overlay.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-trace
GOFLAGS=-overlay=/tmp/ferrigura-tala-trace/overlay.json \
  tools/tala-pilot/reference/build.sh \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-reference

node tools/tala-pilot/check-normalization.mjs \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala \
  --reference /tmp/ferrigura-tala-traced-reference \
  --ferrigura target/debug/examples/tala_pilot \
  --measured /tmp/ferrigura-tala-preview \
  --captures /tmp/ferrigura-tala-preview/normalization.json
```

The overlay leaves the D2 checkout untouched. It passes the original route
points and label placements to the Rust normalizer, which computes the origin
using the solver's label stroke width. The overlay resumes the pinned Go layout
with the resulting coordinates. The test compares the final JSON and SVG
byte for byte. The executable and Go are development tools.

## Recorded inputs

A renderer change that moves Ferrigura's measurements re-records `captures/`.
Some checks need a graph that stays fixed instead: a stored Rust checkpoint
recorded from it, or a Go path that only that graph reaches. Those graphs live
in [`recorded-inputs/`](./recorded-inputs/README.md), which names each file's
reason and the checks that read it.

## Replay native layout fixtures

The Rust crate tests compare native coordinates against the committed Go
captures with no Go installation. To verify both sides against a fresh
pinned bridge, build it as described above, then run:

```sh
cargo build --offline --locked --manifest-path tools/tala-pilot/rust/Cargo.toml
node tools/tala-pilot/check-native.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

The verifier runs each stored measured graph through both engines. It
compares node boxes, ordered route points, and label positions. The Rust
renderer receives only the native engine's geometry in an opt-in render.

## Check the complete native layout against Go

The end-to-end check runs all authored flowcharts in `fixtures/` through
D2's default TALA layout, which tries three seeds. It compares native Rust
node boxes, route points and edge-label centers exactly, then compares
the SVG from the public Ferrigura renderer with the same Go geometry
painted by Ferrigura. For nested leaf clusters and disconnected compounds,
it also compares geometry from each seed independently of default selection.
An unsupported Rust layout fails the check.

A fixture with a declared cycle that the public renderer folds into two rows
([decision 0026](../../docs/decisions/0026-tala-selection.md)) is checked in
two parts. The native layout without the fold must paint the same SVG as Go,
and the public layout must place the fold's rows exactly as the check lists
them.

Build the Go bridge as above, then run from the repository root:

```sh
cargo build --locked --features tala --example tala_pilot
cargo build --locked --manifest-path tools/tala-pilot/rust/Cargo.toml
node tools/tala-pilot/check-end-to-end.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --ferrigura target/debug/examples/tala_pilot \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

The command prints a JSON result for every fixture and exits nonzero when
any case differs or fails. Pass `--explicit-seeds` to run the native configured
engine with seeds 1, 2, and 3 separately on every fixture. It compares ordered
geometry and paints both captures with the same Ferrigura painter, then records
each seed in the JSON report. For diagnosis, pass `--case` followed by a path
relative to `fixtures/`.

## Check the upstream correctness suite

The source inventory reads the pinned D2 revision and lists each named
correctness test, fuzz seed test, and example in the TALA engine packages.
The test map names Rust counterparts for the upstream assertions they
exercise. The verifier runs both sides and checks that the named tests
executed and passed. Rust requires a graph reference, a cancellation callback
for configured layouts, and a cancellation value for positioned routing. The
default layout supplies its own cancellation strategy. For Go's nil graph and
nil context cases, the verifier compiles valid Rust calls and checks the compiler
diagnostics for missing and optional arguments. The report lists these proofs
under `rustCompileFail`. Benchmarks are reported separately.

```sh
node tools/tala-pilot/check-upstream-tests.mjs \
  --d2 /tmp/ferrigura-tala-d2 --verify --json
```

Use `--require-complete` to fail when any correctness declaration is
unmapped. The **TALA parity** GitHub Actions workflow runs the unchanged
Go suite, checks the map with `--require-complete`, and runs the full
end-to-end comparison with explicit seeds. It runs weekly on the default branch
and supports manual dispatch. The workflow publishes both reports.

Rust proofs that require live Go observations are marked ignored in ordinary
Cargo test runs. The workflow invokes their `check-*.mjs` drivers to collect
observations from the pinned Go checkout and run them against the Rust probes.

### Compare Step grouping with Go

The Step grouping check runs the pinned D2 source cases and compares measured
paint and transition constraints, Prescale, sequence membership, and completed
node positions, captions and routes. Use `--write-fixtures` followed by
`crates/ferrigura-tala/src/source_engine/step_grouping/pinned-cases.json` to
refresh the Rust layout assertions.

```sh
node tools/tala-pilot/check-source-step-grouping.mjs \
  /tmp/ferrigura-tala-d2 tools/tala-pilot/rust/target/debug/ferrigura-tala
```

The D2 SVG, paper-pattern export and tween export assertions remain in the
upstream ledger as renderer cases.

## Replay placement and routing stages

The Rust crate tests replay pinned Go checkpoints for the plain sizeless
initializer, graph-distance initializer, orthogonal route balancing and
route simplification. These checkpoints describe isolated stages of the
general solver. The native renderer currently accepts only the bounded
subset documented in the [TALA crate README](../../crates/ferrigura-tala/README.md).

Run the pilot binary with `--initialize` or `--initialize-by-distance` and
an already preprocessed measured graph on stdin. The graph-distance stage
returns JSON `null` when its input takes the ordinary initialization path.
Pass `--balance` or `--simplify` a JSON object with `graph` and `layout`
entries containing the measured graph and an already routed layout. With no
argument the pilot replays terminal coordinate normalization.

### Source placement child views

The source driver visits nested containers using TALA's authored children and
placement order. The checkpoint compares node and view identity, temporarily
rebound edge endpoints, and incidence order up to the proximity phase. It
also checks restoration after cancellation in a nested container.

```sh
node tools/tala-pilot/check-source-placement-hierarchy.mjs \
  /tmp/ferrigura-tala-d2 tools/tala-pilot/rust/target/debug/ferrigura-tala
```

### Common-uncle placement inputs

Compare the Rust scope adapter with the ordered sibling groups read by the
pinned Go orthogonal placer.

```sh
node tools/tala-pilot/check-source-common-uncle-scopes.mjs \
  /tmp/ferrigura-tala-d2 tools/tala-pilot/rust/target/debug/ferrigura-tala
```

### Adapter translation and prescale

The native renderer uses the ordered adapter graph for validation and
container topology. The Rust replay compares its stable entity IDs,
depth-first node order, edge order, shape and label measurements, and
layout-time edge orientation with the pinned Go adapter. The Go trace
runs prescale on a graph clone and checks that tracing leaves the
unmodified default layout unchanged.

```sh
node tools/tala-pilot/trace-overlay.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-graph layout-graph
GOFLAGS=-overlay=/tmp/ferrigura-tala-graph/overlay.json \
  tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-graph
node tools/tala-pilot/check-layout-graph.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --trace /tmp/ferrigura-tala-traced-graph \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

Pass `--write` to refresh the two checked-in Rust checkpoints from the
live trace after the comparison passes.

### Tree preprocessing and hierarchy scope projection

The hierarchy projection reads the canonical measured graph. It checks
container eligibility, identifies the ordered scopes visited during hierarchy
discovery and temporarily binds edges to the nearest child of each scope.
The original endpoints remain available for restoring the routed graph.
Library Architecture exercises five nested scopes and cross-frame endpoints.

```sh
node tools/tala-pilot/trace-overlay.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-hierarchy hierarchy-preprocess
GOFLAGS=-overlay=/tmp/ferrigura-tala-hierarchy/overlay.json \
  tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-hierarchy
node tools/tala-pilot/check-hierarchy-preprocess.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --trace /tmp/ferrigura-tala-traced-hierarchy \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

The comparison checks the measured projection, tree preprocessing and the
actual hierarchy input for every seed. The tree checkpoint preserves the
detached branch and its connectors in Publishing Flow, and the order in
which Workshop Edges restores a non-branching tree. Pass `--write` to update
the stored checkpoints after the live comparison passes.

### Clustered placement and tree restoration

Publishing Flow starts with the measured diagram and runs native leaf-cluster
creation, tree detachment, seeded placement of the active components, tree
restoration, packing, and the refinements that precede routing. The checker
matches the ordered workspace and its geometry at each boundary for all
three default seeds. At the local tree boundary it removes a uniform
translation before the packed workspace is compared in absolute coordinates.

With the Ferrigura example binary, the checker measures Cross Review and
compares an accepted cluster alignment and all subsequent placement stages
with Go.

Build Go overlays with `trace-overlay.mjs` modes `cluster-workspace` and
`tree-placement`, then compare them with the unmodified pinned binary:

```sh
node tools/tala-pilot/check-ordinary-placement.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --cluster /tmp/ferrigura-tala-clusters-reference \
  --tree /tmp/ferrigura-tala-trees-reference \
  --ferrigura target/debug/examples/tala_pilot \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

Publishing Flow also exercises tree-specific routing. The test compares the
ordered ports and bend coordinates added to the visibility graph, then every
vertex on both fixed internal routes and all nine selected routes from the
first routing stage, for all three default seeds. The
connector to the core receives the tree visibility points and enters ordinary
route search.

```sh
node tools/tala-pilot/trace-overlay.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-tree-routing tree-routing
GOFLAGS=-overlay=/tmp/ferrigura-tala-tree-routing/overlay.json \
  tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-tree-routing
node tools/tala-pilot/check-ordinary-tree-routing.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --trace /tmp/ferrigura-tala-traced-tree-routing \
  --cluster /tmp/ferrigura-tala-traced-clusters \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

Use the cluster workspace overlay to inspect every Publishing Flow stage
between the first routing pass and normalization. The comparison checks the
native selected paths, cluster-aware dejitter and rerouting, tree-aware
segment balancing, and native
normalization of the resulting paths and bodies. It validates which stages
change the pinned graph and records its label positions.
Pass the Ferrigura example binary to measure the additional corpus diagrams.
Billing Review has three cluster members and three downstream leaves.
Wide Branch exercises dejitter moves, Artifact Distribution adds a deeper
downstream tree, Long Prefix exercises the tree's incidence order during
alignment, Vertical Cluster checks top-to-bottom routing, Cross Review
exercises cluster optimization and the tree exclusions during equidistance,
and Right-to-Left Cluster exercises local transpose without overlap.

```sh
node tools/tala-pilot/check-ordinary-routing-tail.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --trace /tmp/ferrigura-tala-traced-clusters \
  --ferrigura target/debug/examples/tala_pilot \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

### Seeded sizeless placement

The Rust stage initializes a flat rectangular component, then optimizes
its positions using Go-compatible shuffles and jitter and alternating
compactions. The Observatory check compares every ordered grid location
with Go after the first pass and the complete sizeless phase for all
three default seeds. The check also compares the complete size-aware
optimizer, directional mirroring and the component's packed origin.
It runs the same native stages from Ferrigura's measured input. The
optimizer visits the split component in breadth-first order. The obstruction
scan follows authored sibling order and geometric compaction breaks ties by
numeric D2 entity ID. Every checked
coordinate and candidate order matches exactly. Internal edge costs
allow floating-point rounding far below Go's score comparison threshold.
The trace preserves the final Go layout.

```sh
node tools/tala-pilot/trace-overlay.mjs \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-sizeless sizeless-placement
GOFLAGS=-overlay=/tmp/ferrigura-tala-sizeless/overlay.json \
  tools/tala-pilot/reference/build.sh \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-sizeless-reference
node tools/tala-pilot/check-sizeless-placement.mjs \
  /tmp/ferrigura-tala-reference /tmp/ferrigura-tala-sizeless-reference \
  tools/tala-pilot/rust/target/debug/ferrigura-tala
```

To compare the boxes through the first routing pass, build the
`placement-bodies` overlay the same way and pass its Go reference as the
fourth argument. It observes axis alignment, symmetry, equidistance,
and the final unpinned placement offset before routing. The Workshop check
starts from Ferrigura's measured input and verifies all three disconnected
components, including the one that carries the self-loop, through packing
and the routing-ready node boxes. The packing checker also verifies that
post-routing component moves translate boxes and their associated routes.

The `packing-bounds` overlay runs the original randomized Go packing test
and prints the digest used by its Rust counterpart. It includes each
comparison's work units, error kind, and exact corner coordinates. Run it
on the same architecture as Rust because Go contracts several expressions
in the fixture generator on arm64.

```sh
node tools/tala-pilot/trace-overlay.mjs \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-bounds packing-bounds
go -C /tmp/ferrigura-tala-d2 test -count=1 -v \
  -overlay=/tmp/ferrigura-tala-bounds/overlay.json \
  -run '^TestPackValueBoundsMatchGraphbounds$' ./d2layouts/d2talalayout/internal/packing
cargo test -p ferrigura-tala pack_value_bounds_match_graphbounds -- --nocapture
```

`check-compound-cluster-tail.mjs` takes the pinned reference, the
`cluster-workspace` observer, and the Rust pilot. It compares restored-cluster
branches and final geometry in each measured compound. Pass the
`candidate-score` reference as a fourth argument to compare scores and work
on the same architecture as Rust.

`check-compound-cluster-labels.mjs` takes those first three executables.
It checks the caption boxes, anchors, and unlocked route percentages at
`PlaceLabels` across seeds, with single and competing labels on restored
cluster routes. The `compound-cluster-labels.mmd` fixture also checks the
measured geometry and SVG through the public renderer.

`check-selected-edge-labels.mjs` takes the pinned D2 checkout and Rust pilot.
It runs Go `PlaceNewEdges` on already routed graphs and compares the selected
caption anchors, percentages, boxes, and work. The fixtures cover fixed node
and edge captions, selected order, unlocked hints, labeled loops, and the
collision repair. The overlay leaves the D2 checkout untouched.

`check-duplicate-routes.mjs` runs the pinned duplicate-route tests and
compares lane reassignment, work, and cancellation polls on positioned routes.
The `compound-duplicate-lanes.mmd` fixture exercises an outside lane on a
compound connector, including a reversed duplicate, in the public layout.

`check-flavor-budget.mjs` exercises the route coordinator against the pinned
sequential Go scheduler. The matrix compares selected flavor, error, and
aggregate units with different per-flavor and aggregate ceilings. The native
materializer charges the winning flavor's remaining allowance. The raw route
matrix separately compares constructor work and the routes produced by every
variant. The coordinator matrix uses scripted workers, so it measures
resource coordination independently of the geometry kernels' total charges.

Run `check-straight-fallback.mjs` with the pinned D2 checkout to compare
straight-route endpoints, work units, and cancellation polls. The native
fallback holds each replacement in a private route set until the final
poll succeeds. It reads immutable routing weights throughout evaluation,
so cancellation and panics leave the original routes and weights intact.

`check-route-search-work.mjs` compares the weighted search guard's accepted
units, next poll boundary, and error on every case of the pinned bulk-step
matrix. The Rust counterparts also check cancellation precedence, allocation-free
refusal before flavor admission, and reusable weighted-search state. The work digest
measures the guard operation. It excludes total work for an entire route flavor.

`check-shape-border-stage.mjs` runs the pinned shape-border transaction
fixtures and compares endpoint coordinates, route order, cancellation,
invalid inputs, and route-kernel work. It compares the work of tracing
the endpoints after the Go transaction has validated and snapshotted
its pointer graph.

`check-nudge-routes.mjs` checks the positioned channel pass against pinned
Go, including locked curves and tree endpoints, open route ownership,
oversized admission, cancellation, and optional work refusal. The native
transaction commits both axes only after successful guarded inspection.
The Rust admission tests exercise malformed indexed geometry. Missing Go
pointers and backing-slice aliases have no representation in Rust's owned
geometry, where the external route inventory carries the ownership decision.

`check-loop-scope.mjs` takes the pinned D2 checkout and compares the painted
collision pairs, work, and repair decisions on positioned loop scopes. Pass
the Ferrigura example executable and Rust pilot as the second and third
arguments to check the isolated and connected rectangular diagrams through
layout. The connected cases cover a clean graph, a retry that changes
multiple hosts, a host with mixed arrowheads, and a wide loop reserve that
affects placement. A retry can reduce the total number of conflicts and
still be rejected when it worsens an individual collision pair. The
diagrams are also in the public geometry and SVG suite.

`check-shortcut-routes.mjs` runs the pinned shortcut fixtures against the
native transaction and checks path order, cancellation, and protection for
curved routes and tree endpoints. Each pre- and post-change quality
inspection has its own work limit. The script compares search work for the
closed fixtures that complete and reports both route-stage counters. Go
includes the backing capacity of rollback snapshots in its work.
The same staircase needs 195 or 215 Go work units with two different backing
capacities and only the smaller capacity succeeds at a limit of 195.

The same `sizeless-placement` overlay checks the first sized candidate search
for measured Publishing Flow, Artifact Distribution, Long Prefix, and
Right-to-Left Cluster. It compares the node identity, median, search distance,
and shuffled candidate points in each of the default seeds, followed by every
pass, compaction, and settling pass in the sized optimizer.

```sh
node tools/tala-pilot/check-cluster-sized-candidates.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --trace /tmp/ferrigura-tala-sizeless-reference \
  --ferrigura target/debug/examples/tala_pilot \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

### Configured seeds

`check-configured-layout.mjs` compares the public Rust layout with the pinned
Go engine for default options, a serial default plan, and individual seeds
on a compound and a flat graph. Graph seed data overrides caller seeds,
and duplicate entries keep their first occurrence.

### Selected orientation

After selecting the ordinary seed, native flat and compound layouts can try
that same seed once with distinct-direction votes. Compound layouts can also
try a horizontal source turn. The
retry must preserve the drawing's area and all five quality counts. The
distinct-direction retry must also improve agreement across distinct
connections and preserve agreement across all directed edges.

The pinned observer reports the selected seed and the actual acceptance
decision. The check compares public native nodes, routes, and label positions
with the unchanged Go output, and confirms whether the result kept the
ordinary geometry for that seed. One compound witness also checks that a
later route repair removes two unnecessary container wall crossings without
changing the selected placement.
A measured hub also checks all three fixed seeds through the same final
selection refinements. Two of its seeds accept a rigid hierarchy proposal.

```sh
node tools/tala-pilot/trace-overlay.mjs \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-orientation selected-orientation
GOFLAGS=-overlay=/tmp/ferrigura-tala-orientation/overlay.json \
  tools/tala-pilot/reference/build.sh \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-orientation-reference
node tools/tala-pilot/check-selected-orientation.mjs \
  /tmp/ferrigura-tala-reference /tmp/ferrigura-tala-orientation-reference \
  tools/tala-pilot/rust/target/debug/ferrigura-tala
```

### Rigid compound placement

The rigid-compound observer captures the selected layout's outer blocks,
descendant port offsets, directed ranking graph and proposed translation. The
native checkpoint independently solves the weighted DAG, places the ranked
blocks, and checks the rank coordinates and objective against Go. The check
also verifies boundary ordering and translation for every descendant. The
accepted public layouts include a relocated frame that retains its interior
routes, an exterior corridor that contracts after the rigid trial wins, and
two shared port fans whose changed edges are recorded by the Go observer.

```sh
node tools/tala-pilot/trace-overlay.mjs \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-rigid rigid-compound
GOFLAGS=-overlay=/tmp/ferrigura-tala-rigid/overlay.json \
  tools/tala-pilot/reference/build.sh \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-rigid-reference
node tools/tala-pilot/check-rigid-compound.mjs \
  /tmp/ferrigura-tala-reference /tmp/ferrigura-tala-rigid-reference \
  tools/tala-pilot/rust/target/debug/ferrigura-tala
```

The ranked visibility check captures each isolated hierarchy's rectangle ports,
boundary layers, and rank lanes before merging them into the complete routing
graph. It checks the ordered vertices, merged link geometry and port owners.
Run `check-ranked-raw-routes.mjs` with the `trace-raw-routes.mjs` Go binary
to verify the subsequent ranked routing flavor and its materialized paths.

```sh
node tools/tala-pilot/trace-overlay.mjs \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-ranked-visibility ranked-visibility
GOFLAGS=-overlay=/tmp/ferrigura-tala-ranked-visibility/overlay.json \
  tools/tala-pilot/reference/build.sh \
  /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-ranked-visibility-reference
node tools/tala-pilot/check-ranked-visibility.mjs \
  /tmp/ferrigura-tala-reference /tmp/ferrigura-tala-ranked-visibility-reference \
  tools/tala-pilot/rust/target/debug/ferrigura-tala
```

### Authored routes and edge labels

The native rectangle-loop paths use the same projection as the general
adapter for completed polylines. It restores source-only edge traversal,
mirrors the label anchor and unlocked fraction, and drops redundant route
points before calculating the label center used by Ferrigura.

This check feeds the pinned Go winner's routes to that Rust projection
for all measured flowcharts and repeats each with a source-only arrow.
The observer leaves the Go layout output unchanged.

```sh
node tools/tala-pilot/trace-overlay.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-route-output route-output
GOFLAGS=-overlay=/tmp/ferrigura-tala-route-output/overlay.json \
  tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-output
node tools/tala-pilot/check-route-output.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --trace /tmp/ferrigura-tala-traced-output \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

Pass `--write` to refresh the checked-in route projection fixtures after
the comparison passes.

### Flat orthogonal visibility graph

The Observatory replay compares all stages of the flat visibility graph
from ordered rectangle ports to perimeter and halfway points, boundary
layers, tunnel links, joined row and column links, and center links. Vertex
storage order is compared within stages where Go fixes it. The final
comparison matches variable-order vertices by coordinates and center-owner
identity and compares the ordered links and port metadata exactly.
The traced runner's final output must match independent Go byte for byte.

```sh
node tools/tala-pilot/trace-overlay.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-ovg ovg-seed
GOFLAGS=-overlay=/tmp/ferrigura-tala-ovg/overlay.json \
  tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-ovg
node tools/tala-pilot/check-ovg-seed.mjs \
  /tmp/ferrigura-tala-reference /tmp/ferrigura-tala-traced-ovg \
  tools/tala-pilot/rust/target/debug/ferrigura-tala
```

### Raw orthogonal routes

The Observatory check starts from Ferrigura's measured input and verifies
the finished node boxes, routing identities, and source-ordered edges
against Go. It compares the order, strategy, visibility vertices, and
cost of all three routing flavors for seed 1, then the selected flavor,
materialized port and turn coordinates, and the balanced paths.

```sh
node tools/tala-pilot/trace-raw-routes.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-raw-routes
GOFLAGS=-overlay=/tmp/ferrigura-tala-raw-routes/overlay.json \
  tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-routes
node tools/tala-pilot/check-raw-routes.mjs \
  /tmp/ferrigura-tala-reference /tmp/ferrigura-tala-traced-routes \
  tools/tala-pilot/rust/target/debug/ferrigura-tala
```

Pass the label-traced Go binary from the next section and
`target/debug/examples/tala_pilot` as the fourth and fifth arguments to
verify the complete fixed-seed result. The checker places labels on the
native balanced paths, normalizes the layout, and checks the final node
boxes, routes, label centers, and the SVG painted by Ferrigura. This run
uses seed 1 and checks the assembled stages through the test runner. The
public default multi-seed renderer has its own comparison.

The generated [raw routing matrix](./check-raw-route-matrix.mjs) checks all
three flavors across 128 positioned inputs, including each constructor's
preparation work. The candidate score check
compares all three complete native Observatory and Workshop candidates and
then draws each default winner through the public Ferrigura renderer.

### Ordinary edge label placement

The trace passes already routed geometry, node obstacles, and previously
placed label boxes to the native edge label search. It compares each chosen
anchor and fraction, label geometry, exact conflicts, score, and every
alternative collected during a repair search.

```sh
node tools/tala-pilot/trace-overlay.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-labels edge-label-placement
GOFLAGS=-overlay=/tmp/ferrigura-tala-labels/overlay.json \
  tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-labels
node tools/tala-pilot/check-edge-label-placement.mjs \
  /tmp/ferrigura-tala-reference /tmp/ferrigura-tala-traced-labels \
  tools/tala-pilot/rust/target/debug/ferrigura-tala
```

Pass `--write-fixture` to refresh the checked-in Library repair search.

### Completed candidate scoring and seed selection

The candidate-score trace observes each completed ordinary Go attempt before
the public engine considers optional placement and route refinements. The
Rust scorer receives positioned geometry and resolved decoration boxes.
The check compares exact penalty, unrounded area, work consumed and the
winning seed. It checks that the traced runner produces the same complete
layout as an independent uninstrumented Go runner.
With the Ferrigura example binary, the same check verifies all three native
layouts and SVGs on Observatory Services, Publishing Flow, Workshop Edges,
and Cross Review. It also exercises the public entry points for the winning
layout of each diagram.

```sh
node tools/tala-pilot/trace-overlay.mjs /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-score candidate-score
GOFLAGS=-overlay=/tmp/ferrigura-tala-score/overlay.json \
  tools/tala-pilot/reference/build.sh /tmp/ferrigura-tala-d2 /tmp/ferrigura-tala-traced-score
node tools/tala-pilot/check-candidate-scores.mjs \
  --reference /tmp/ferrigura-tala-reference \
  --traced /tmp/ferrigura-tala-traced-score \
  --ferrigura target/debug/examples/tala_pilot \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

Pass `--write-fixtures crates/ferrigura-tala/src/quality/go-candidates.json`
to regenerate the Ferrigura cases shared with the Rust test suite. Then
check the independently pinned D2 completed layouts and their calibrated
work bound through the same scorer:

```sh
node tools/tala-pilot/check-upstream-quality.mjs \
  --d2 /tmp/ferrigura-tala-d2 \
  --overlay /tmp/ferrigura-tala-score/overlay.json \
  --rust tools/tala-pilot/rust/target/debug/ferrigura-tala
```

Use `--write-fixtures` on that command to regenerate the upstream score
records after verifying them against Rust.

## Findings

- The delivery cycle has eight bends with ELK. The Go reference draws
  seven straight connections. With `--native`, the report measures Ferrigura's
  TALA routes and keeps the Go SVG for parity checks. Plan, Code and Build
  share the first row. Only the return from Test has two bends.
- The nested library diagram goes from 10 bends with ELK to 4 with TALA.
  TALA uses a narrower, taller canvas and puts more total length into its
  routes.
- ELK draws the directional publishing flow with shorter routes in total,
  687 versus 930 SVG units.
- TALA cuts bends and total route length in the cyclic observatory diagram.
  Both engines avoid crossings.
- TALA grows the rectangular sensor and panel in the workshop diagram to
  make room for parallel connections.
- In the service mesh, TALA uses fewer turns and shorter routes and adds two
  crossings. ELK places the groups in a wide, shallow strip.

The source build generates all nine TALA SVGs through Ferrigura's Rust render
API. The homepage's `layouts:check` compares each SVG byte for byte with the
saved capture from the pinned Go implementation's default layout.

## Benchmark a release build

```sh
cargo build --release --locked -p ferrigura --features tala --example tala_pilot
node tools/tala-pilot/benchmark.mjs > /tmp/tala-benchmark.json
```

The recorded run times the two Rust layout engines. Pass `--reference` with
the Go runner above for a separate fixed-seed upstream layout measurement. The Rust layout timing includes each engine’s adapter and the
application of its geometry. Parsing, text measurement, SVG painting,
subprocess startup and JSON are outside the timed layout intervals. The Rust
render timing covers the public Rust render method on a reused renderer,
including parse, measurement, layout and SVG painting. Each interval runs
in its own process and the script records that process’s peak RSS where
`/usr/bin/time` supports it. The default run uses ten warmups and fifty samples.
TALA support failures are recorded with their diagnostics in the JSON.

The [recorded result](./benchmark-results.json) identifies the versions,
hardware and build profile, plus median, p95 and memory for each case.
It records the source revision used for the measured build.

The selected route matrix generates 48 measured cycles with varying sizes,
layout directions, chords, and captions. It compares ordered geometry from the
native layout and the pinned Go default, including the post-selection route
changes. The five generated examples with a detected leaf cluster can remain
unsupported while clustered placement is being ported. Run it with both binaries:

```sh
node tools/tala-pilot/check-selected-flat-routes.mjs /tmp/tala-reference tools/tala-pilot/rust/target/debug/ferrigura-tala
```

### Verify a TALA-enabled Node archive

On a matching native host, build and install the generated facade and platform
archives in a clean directory. The check renders a flowchart with both engines
and checks the two installed copies of the license notices. The MPL notice
links to the committed source used by the addon.

```sh
FERRIGURA_PACKAGE_TALA=1 pnpm -C node build
FERRIGURA_PACKAGE_TALA=1 pnpm -C node pack:check
```

Use the same commands without the environment setting to verify the default
package and its TALA-unavailable error. These commands verify local archives.
The release workflow selects the build profile for official packages.
