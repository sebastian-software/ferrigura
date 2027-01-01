# ferrigura-text

`ferrigura-text` measures text with local fonts, wraps lines the way Mermaid wraps its labels, and embeds subsets of the fonts in the SVG, so that a viewer draws the text that was measured. The crate ships without font data. The separate default package provides Ferrigura Sans, Atkinson Hyperlegible Mono, and the symbol and emoji faces.

This [Ferrigura](https://github.com/sebastian-software/ferrigura) implementation crate exposes an experimental API. The [`ferrigura` facade](https://crates.io/crates/ferrigura) provides the [supported Rust API](https://github.com/sebastian-software/ferrigura/blob/main/docs/decisions/0022-stable-public-api.md).

## Registering local fonts

`FontRegistry` starts empty. Register explicit local TTF or OTF bytes or files, then resolve a CSS
family list. The returned `Arc<Face>` owns its font bytes and fallback faces; it stays usable after
the registry is dropped. The diagram renderer accepts the same inputs through `Renderer::builder`
and uses the verified defaults when the host supplies no fonts.

The crate makes no network requests. To use the defaults, pass a directory with the nine
verified TTF files to `defaults::load_directory` or set `FERRIGURA_FONT_DIR`. Alternatively,
populate the shared cache by rendering once with the CLI. Set `FERRIGURA_FONT_CACHE` to choose the cache directory. A host can also call
`defaults::ensure_with` with a callback that supplies the pinned JSON bytes on a cache miss.

```rust,no_run
use ferrigura_text::{FontRegistry, FontStyle, FontWeight, Run, embed_runs, measure};

let mut fonts = FontRegistry::new();
fonts.register_file("My Font", "fonts/MyFont-Regular.ttf", FontWeight::Normal, FontStyle::Normal)?;
fonts.register_file("My Symbols", "fonts/Symbols.ttf", FontWeight::Normal, FontStyle::Normal)?;
fonts.set_fallbacks(["My Symbols"]);
let face = fonts.resolve("'My Font', sans-serif", FontWeight::Number(450), FontStyle::Normal)?;
let width = measure(&face, "Hello →", 16.0)?;
let embedded = embed_runs(&[Run { text: "Hello →", face: &face }])?;
for warning in FontRegistry::missing_glyphs(&face, "Hello →") {
    eprintln!("{warning}");
}
# Ok::<(), ferrigura_text::TextError>(())
```

Family matching ignores ASCII case. The first registered name wins; the family's other designs
(nearest weight, then the same style, then the lighter weight), other registered names in the
list, then `set_fallbacks`, supply per-character fallback. Generic names have no implicit meaning:
register `sans-serif` explicitly if that is the name callers request. An unresolved primary list
fails even when the fallback chain contains a font. Weights use the nearest registered design in
the requested style, with equal distances choosing the lighter weight; missing italic uses the
upright design. No synthetic weight or slant is applied.

An uncovered character is measured with the primary face's missing glyph. `missing_glyphs`
returns one diagnostic per character with its Unicode value and family name. Ferrigura's diagram
renderer draws that glyph in embedded SVG and exposes the original label to assistive technology.
In name-only SVG the viewer may draw a system fallback with different metrics. Registration
rejects OpenType-SVG, invalid data, and legacy `kern` formats other than OpenType format 0. WOFF, WOFF2, system font
discovery, and downloads are not inputs. Subsets preserve OpenType layout, legacy kerning, and
color tables, and receive deterministic names derived from their bytes, weights, and styles.
TrueType, CFF, and CFF2 outlines are subset to the glyphs required by the text. An embedding rejects different font files with
the same family, weight, and style in one SVG, including handles retained across a registry
replacement. The old and new handles remain valid in separate renders.

The SVG embeds default Ferrigura Sans as one WOFF2 subset per style. Each subset is static
when the style only uses weight 400 and variable otherwise. The `subset_face` API returns
the original outline format.

A registered variable font covers its whole weight range with one registration per style. Embedded `@font-face` rules pin
the measured weight and keep other axes, including optical size, at their defaults. A supplied primary remains in the
embedded cascade for line metrics even when every visible character uses a fallback.

`Run` has independent text and face lifetimes (`Run<'text, 'face>`), and `Word<'face>` borrows its
face. Code with explicit lifetime annotations must supply both lifetimes for `Run` and one for
`Word`; normal struct literals infer them.

## License

The crate is MIT-licensed. The default font package includes licenses and attribution. The text and symbol faces use the SIL Open Font License 1.1. The Twemoji art uses Creative Commons Attribution 4.0. The Twemoji Mozilla code uses Apache-2.0.
