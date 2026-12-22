# Recorded inputs

Each file here is a measured graph that a parity check needs, either because a
stored Rust checkpoint was recorded from it or because it still takes a Go path
that the graph Ferrigura measures today no longer reaches. Unlike
`../captures/`, these files do not follow the renderer. Ferrigura's current
measurement goes into the checks through `captures/` and through `measure`, next
to these inputs.

| File | Read by | Why it stays fixed |
| --- | --- | --- |
| `observatory-services.measured.json` | `check-sizeless-placement.mjs`, `check-ovg-seed.mjs` | The stored stages in `crates/ferrigura-tala/src/initialize/fixtures.json` and `sizeless/observatory.json`, and the stored visibility graphs under `ovg_seed/`, were recorded from this graph. |
| `service-mesh.measured.json` | `check-compound-dejitter.mjs` | Go's Dejitter moves a node of this graph on seeds 1 and 3. |
| `library-architecture.measured.json` | `check-edge-label-placement.mjs` | Go's label placement runs a repair search on this graph. |
| `handoff-paired-panels.measured.json` | `check-source-handoffs.mjs` | Go places the paired panels with handoffs. The file is `fixtures/handoff-paired-panels.mmd` as measured with no direction on its subgraphs; the check fails if the current measurement differs in anything else. |

Each file holds a measurement that a Ferrigura build wrote. Change one only by
measuring again, never by hand. The checks that read these files compare both
engines on them, so native and Go agree on every recorded input.
