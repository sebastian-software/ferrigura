# Ferrigura Sans

Ferrigura Sans is an upright variable typeface derived from [Lexica Ultralegible](https://github.com/jacobxperez/lexica-ultralegible/tree/198700e57554026460c7dfd547ac91d910b8b0f5). Its weight axis runs from 400 to 700. The archive contains two variable fonts (TTF and WOFF2) and five static TTFs (400, 500, 575, 600 and 700). Install either the variable TTF or the static faces to avoid duplicate styles.

## Web use

```css
@font-face {
  font-family: "Ferrigura Sans";
  src: url("./FerriguraSans-Variable.woff2") format("woff2");
  font-style: normal;
  font-weight: 400 700;
}

.diagram {
  font-family: "Ferrigura Sans", sans-serif;
  font-weight: 400;
  font-synthesis: none;
}

.diagram .heading {
  font-weight: 575;
}

.diagram .value {
  font-variant-numeric: tabular-nums;
}
```

## Use with Ferrigura

Ferrigura measures variable fonts at the default location, weight 400 in this family. Register the static TTFs so the renderer and the SVG viewer use the same outlines and advances. With the CLI on your path, run this from the extracted archive directory:

```sh
printf 'classDiagram\nclass PDFExport {\n  +export()\n}\n' | ferrigura \
  --font 'Ferrigura Sans=FerriguraSans-Regular.ttf' \
  --font-face 'Ferrigura Sans:600:normal=FerriguraSans-SemiBold.ttf' \
  --font-face 'Ferrigura Sans:700:normal=FerriguraSans-Bold.ttf' > example.svg
```

Explicit fonts replace Ferrigura's default font set for the render. Register additional faces for code, symbols or characters outside this family. Ferrigura Sans has no italic axis.

## Build and check

Run these commands from the ferrigura repository root with Python 3.12 and [uv](https://docs.astral.sh/uv/). The build downloads the two FontForge sources from the pinned Lexica revision. It checks their SHA-256 digests as well as those of the local Lexica TrueType files and license. Subsequent runs reuse the verified sources.

```sh
cd tools/lexica-variable
uv run --no-project --with-requirements requirements.txt build.py
uv run --no-project --with-requirements requirements.txt check.py
```

The masters share the 634 code points of Lexica Regular. The build aligns contours, splits curves where the two designs need matching points, and converts both designs to quadratic outlines together. It supplies missing Greek accents and composites in Bold and redraws letters that lacked a distinct heavy form, including capital Phi.

The check measures the signed area of each letter along the weight axis. It checks coverage, tabular digits, kerning, ligatures and advances in both variable formats and their static counterparts. It writes the font files, this guide and the license to `build/FerriguraSans.zip`. The build does not publish fonts or change the default font bundle.

## License

Copyright 2020 Braille Institute of America, Inc.

Lexica Ultralegible is Jacob Perez's adaptation of Atkinson Hyperlegible. Ferrigura Sans adapts the upright Lexica designs for interpolation. The fonts are distributed under the SIL Open Font License 1.1. The archive includes `OFL.txt`. The source repository carries the same notice in `crates/ferrigura-text/tests/fixtures/defaults/fonts/OFL-Lexica.txt`.
