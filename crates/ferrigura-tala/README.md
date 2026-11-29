# ferrigura-tala

A native Rust port of a bounded subset of the TALA layout algorithm in D2.
The experimental Ferrigura integration covers:

- Up to twelve disconnected rectangles.
- An isolated rectangle with labeled or unlabeled self-loops.
- One directed connection between two congruent rectangles, subject to size
  and caption limits.
- Two to four target-arrow connections with the same source and target between
  congruent rectangles with integral dimensions. This requires an explicit
  flow direction. Horizontal connections can carry captions that share the
  same measured height and fit between the edge routes.
- Straight paths of three to five standard rectangles with a single target
  arrow on each connection and enough room for the measured edge captions.
- Ordinary rectangular components, including directed cycles and labeled
  edges. Connected components support multiple self-loops on a node and
  can retry the selected layout with compatible loops at separate corners.
  Disconnected layouts support a single self-loop per ordinary node.
  This path covers components whose placement needs no tree, hierarchy,
  cluster, or hub rewrite.
- A connected rectangular compound with supported nested frames, directed
  cycles, labeled edges, and cross-frame routing. Leaf clusters are supported
  at the root and inside frames. The compound path evaluates the three default
  D2 seeds.
- Independent compound components with rectangular frames. Their route
  search uses the actual port geometry of nearby nodes and frames from other
  components. Detached scopes can include leaf clusters with supported shapes.
- One chain of nested containers around a single rectangular leaf, supported
  unlabeled self-loops, or a supported unlabeled connection between two
  congruent rectangles in the innermost container.
- One unlabeled one-way edge between an outer rectangle and a container or
  its only child. This case requires standard-size rectangles and an
  explicit flowchart direction.
- Two disconnected unary container chains, optionally inside one common
  outer container, with one rectangular leaf per chain.

The public Ferrigura renderer uses its existing engine without an explicit
TALA request. The Go reference and stage replay instructions are in the
[development harness](../../tools/tala-pilot/README.md).

The source pin, attribution, and file map are in [NOTICE.md](./NOTICE.md).
The TALA port uses [MPL-2.0](./LICENSE). Its Go-compatible random source
uses [BSD-3-Clause](./LICENSE-GO). The authored CSS alpha parser includes code under the
[MIT license](./LICENSE-CSSCOLORPARSER).
