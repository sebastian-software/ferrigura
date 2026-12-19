# Mermaid

[Mermaid](https://mermaid.js.org/) is the original: the TypeScript library that defines the syntax and draws it in a browser, MIT-licensed, by the mermaid-js project (npm package `mermaid`). ferrigura implements Mermaid's syntax for ten diagram types in Rust without a browser.

## What ferrigura keeps

- **The syntax and the models.** Each type's parser and DB are ported with Mermaid's syntax quirks and covered by Rust spec tests and canonical model checks.
- **The layouts.** Mermaid's engines are ported rather than replaced: ELK Layered (the default layout since Mermaid 12.0) in `ferrigura-elk`, cose-bilkent in `ferrigura-cose`, the tidy tree, and each type's own renderer with its d3 pieces. They match the JavaScript engines on captured inputs.
- **The browser's arithmetic where it shows.** Chromium's text rounding, its `Math` functions (`ferrigura-jsmath`) and its path bounds (`ferrigura-path`) are reproduced so layout calculations stay predictable across runs.
- **Visual design on top of the engines.** Ferrigura renders every supported type with its own look, measures and layout stages ([0023](../decisions/0023-the-default-rendering.md), [0027](../decisions/0027-layout-stages.md)).

## Where ferrigura differs, by decision

| Topic         | Mermaid (12 & 13)                                                                                | ferrigura                                                                                                               | Decision                                                |
| ------------- | ------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------- |
| Runtime       | Browser with a DOM (v12, or headless via mermaid-cli); DOM-free JS core in v13                   | Rust: a library, a CLI and a native Node addon; no browser, no WebAssembly                                              | [0006](../decisions/0006-rust-only-no-browser.md)       |
| Parsers       | Jison and Langium grammars (rewritten modular plugins in v13)                                    | Hand-written parsers, compared with Mermaid's syntax specs                                                              | [0007](../decisions/0007-hand-written-parsers.md)       |
| Labels        | HTML in `foreignObject` by default in v12; SVG text in v13                                       | SVG text, Markdown as styled runs; exact shaping from real font files                                                   | [0009](../decisions/0009-svg-text-labels.md)            |
| Fonts         | Page fonts measured by DOM (v12) or built-in font metric tables (v13); no embedded subsets       | Registered or verified default faces, embedded by default                                                               | [0010](../decisions/0010-text-measurement-and-fonts.md) |
| Themes        | About a dozen themes and `themeVariables`, computed per render                  | `redux-color` and `redux-dark-color` as CSS custom properties with attribute fallbacks; `colorScheme: auto` writes both | [0011](../decisions/0011-themes-as-css-variables.md)    |
| Interactivity | Click callbacks, tooltips, the `loose` and `sandbox` security levels            | Links stay `<a>`, tooltips become `<title>`; no scripts                                                                 | [0006](../decisions/0006-rust-only-no-browser.md)       |
| Ids           | The caller's id, and random ids inside some diagrams (mindmap)                  | Derived from the text and configuration unless the caller supplies an id                                                | [0018](../decisions/0018-deterministic-output.md)       |

## Speed and size

In the [105-input benchmark](./README.md#render-time), Mermaid 12.2.0 took 15.45 ms per diagram at the median and 44.70 ms at the 90th percentile. A reused ferrigura renderer took 0.16 ms and 0.48 ms. `mermaid.min.js` is 5.5 MB, 1.57 MB gzipped.

Chromium's profiler puts 57 percent of Mermaid's render time into `assignWithDepth`: `getConfig()` returns a deep copy of the whole configuration, theme variables included, and the renderers, shapes and labels call it again and again. The layouts take 17 percent, DOMPurify 10, and the DOM measurement with the layout it forces only 4. A change to Mermaid that hands out the configuration once per render, or as a frozen object, would be worth more than measuring text another way. ferrigura had the same weakness in a smaller form: on 2026-10-17, 84 percent of a small render went into resolving its configuration and theme. Since decision 0008, step 2, the configuration no longer shows in the profile of a render without a directive (the overview has the profile).

## What is not there yet

- The `handDrawn` look (rough.js sketching), math in labels (KaTeX), images and icon packs in flowcharts, and automatic system fallback for scripts the default faces do not cover (CJK, kana and Arabic). Hosts can register fallback fonts explicitly.
- The known gaps of each diagram type are listed on its page, and the coverage of all of them in the [index of the diagram types](../diagrams/README.md).
