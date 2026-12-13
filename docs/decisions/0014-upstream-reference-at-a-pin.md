# 0014 The reference is upstream Mermaid at a pin

**Scope:** what ferrigura is checked against, how that reference is built, and where each difference between the two is recorded. It does not cover how the comparison itself works ([0015](./0015-differential-testing.md)).

## Decision

The reference is upstream Mermaid at a pinned commit, with a few patches. `tools/reference/pin` names the commit and the newest Mermaid release it contains; `tools/reference/patches/` holds the patches, applied in the order of their names; `tools/reference/setup.sh` fetches the commit, applies the patches and builds it in `target/reference/<commit>`.

The reference is compared with ferrigura's `compat` rendering ([0019](./0019-mermaid-geometry-with-compat.md)); the default rendering departs from it on purpose ([0023](./0023-the-default-rendering.md)). Test instrumentation exposes layout inputs and outputs without changing ordinary reference renders. The stylesheet comparison checks `compat` against the reference rule by rule; public render tests cover background opacity in both renderings.

The rendering facade rejects raw input above the host `maxTextSize`, including comments and front matter, instead of using Mermaid’s replacement or comment-stripping fallback. It also rejects invalid host limits and keeps both limits under host control even if `secure` is customized. These defensive differences apply before diagram parsing.

For options typed as booleans, the renderer uses the schema default when a string or number reaches the typed reader. This applies in both renderings and is visible to Rust hosts through configuration warnings ([0008](./0008-canonical-model-and-typed-views.md)).

Because ferrigura renders SVG strings in Rust without Mermaid’s post-render browser `DOMPurify.sanitize` pass ([0006](./0006-rust-only-no-browser.md)), rendering sinks that Mermaid leaves to DOMPurify (`state` click links, `gantt` task links, `sequence` actor links and icons, `imageSquare` `href`, and unified node anchors) validate URLs against `securityLevel` using DOMPurify’s permitted URI scheme list (`http`, `https`, `ftp`, `ftps`, `mailto`, `tel`, `callto`, `sms`, `cid`, `xmpp`, `matrix`, plus relative URLs without a scheme, and embedded raster `data:image/...` URIs on `imageSquare` `href` — sequence actor icons run `sanitizeUrl` first as Mermaid’s `drawImage` does, so `data:` URLs become `about:blank` there) and replace disallowed schemes (such as `javascript:`, `vbscript:`, active `data:` payloads, and custom protocols) with `about:blank` unless `securityLevel` is `loose`, while preserving accepted URLs verbatim so safe links and images match the reference. Both the parser-side `sanitizeUrl` port and the render-sink validator also bound obfuscation decoding to 8 passes and fail closed to `about:blank` so deeply nested escapes cannot trigger quadratic work.

ELK's network simplex adds node dimensions and gaps in signed 32-bit integers. Before resolving site settings and diagram overrides, ferrigura limits global, theme and graph `fontSize` values to 0–4,096 pixels. For flowcharts, states, classes, entity relationships and mindmaps, it also limits configured minimum node and entity widths, wrapping widths, padding and node and rank spacing to 0–65,536 pixels. If the solver cannot build a feasible tree or exchange an edge, the layout reports an error. An optional placement refinement can keep the existing positions.

In Markdown labels, ferrigura stops searching for the end of an inline link or image before the 65th opening parenthesis following `](`. This bounds repeated scans of overlapping destinations. If no link matches within that window, the lexer continues with its other inline rules.

After breaking an oversized SVG label word, ferrigura tests each remaining line through the first grapheme that exceeds the width. This bounds repeated shaping of long suffixes. The reference also tests each suffix as a whole before breaking it. A suffix can fit in the reference and break in ferrigura when shaping or entity decoding makes the complete suffix narrower than an intermediate prefix.

The optional draw animation is recorded in [0021](./0021-optional-svg-draw-animation.md).
It leaves the static render unchanged. Its final geometry and pixels are checked
against that render, while ordinary geometry runs compare static output with
the reference.

Every other difference between the reference and ferrigura has exactly one place:

- **ferrigura is behind Mermaid:** a `pending` exception in `tools/port/exceptions.ts`, which names the issue that tracks the fix.
- **Mermaid has a bug that ferrigura does not:** a patch on the pinned commit, whose header says what it fixes and, where there is one, names the upstream issue. The patch goes when the pin moves past upstream's fix.
- **ferrigura leaves something out on purpose**, such as HTML labels ([0009](./0009-svg-text-labels.md)), the dagre layout or configuration options that no code reads: a rule of the comparison or an `unsupported` exception, with its reason.

## Why

The pinned reference gives the port a baseline for checking the supported types. Moving the pin to a newer release exposes differences and brings that release's tests and examples into the comparison.

Weighed and not chosen: a fork of Mermaid as the reference, which checks ferrigura against its own changes and gives no path to newer releases; and the reference's answers frozen as golden files, which are tied for good to one version of Mermaid and bring in none of the tests and examples of newer releases.

## Consequences

- The reference is not in the repository. CI builds it once per pin and patch set and caches the build.
- Renovate opens one pull request per Mermaid minor release that moves the pin, never merged automatically: moving it can need rebased patches and new pending exceptions ([tools/reference/README.md](../../tools/reference/README.md)).
- A run fails on a difference that nothing covers, on a pending exception without an issue, and on an exception that covers nothing any more, so the list cannot outlive the difference it records.

## Related

[0015](./0015-differential-testing.md), [0005](./0005-quality-gates.md).
