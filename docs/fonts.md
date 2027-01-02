# Fonts

## Default fonts and offline use

On the first render without supplied fonts, the CLI and Node.js synchronously fetch the
[default package](https://assets.sebastian-software.com/ferrigura/fonts/defaults/1.2.0/92971842041a6eb33cb0ef8ad241f9ae0b81830c49dda8c4339aaeba3461d6ae.json)
from the Ferrigura CDN. It contains nine font files and their license notices (1,886,197 bytes).
Only the package URL is requested. Diagram text and configuration stay local. The host checks
the size and SHA-256 before caching the file as `<sha256>.json`. A process reuses the loaded
faces. If a cache entry fails verification, remove that file and render again online.

- Set `FERRIGURA_FONT_CACHE` to share a directory across hosts. The default is `ferrigura`
  under `LOCALAPPDATA` on Windows or `XDG_CACHE_HOME` on Unix, falling back to
  `~/Library/Caches` on macOS and `~/.cache` elsewhere.
- For offline deployments, render once with the CLI during setup, copy the cache to the
  target and set `FERRIGURA_OFFLINE=1` to prevent automatic downloads. A cold cache then
  returns an error. The same setup avoids blocking the Node.js event loop on a download.
- Alternatively, set `FERRIGURA_FONT_DIR` to the directory containing all nine original TTF
  files. This takes precedence over the cache. File names and hashes must match the defaults.
- Rust performs no network requests. Supply a populated cache, call
  `ferrigura::default_fonts::load_directory`, or use `default_fonts::ensure_with` to provide
  package bytes on a cache miss. Set paths before initializing the first default renderer.

## Default typography

[Ferrigura Sans](https://github.com/swernerx/ferrigura-sans/tree/6adcc5c2cafec7f01106388839014fb221cf2bc3) provides the default labels.
Two variable TTF files cover upright and italic text. The renderer measures and embeds
each integer weight from 300 to 700, including intermediate values such as 575.
Weights outside that range use the closest endpoint.

The family includes 22 weight-matched arrows (← ↑ → ↓ ↔ ↕ ↖ ↗ ↘ ↙ ⇐ ⇑ ⇒ ⇓ ⇔ ⇕ ⟵ ⟶ ⟷ ⟸ ⟹ ⟺),
status markers (● ○ ■ □), continuation marks (⋮ ⋯) and complete sets of superscript
and subscript digits with plus, minus and equals signs. Labels such as `2H₂ + O₂ → 2H₂O`
stay in one face. Other arrows and color emoji use the separate fallback faces.

Digits are proportional by default. For example, `111` takes less space than `888`.
XY value labels and the numeric columns of pie legends use tabular figures to align digits.
With the full web fonts, use CSS `font-variant-numeric: proportional-nums` (`pnum`) or
`font-variant-numeric: tabular-nums` (`tnum`). An SVG subset includes only the glyphs it uses.

## SVG output

By default each SVG includes the fonts its labels need. For Ferrigura Sans, the SVG
embeds one WOFF2 subset per style. Upright and italic text can each use a different
set of weights. A style used only at 400 gets a static subset. Any other weight
keeps the variable range from 300 to 700, with each label selecting its own weight.

Ferrigura Sans subsets keep the standard ligatures used by the shaped labels.
For example, `office` needs the `ffi` ligature. Separate labels containing `f` and
`i` do not need `fi`. Editing the SVG to add new letter combinations may require
rendering the diagram again.

For registered fonts, Ferrigura follows the standard ligature rules (`liga`) in the
font, including intermediate glyphs needed to build a longer ligature. It embeds
the smaller subset only if every label still shapes to the same glyphs, clusters,
advances and offsets at its selected weight. Otherwise it keeps the ordinary
character subset. Both paths preserve the original font format.

To omit font data, use
`--no-embed-fonts` in the CLI, `{ noEmbedFonts: true }` in Node.js or
`RenderOptions { no_embed_fonts: true, ..Default::default() }` in Rust. Ferrigura still
loads and measures the same faces. The SVG references family names without fetching them.
Supply matching family names, weights, styles and fallbacks in the viewing environment,
for example with the catalog's WOFF2 files and page CSS for inline SVG. Other viewers
may substitute fonts with different metrics. Keep embedding enabled for standalone files.

For a viewer that supports external fonts, optionally specify an HTTPS URL for each
used design in name-only mode. Pass `--font-source "Project Mono:400:normal=https://example.org/mono.woff2"`
in the CLI, `fontSources` in Node.js or `RenderOptions.font_sources` in Rust. Each entry
has a registered `family`, numeric `weight`, `style` and `url`. Ferrigura writes matching
`@font-face` rules. Only the viewer requests these files, subject to its network and
cross-origin policies. Use trusted sources.

## Local font inputs

Local primary and fallback font registration is supported for 1.0. Font files are host inputs.
Rust accepts owned bytes or explicit local files through `Renderer::builder`; the CLI accepts repeated `--font FAMILY=FILE`,
`--font-face FAMILY:WEIGHT:STYLE=FILE`, and `--font-fallback FAMILY` flags. The Node facade accepts
`fonts` entries with one `data` or `path` value and an ordered `fallbacks` list. JavaScript reads
paths and passes bytes to the native addon. Mermaid configuration and diagram directives only
select family aliases; they cannot read files or download fonts.

Without registered faces, rendering uses the verified defaults for each text role. A configured
family list or fallback name leaves this selection in place. When fonts are supplied, the registry
contains only those faces:
register every requested primary or code alias and the desired symbol/emoji coverage. There is no
implicit system discovery or default fallback in supplied-font mode.

## Resolution and ownership

The first registered family is the primary if no global family was configured. Explicit
`themeVariables.fontFamily` takes precedence as it does for other rendering. CSS family lists
choose the first registered alias; later registered names and the explicit fallback chain supply
per-character fallback. Unknown names in a list are skipped, but an entirely unresolved primary
list fails even when a fallback font exists. Matching ignores ASCII case. Supply one literal family
name per registration. Ferrigura quotes an inferred primary family when punctuation or surrounding
whitespace would change its meaning in a CSS family list. Empty names and NUL are rejected.

`font` and `font_file` register weight 400, normal style. Their `font_face` and `font_file_face`
variants accept `FontWeight` and `FontStyle`. Numeric weights range from 1 to 1000. Resolution picks
the nearest registered weight in the requested style, choosing the lighter weight on an equal
distance. Missing italic uses an upright design. The SVG disables synthetic weight and slant and
binds each supplied design to its own subset family, so the browser selects the measured design.

If a registered design lacks a character, the renderer checks the other designs of its family
before moving to other families or explicit fallbacks. It prefers the nearest weight, then the
same style, then the lighter weight. Every design in each default text family covers the same
characters as its siblings.

Each renderer owns immutable font bytes and resolved handles. It is safe to reuse or render
concurrently; renderers with different bytes under the same alias have different identities and
do not share a configuration-only font cache. Low-level resolved `Arc<Face>` handles also remain
usable after their registry is dropped. Replacing a registration leaves old handles valid, but
embedding old and new bytes with identical family/weight/style in one SVG is rejected.

## Formatted runs

A run of a label carries its format beside its face (`ferrigura_text::TextFormat`). A sub- or
superscript run (`<sub>`, `<sup>`) is measured and drawn in its face at the size and offset of the
face's `OS/2` table (`ySubscriptYSize`, `ySubscriptYOffset`, `ySuperscriptYSize`,
`ySuperscriptYOffset`), rounded to 1/1000 px; Ferrigura Sans sets it at 0.699 of the size,
0.14 em below or 0.479 em above the baseline. A face whose values are missing or outside 0.4 to 1 em
for the size and 0 to 1 em for the offset takes Mermaid 13's: the size divided by 1.2, 0.3 em down
and 0.4 em up. The line keeps its pitch. Underline and strike-through (`<u>`, `<s>` and their
aliases) are the run's `text-decoration`: they change no measure, and the viewer draws them from
the face's `post` and `OS/2` tables, which the embedded subsets keep. A formatted run falls back to
the other designs of its family and the fallback faces as every run does.

A code span is a run in the monospace family: the bundled Atkinson Hyperlegible Mono by default, or
the family registered under the alias `monospace`, and the text face when that alias is not
registered. Its weight and style follow the run. Its `tspan` names the family through the CSS
variable `--fg-code`, which the embedded output binds to the embedded mono subset only when a code
run exists, so a diagram with no code span declares nothing more. The space before a code span is
measured and drawn in the face of the text around it.

## Renderer roles

Global primary selection reaches the unified labels and titles and every custom renderer.
Unspecified per-type family defaults inherit that primary; explicit per-type family settings
remain strict registration requests. The diagram pages describe individual roles. These include
the sequence participant, message and note families. Per-node and per-edge
`font-family` declarations resolve before unified label measurement. Existing Markdown word
weight/style rules and text memo keys are preserved.

Code and monospace roles request the alias `monospace` unless a renderer exposes a configured code
family. Register that alias explicitly. Font size, requested weight and style continue to follow
the renderer's configuration and Markdown rules; registration metadata describes the actual
supplied design selected for them.

## Coverage and formats

The default Twemoji subset omits the zero-width joiner (U+200D), emoji variation selector
(U+FE0F), and combining keycap (U+20E3). A family such as 👨‍👩‍👧 can appear as separate people.
A keycap such as 1️⃣ can take more space on screen than the measured digit.

TrueType, CFF, and CFF2 outlines are subset while preserving default layout features, legacy
OpenType `kern` format 0, and color tables. Measurement uses the registered face's
advances and ink bounds. Register each variable font once per style. Ferrigura selects the requested
weight on the font’s weight axis, clamped to the supported range. The embedded face pins
that coordinate and keeps other axes such as optical size at their defaults.

Uncovered characters use the primary face's missing glyph (`.notdef`) for measurement. Embedded
SVG draws its outline and keeps its advance, including when the outline is blank. The original
label remains available to assistive technology through `aria-label`. Copying or searching the
visible SVG text uses a private-use display marker at that position. Name-only SVG preserves the
original characters as text and leaves drawing to the viewer, which may select its own fallback
with different metrics. A primary face remains in the embedded cascade for line metrics even if
every visible character uses an explicit fallback.

The CLI prints a warning to standard error for each uncovered character and primary family in the
diagram. Rust hosts can call `Renderer::render_with_warnings` to receive the SVG and the same
structured warnings in either font output mode. These warnings concern visible SVG text, including
generated labels, and exclude internal placeholders used during measurement.

### Checking known labels for missing glyphs

Call `FontRegistry::missing_glyphs` explicitly from Rust before rendering. Build a registry with the same files, names, fallback order, weight, and style as the renderer, then
resolve the family list used by each label and check its text:

```rust,no_run
use ferrigura::{FontRegistry, FontStyle, FontWeight};

fn check_label() -> Result<(), Box<dyn std::error::Error>> {
    let mut fonts = FontRegistry::new();
    fonts.register_file("Project Sans", "fonts/primary.ttf", FontWeight::Normal, FontStyle::Normal)?;
    fonts.register_file("Project Arrows", "fonts/arrows.ttf", FontWeight::Normal, FontStyle::Normal)?;
    fonts.set_fallbacks(["Project Arrows"]);
    let face = fonts.resolve("Project Sans", FontWeight::Normal, FontStyle::Normal)?;
    for missing in FontRegistry::missing_glyphs(&face, "A → 漢") {
        eprintln!("{missing}");
    }
    Ok(())
}
```

The result names each uncovered character once in text order and its primary family; control
characters are omitted. The host decides whether to display or log it. The registry in this example
is separate from the renderer, so keep their inputs in sync. Check the actual label text and each
font role, weight, and style the diagram uses: checking raw diagram source does not identify generated
labels or every resolved face. The method reports character coverage. Shaping and bidirectional
layout need separate validation. For defaults, use the renderer's warnings to check the resolved
faces, including the default fallback chain.

Invalid font data, including a missing or unreadable OpenType maximum profile table, returns a
typed text error at registration. Unsupported OpenType-SVG and legacy kerning formats also return
typed text errors. Local registration does not support WOFF/WOFF2 or system font discovery.

## Open font catalog

For sans-serif labels, Ferrigura Sans stands in for Mermaid's
Trebuchet MS, Verdana, Arial stack. For code, register a fixed-width family such as Atkinson
Hyperlegible Mono under the alias `monospace`.

Register the TTF files with the renderer. To use the same designs on a web page, load the paired
WOFF2 files with CSS `@font-face`. The table lists the available CSS weights for each style.
Family names link to the upstream sources. For Source Code Pro, the two versions refer to
the upright and italic faces in that order. Resolve each manifest entry's `renderer.path` or
`web.path` against `https://assets.sebastian-software.com/ferrigura/`.

<!-- BEGIN font catalog -->

[Catalog manifest](https://assets.sebastian-software.com/ferrigura/catalogs/fonts/1.0.0/513c8bc9995a760fba60887aac1e8306dea1196ca356eec17aa85f08f0c02758.json)

| Family                                                                                                                                     | Version       | Upright  | Italic   | License                                           |
| ------------------------------------------------------------------------------------------------------------------------------------------ | ------------- | -------- | -------- | ------------------------------------------------- |
| [Lexica Ultralegible](https://github.com/jacobxperez/lexica-ultralegible/tree/198700e57554026460c7dfd547ac91d910b8b0f5)                    | 1.0.0         | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Atkinson Hyperlegible Mono](https://github.com/googlefonts/atkinson-hyperlegible-next-mono/tree/154d50362016cc3e873eb21d242cd0772384c8f9) | 2.001         | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Noto Sans Math](https://github.com/notofonts/math/tree/00e9941d95b2a355399a66f3990ffde6e4985676)                                          | 3.000         | 400      | —        | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Noto Sans Symbols 2](https://github.com/notofonts/symbols/tree/25b00f0d3f40873a005287514ba2a48558655314)                                  | 2.008         | 400      | —        | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Inter](https://github.com/rsms/inter/tree/e3a3d4c57d5ecc01453a575621882a384c1995a3)                                                       | 4.1           | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Open Sans](https://github.com/googlefonts/opensans/tree/6cbc400d4855abee59d85c4ed871d510399bce7b)                                         | 3.003         | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Lato](https://github.com/google/fonts/tree/97b86ff6f36da243cc5de16185f9e82eebec2970)                                                      | 2.015         | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Source Sans 3](https://github.com/adobe-fonts/source-sans/tree/87b37a2daaed80fcb8e8ccb0085c4d72ddade12e)                                  | 3.052         | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Noto Sans](https://github.com/notofonts/noto-fonts/tree/ffebf8c1ee449e544955a7e813c54f9b73848eac)                                         | 2.008         | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono/tree/cd5227bd1f61dff3bbd6c814ceaf7ffd95e947d9)                                 | 2.304         | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |
| [Source Code Pro](https://github.com/adobe-fonts/source-code-pro/tree/803b7e23ec97ae58b6232ea76519a76d428ba268)                            | 2.042 / 1.062 | 400, 700 | 400, 700 | [OFL-1.1](https://spdx.org/licenses/OFL-1.1.html) |

<!-- END font catalog -->

The [CLI's `fonts fetch` command](../crates/ferrigura-cli/README.md#custom-fonts) writes a verified
local lock for `--font-lock`. In Node, use [`resolveCatalogFonts`](../node/ferrigura/README.md#resolve-catalog-fonts).
Both use a pinned catalog, so the families available depend on the installed version.
Rendering with explicit fonts or a lockfile bypasses the default download.
