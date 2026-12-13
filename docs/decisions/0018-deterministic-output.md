# 0018 Repeatable renders on a fixed build and target

**Scope:** repeatability with a fixed renderer build, target, text, configuration, render options and fonts. Layout arithmetic and font measurement are covered by [0012](./0012-layout-engines-ported-exactly.md) and [0010](./0010-text-measurement-and-fonts.md).

## Decision

With the build, target and fonts fixed, ferrigura produces repeatable SVG from the same text, configuration and render options. A gantt chart that reads the clock also needs a fixed `now`. Where the reference reads the page it runs in, ferrigura takes a fixed value or an option:

- **Random numbers** come from fixed values: a fixed fraction for the divergence of rough.js double strokes, and ids derived from the input where the reference draws random ones.
- **The clock** is read only for the dates that depend on it (the gantt's today marker and dates without a day): from `RenderOptions::now` when it is set, from the system clock otherwise. Dates are in UTC.
- **The screen** is the harness page's: a renderer that reads the screen or its container (the gantt's `offsetWidth`) gets 1200 px, unless the configuration sets a width.
- **Render state is local.** Counters and IDs live for one render. A process can reuse the verified default font bytes. Registered fonts belong to their renderer.
- **The SVG id** is derived from the text, configuration, and render options unless the caller sets one. The options include `compat`, the color scheme, animation order and speed, font embedding and sources, an explicitly requested layout engine, and an explicit `now`. Give repeated instances of the same inputs distinct explicit ids when inlining them together.

## Why

Repeatable renders let build tools cache and diff SVG and let the test suite pin output bytes ([0005](./0005-quality-gates.md)). The reference can carry module-level state between renders, so the comparison harness controls the clock, random numbers and viewport ([0015](./0015-differential-testing.md)).

## Consequences

- A gantt chart that depends on today is reproducible only with `now` set.
- The whole-corpus byte snapshots run on Linux arm64. The native replay tests check a sample byte for byte in fresh processes on each tested target. For that sample, the [native replay report](../DEVELOPING.md#the-checks) compares elements, text, embedded fonts and numeric geometry across targets against Linux arm64.
- The harness page fixes the reference's clock, random numbers and screen to the same values, and `port:geometry <type> --self` renders the reference twice to find what it does not yet fix.
- Any change to a text, even a `%%` comment, changes its default id and so its snapshot.
- Hidden options pass the reference's seeds to ferrigura for the comparison; they are not part of the interface.

## Related

[0005](./0005-quality-gates.md), [0015](./0015-differential-testing.md), [0017](./0017-reproduce-the-reference.md); [LEARNINGS.md](../LEARNINGS.md#the-page-fixes-the-clock-the-random-numbers-and-the-environment), [LEARNINGS.md](../LEARNINGS.md#the-reference-keeps-state-between-renders-ferrigura-does-not).
