# 0010 Text measurement and runtime fonts

**Scope:** how ferrigura measures and wraps text, how it loads fonts, and how they reach the viewer (`ferrigura-text`). It does not cover how labels are written into the SVG ([0009](./0009-svg-text-labels.md)).

## Decision

**Only text is measured; every other size is calculated.** Measuring needs the exact font the viewer sees, so ferrigura verifies the default package and embeds the glyphs a diagram uses as a subset in the SVG by default.

- **Registered faces:** the text and renderer APIs accept explicit local TTF or OTF bytes or paths through `FontRegistry`. Each resolved `Arc<Face>` owns its bytes and explicit fallback chain. Family lists resolve against registered names. Weights select the nearest design in the requested style, with upright fallback for missing italic. Missing characters are measured with the primary face’s missing glyph. Embedded SVG draws it using a display-only font with a single private-use mapping. The renderer retains the source text in an accessible label. In name-only output the viewer may substitute a system font.
- **Compatible defaults when no fonts are supplied:** Ferrigura Sans (derived from Lexica Ultralegible, with variable upright and italic designs covering weights 300–700) for text and Atkinson Hyperlegible Mono for code, under the SIL Open Font License. For what they lack: Noto Sans Math for the arrows (U+2190–21FF, its arrows block only), Noto Sans Symbols 2 for the symbols of U+2600–27BF, and a cut of Twemoji Mozilla for the color emoji with emoji presentation.
- **Fallback:** as a browser does with a `font-family` list, a run is split where a face lacks a character and the next face has it; each part is shaped and measured in its own face, and the text names every family it uses, so the viewer draws what was measured. The other designs of the run's own family come first, nearest weight, then the same style, then the lighter weight, so a styled label borrows from its family before any other face. The text registry accepts further fonts with an explicit fallback chain and returns diagnostics for missing glyphs.
- **Measurement:** `harfrust` (HarfBuzz's Rust port) for shaping and `read-fonts` for metrics, with kerning and ligatures, rounding ascent and descent to whole pixels as browsers do.
- **Wrapping:** a port of Mermaid's own algorithm for SVG labels (break at spaces, pack greedily, split an overlong word into graphemes with `unicode-segmentation`), so lines break where Mermaid breaks them.
- **Subsets:** `skera` selects the glyphs required by each diagram. A hash of the embedded designs identifies the family. For the verified Ferrigura Sans files, each style shares one WOFF2 subset across all weights. The subset and its cache key include the standard ligatures selected by shaping each run separately. Weight 400 alone uses the static default instance. Other weights use the variable subset and the label's CSS weight. For registered fonts, the cache key includes the weight and a digest of the distinct text runs. Removing unused standard ligatures must save bytes and reproduce the original shaping of every run, including tabular figures when requested.

Supplied fonts belong to each immutable renderer, including their owned bytes, fallback chain,
and CSS identities. Local registration and explicit fallback are supported for 1.0. Concurrent
renderers cannot change one another's selection. Their caches include the supplied inputs. With
registered fonts, global and per-type family settings resolve registered aliases. Implicit per-type
defaults inherit the global primary, while explicit unresolved family lists fail with registration
guidance. Renders using verified defaults retain the default face for each text role.
[The font API](../fonts.md) defines the host-facing contract.

Each supplied design has a distinct embedded family, and `font-synthesis: none` prevents the
viewer inventing a weight or slant that was not measured. Registered variable faces use the requested weight within the font’s range.
Other axes keep their defaults. We pin these values in an `@font-face` descriptor. TrueType, CFF, and CFF2 faces embed the
outlines needed for the label text. Measurement and ink bounds use the registered face.

The CLI and Node.js load a pinned package from the CDN on first use and share its verified
disk cache with Rust. A separate npm font package would duplicate this cache for one host. This keeps font files out of the binaries and gives all three hosts
the same designs, including the precise symbol subsets. The Rust libraries leave network
access to the caller. A local directory supports isolated builds. A host that already serves
matching web fonts can omit embedded data while keeping the same measurements. In this
name-only mode the host can supply HTTPS URLs for the viewer to load with `@font-face`.
The [open font catalog](../fonts.md#open-font-catalog) pairs TTF designs for measurement
with WOFF2 designs for browsers. The CLI and Node.js resolve additional catalog families
only on explicit request. A family name in a diagram never chooses a download URL.

## Why

Mermaid's default fonts (Trebuchet MS, Verdana, Arial) are system fonts that cannot be shipped, and a font that differs from the measured one breaks the layout. With registered character coverage, embedded subsets let viewers render the measured designs, and keep the text selectable, searchable and accessible. Widths match Chromium within its 1/64 px rounding, text box heights exactly, and wrapping is identical ([LEARNINGS.md](../LEARNINGS.md)).

Weighed and not chosen: converting text to paths (exact, but not selectable or accessible); `cosmic-text` (much heavier than the parts needed); `rustybuzz` and `ttf-parser` (unmaintained in favor of HarfRust); and wrapping at UAX #14 break opportunities (reads better for some text, but breaks lines differently from Mermaid).

## Consequences

XY value labels and numeric columns in the pie legend use tabular digits. Measurement and font subsetting both apply the OpenType `tnum` feature, and the subset cache distinguishes tabular runs from ordinary text. Ferrigura Sans defaults to proportional digits and keeps a slashed zero in both sets of figures. Its `zero` alternate reverses the slash.

- `@font-face` rules are global to an HTML page, so two diagrams with different subsets under one family name would break each other's labels; hence the unique names per subset.
- WebKit lays SVG text out from unkerned per-character widths and paints it kerned, so it can place a kerned run away from where it was measured. The labels of the unified renderer are therefore placed run by run with an explicit `x` and `text-anchor="start"` (`ferrigura-render/src/unified/label.rs`); the custom renderers keep the reference's `middle` and `end` anchors for their titles and labels, which WebKit may draw slightly off.
- The default Twemoji subset omits the zero-width joiner (U+200D), emoji variation selector
  (U+FE0F), and combining keycap (U+20E3). A family such as 👨‍👩‍👧 can appear as separate people.
  A keycap such as 1️⃣ can take more space on screen than the measured digit.
- CJK, kana, Arabic and the emoji and symbols the default faces lack need registered fallback fonts.
  Coverage does not by itself establish shaping or bidirectional layout. The Rust host can preflight
  known labels with `FontRegistry::missing_glyphs` or receive warnings about visible labels from
  `Renderer::render_with_warnings`. The CLI writes these warnings to standard error. See
  [font inputs](../fonts.md).
- The browser font checks load the same font files as web fonts in Chromium ([0015](./0015-differential-testing.md)).

## Related

[0009](./0009-svg-text-labels.md), [0013](./0013-licenses-of-ported-code.md) for the fonts' licenses, [LEARNINGS.md](../LEARNINGS.md).
