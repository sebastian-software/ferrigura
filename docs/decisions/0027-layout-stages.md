# 0027 Layout stages around ELK

## Decision

Keep the ELK Layered port in `ferrigura-elk` under EPL-2.0 ([0012](./0012-layout-engines-ported-exactly.md), [0013](./0013-licenses-of-ported-code.md)). The MIT-licensed `ferrigura-render` owns the layout choices of the [default rendering](./0023-the-default-rendering.md). It can adjust the input, place nodes along their layers through the placement hook, or revise a finished route.

The hook exchanges plain data. ELK supplies layers, order, dimensions, gaps and ports. The caller implements `Placement` outside the port and returns positions through that data. Keep diagram semantics, scoring and routing rules in the renderer. The port checks layer order and minimum gaps and keeps its placement if the candidate violates either.

A stage applies only when its preconditions hold. For example, a decision can use a side exit when the new segments have a clear path. Keep the existing route when a stage cannot establish clearance. When a note cannot stand beside its state, the renderer runs layout again with that note in the graph.

A stage that revises finished routes to improve them takes a change only where a stated cost drops and no crossing is added. It keeps the nodes, the ends of every edge and the drawing's size, and it bounds its work by the size of the drawing. The order of the routing slots in a flowchart with merged edges is one such stage ([flowchart](../diagrams/flowchart.md#routing-slots)).

## Verification

Sweep the corpus and compare SVG bytes with the baseline, requiring identical output outside the intended change. Count bends before and after route changes and inspect the affected drawings for crossings, obscured labels and lost clearance. Pin the intended geometry in a facade test. In `crates/ferrigura/tests/snapshots/svg.tsv`, each line records the path and its hash. Update the affected hashes with the change and explain why they moved.
