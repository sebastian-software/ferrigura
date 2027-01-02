# Open font catalog

The [font guide](../../docs/fonts.md#open-font-catalog) lists the families and available styles from `catalog.json`. The catalog includes six sans-serif families for diagram labels, three monospaced families for code, and two specialist families for math and symbols. Source Code Pro uses version 2.042 for upright faces and 1.062 for italics, as recorded in the individual paths. Each static renderer TTF and paired browser WOFF2 is pinned with its full SHA-256, byte length, upstream source and OFL 1.1 license. The Atkinson Mono TTFs match the bundled faces. Lexica is available separately. The Noto entries are complete upstream fonts, not the bundled cuts. Styles do not all cover the same characters. None of these families is a CJK coverage guarantee; hosts should check their own text and provide explicit fallbacks.

Paths in the catalog are relative to `https://assets.sebastian-software.com/ferrigura/`. The content hash is part of every file path, including the license. The catalog itself is written to `catalogs/fonts/1.0.0/<sha256>.json`. Earlier manifests remain available at their immutable paths. A consumer needs a reviewed catalog path and SHA-256; there is no mutable `latest` alias. Resolve a path against that origin, download the file in the host or build pipeline, and check its full SHA-256 and length before registering the local TTF with Ferrigura. A browser can load the paired WOFF2 through `@font-face`; Ferrigura itself does not fetch fonts.

## Default font bundle

The default bundle contains the renderer's nine TTF files, including its cuts for arrows, symbols, and emoji. Full upstream fonts can have different coverage and metrics. The bundle is a separate object from the catalog manifest and its TTF/WOFF2 pairs.

- The path under the public base is `fonts/defaults/1.2.0/92971842041a6eb33cb0ef8ad241f9ae0b81830c49dda8c4339aaeba3461d6ae.json`.
- Verify the length of 1,886,197 bytes and the SHA-256 in the filename before decoding the JSON.
- Schema version 1 stores `fonts` as an array of `{fileName, data}` entries in ASCII filename order. Each `data` value is the original TTF encoded as base64. The `notices` object maps `NOTICE.md` and the license paths under `fonts/` to their full text.

The two `FerriguraSans-*.ttf` files are variable fonts from the [pinned typeface source](https://github.com/swernerx/ferrigura-sans/tree/6adcc5c2cafec7f01106388839014fb221cf2bc3/fonts). To update them, copy the variable TTF files from a verified build, update the hashes in `ferrigura-text/src/defaults.rs` and pin a new bundle version, digest and length in the Rust, Node.js and catalog consumers. The variable files are for clients that can select variation coordinates.

Preparation reads the files from `crates/ferrigura-text/tests/fixtures/defaults`, normalizes notice line endings to LF, and writes compact UTF-8 JSON with a final LF. It checks the pinned length and digest before any upload. The same publication and verification commands cover both the catalog and this bundle. Keep the existing object available when publishing a new version.

## Checks and publication

```sh
python3 -m venv /tmp/ferrigura-font-catalog-venv
/tmp/ferrigura-font-catalog-venv/bin/python -m pip install -r tools/font-catalog/requirements.txt
export FONT_CATALOG_PYTHON=/tmp/ferrigura-font-catalog-venv/bin/python
node tools/font-catalog/docs.mjs --check
node --test tools/font-catalog/catalog.test.mjs
node tools/font-catalog/run.mjs prepare
node tools/port/fonts/catalog-browser.mjs
```

Preparation downloads pinned source files and release archives, validates archive hashes and sizes, extracts only the recorded entries with `unzip -p`, and writes `target/font-catalog` after checking every output hash and length. For entries with an `encoding` field, the pinned FontTools and Brotli versions compress the verified TTF into WOFF2. The other WOFF2s are upstream release files. Both paths check the output hash and length. The browser check requires the port harness dependencies and Chromium. It loads each TTF/WOFF2 pair from a separate local origin, compares sample measurements, and proves that a request without CORS is rejected. This local check does not establish deployed headers.

Run `node tools/font-catalog/docs.mjs` to refresh the guide after editing the manifest. The CLI and Node clients pin a published manifest independently. Update their hashes and the shared `node/ferrigura/test/fixtures/catalog-default.json` only after public verification succeeds.

A maintainer can manually run the Font catalog workflow with `publish` selected on main. It uses the shared organization `BUNNY_API_KEY` for read-only management lookup, checks that the named shared pull zone serves `assets.sebastian-software.com` from the named shared storage zone, and uses the returned storage password only within the process. It writes only under `ferrigura/` and does not configure or purge the zone. It reads before writing and refuses different bytes at an existing path; it reads every upload back and verifies every public object's bytes and MIME type. Downloaded TTFs may be served as `font/ttf` or `application/octet-stream`. Browser WOFF2s must also have wildcard CORS and one-year immutable caching. Host-fetched TTF, JSON and license responses need no browser CORS or cache promise. A failed lookup, upload or public check fails the workflow. Keep successful objects for old catalog versions. The workflow does not publish on a pull request.

The catalog does not instrument downloads. The separate app-tracking service has an opt-in verified-download API, but a catalog host or renderer does not report usage implicitly.
