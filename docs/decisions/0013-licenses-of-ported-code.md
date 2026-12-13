# 0013 Licenses of ported code

**Scope:** the licenses under which ferrigura's crates and npm packages are published, and how ported code, bundled dependencies and fonts are credited.

## Decision

ferrigura is MIT-licensed, as Mermaid is: it ports Mermaid, and Mermaid's copyright notice stays in `LICENSE` beside ferrigura's. Code ported from another source keeps that source's license:

| Crate                                | License                                                 | Ported or bundled from    |
| ------------------------------------ | ------------------------------------------------------- | ------------------------- |
| `ferrigura-elk`                      | EPL-2.0                                                 | ELK's Java sources        |
| `ferrigura-tala`                     | MPL-2.0 AND BSD-3-Clause AND MIT                        | D2 TALA Go sources        |
| `ferrigura-jsmath`                   | MIT AND Apache-2.0 WITH LLVM-exception AND BSD-3-Clause | llvm-libc and V8 (fdlibm) |
| `ferrigura-path`                     | MIT AND BSD-3-Clause                                    | Chromium and Skia         |
| `ferrigura-text`                     | MIT                                                     | —                         |
| `ferrigura-cose`, `ferrigura-render` | MIT                                                     | cose-bilkent, marked      |
| all others                           | MIT                                                     | Mermaid                   |

- The default font package is separate from the crates and npm binaries. It carries the font licenses and attribution for the OFL-1.1 faces and Twemoji (CC-BY-4.0 artwork and Apache-2.0 code).
- A crate that ports or bundles anything carries a `NOTICE.md` that names each part, where it lives in the crate, its source and version, and its license, with the license texts beside it (`LICENSE-*`).
- Code under a license that is not compatible with MIT for redistribution in one crate lives in a crate of its own under that license: ELK's EPL-2.0 is the case, and a port is a derivative work.
- The npm packages carry a distribution SPDX expression and a `NOTICE.md` with the workspace notices, the source revisions for the ELK and TALA ports, and the original license texts for the locked Cargo dependencies across the native target matrix. CI checks the dependency notices with cargo-about and checks the packed notices against the build.

## Why

Porting is copying in another language; the authors of the sources keep their rights, and their licenses say how to credit them. A crate per license keeps every crate's license expression exact, and lets users who avoid a license (EPL-2.0) see what depends on it.

## Consequences

- A change that ports new code updates the crate's `NOTICE.md` and, where the license differs, its `license` field. Changes to default faces update the license and attribution texts in the font package.
- Each published crate includes its `LICENSE` and any applicable `NOTICE.md` and `LICENSE-*` files ([0004](./0004-one-version-one-release.md)).

## Related

[0004](./0004-one-version-one-release.md), [0010](./0010-text-measurement-and-fonts.md), [0012](./0012-layout-engines-ported-exactly.md).
