# 0022 The stable public API

**Scope.** The 1.x compatibility promise for the Rust facade, the CLI, and the npm package.

## Published interfaces

- **Rust.** The documented `ferrigura` facade covers the render functions, renderer and builder, configuration values and warnings, render options, font registration, and built-in diagram plugins. Public types and traits used by those signatures carry the same promise through the facade. Documented Cargo features and the minimum Rust version are part of the interface. The development geometry probes live under the hidden `ferrigura::probes` module, outside the promise.
- **Node.js.** The documented ESM exports and TypeScript declarations of `@ferrigura/core` and `@ferrigura/core/font-catalog` are supported, as are the documented Node.js floor and platform support. The facade's render calls are synchronous and return SVG strings. The native addon, platform package internals, and native loader are implementation details.
- **CLI.** The documented flags, option values, subcommands, stdin and file handling, SVG destinations, and exit statuses are supported. Status 0 indicates success, 1 indicates an operational or render failure, and 2 indicates a usage error. SVG goes to the requested destination and errors go to stderr. Human-readable diagnostic and help text may change.
- **Implementation crates.** The direct APIs of `ferrigura-cose`, `ferrigura-elk`, `ferrigura-jsmath`, `ferrigura-model`, `ferrigura-path`, `ferrigura-render`, `ferrigura-syntax`, `ferrigura-tala`, and `ferrigura-text` are experimental. Their shared version identifies the release they ship with ([0004](./0004-one-version-one-release.md)). Direct consumers who need a fixed implementation can use exact version requirements. Each release must build with the internal dependency versions its manifest allows. When changing a direct API, preserve any entry point an earlier release can resolve, or narrow dependency requirements before allowing conflicting versions.

## Configuration and rendering

The promise covers supported diagram syntax, documented configuration keys and value meanings, and documented defaults and precedence. Site settings override defaults. Diagram front matter and then init directives supply document overrides for eligible keys, subject to the merge and typed-reader rules in [0008](./0008-canonical-model-and-typed-views.md). The host controls secure keys and the `maxTextSize` and `maxEdges` limits. The host selects font sources and render options. Documented font discovery, cache, and offline environment settings are part of the interface. See [Fonts](../fonts.md#default-fonts-and-offline-use). An explicitly requested layout engine takes precedence over the document's setting. Keys imported from the Mermaid schema that ferrigura does not implement carry no behavioral promise.

The default mode uses ferrigura's look and measures ([0023](./0023-the-default-rendering.md)). Choose `compat: true` in Rust or Node.js or `--compat` in the CLI for Mermaid's geometry and look, including its flowchart routing ([0019](./0019-mermaid-geometry-with-compat.md)). This mode targets the Mermaid revision recorded by the development harness. Layout, visual details, generated IDs, and SVG bytes may change for rendering fixes or moves of that pin. The supported options, their documented meanings, and the two render modes stay in place. Determinism is defined for fixed render conditions in [0018](./0018-deterministic-output.md). Output changes go through the snapshot and reference checks in [0005](./0005-quality-gates.md) and [0014](./0014-upstream-reference-at-a-pin.md).

## Errors and API growth

Rust exposes `Error::Parse`, `Config`, `Options`, `Text`, `Layout`, and `Unsupported`. The categories and their payload types are stable. `ParseError` contains a message and a one-based line and character column. `TextError` reports font, shaping, measurement, and embedding errors. Error payloads use Ferrigura or standard-library types. Diagnostic wording, the selected source position, and error source chains may improve. Node.js throws JavaScript errors for failed calls. Engine diagnostics are human-readable. Consumers can handle failures through the thrown error.

`Error` and `TextError` are nonexhaustive. Match the cases a consumer understands and keep a fallback. Existing structs with public literals, including `RenderOptions`, keep their fields and types. Existing exhaustive enums keep their variant sets. New stable types designed to grow use constructors and private fields or nonexhaustive declarations. Take new capabilities through additive methods and entry points when an existing Rust struct literal would break. TypeScript additions preserve existing calls, object shapes, and return values.

## Updating pre-1.0 callers

- Use `ferrigura::ParseError` and `ferrigura::TextError` to match error payloads without importing an implementation crate. Match `TextError::Shape(message)` for the diagnostic string. Add a fallback to an exhaustive match on `ferrigura::Error`.
- Use `RenderOptions { compat: true, ..Default::default() }` in place of `FlowchartMode::Mermaid`, `{ compat: true }` in place of `{ flowchartMode: 'mermaid' }`, and `--compat` in place of `--flowchart-mode mermaid`. Omitting the switch selects ferrigura's layout and look.
- Geometry comparison tools in the checkout import the flowchart hooks from `ferrigura::probes`.

## Checks

CI runs a Rust consumer example through the documented facade paths and compares the public error declarations from rustdoc with the checked-in contract. A changed payload, including a type from a dependency, changes that comparison. CI compiles TypeScript consumer examples against the installed npm tarball, including the font catalog subpath. The CLI's integration tests exercise its published command, inputs, and exit statuses. See [Developing ferrigura](../DEVELOPING.md#public-api).

## Related

[0004](./0004-one-version-one-release.md), [0018](./0018-deterministic-output.md), [0019](./0019-mermaid-geometry-with-compat.md), [0020](./0020-diagram-types-as-plugins.md), [0023](./0023-the-default-rendering.md), [0026](./0026-experimental-tala-selection.md).
