# Changelog

## [0.19.0](https://github.com/sebastian-software/ferrigura/compare/v0.18.0...v0.19.0) (2027-01-02)


### Features

* draw embedded diagrams in flowcharts and state diagrams ([#662](https://github.com/sebastian-software/ferrigura/issues/662)) ([05fc672](https://github.com/sebastian-software/ferrigura/commit/05fc6720fdb58df8c7141f38a28a014befbf1fe3))
* draw JSON diagrams ([#663](https://github.com/sebastian-software/ferrigura/issues/663)) ([0a020d9](https://github.com/sebastian-software/ferrigura/commit/0a020d9dadaa1dc2bfea3a909daec9974f299d01))
* draw YAML diagrams ([#664](https://github.com/sebastian-software/ferrigura/issues/664)) ([6a71e94](https://github.com/sebastian-software/ferrigura/commit/6a71e9461faaecb887a35ff97b733da468900f2d))
* **render:** draw the nine bpmn shapes of a flowchart ([#649](https://github.com/sebastian-software/ferrigura/issues/649)) ([6efce90](https://github.com/sebastian-software/ferrigura/commit/6efce90f724c771d4ecfff14e6ac55a01a68a0df))
* **render:** merge alike edges in state, class and ER diagrams ([#660](https://github.com/sebastian-software/ferrigura/issues/660)) ([493eb10](https://github.com/sebastian-software/ferrigura/commit/493eb1059197f7eba0be31cc7dcf1e2ec1ab45a3))
* **render:** use Ferrigura Sans and refine diagram layout and colors ([#675](https://github.com/sebastian-software/ferrigura/issues/675)) ([c9c509a](https://github.com/sebastian-software/ferrigura/commit/c9c509a45a4555ecb33e4d6774068cb03aa26f1f))
* report what a diagram sets without an effect ([#652](https://github.com/sebastian-software/ferrigura/issues/652)) ([e553d1b](https://github.com/sebastian-software/ferrigura/commit/e553d1b8b113339ca197d180164f24f2fb2f7216))
* **text:** render variable font weights in Ferrigura ([#679](https://github.com/sebastian-software/ferrigura/issues/679)) ([2805df0](https://github.com/sebastian-software/ferrigura/commit/2805df0474646e2d03d9892fe55bb9429358f569))


### Bug Fixes

* close the keys a site secures to everything that reads a diagram's settings ([#655](https://github.com/sebastian-software/ferrigura/issues/655)) ([0b7a977](https://github.com/sebastian-software/ferrigura/commit/0b7a9775013ca89f82b0cb61f27f44a8979f657a))
* **deps:** update rust crates ([#629](https://github.com/sebastian-software/ferrigura/issues/629)) ([0d47f48](https://github.com/sebastian-software/ferrigura/commit/0d47f48e039d7a02468af33b9410b39574e85a7d))
* **render:** close the gap where merged edges turn apart after a short step ([#657](https://github.com/sebastian-software/ferrigura/issues/657)) ([611db9a](https://github.com/sebastian-software/ferrigura/commit/611db9ae1007683c69f89a6d4aeb2fc4e5e84033))
* **render:** draw a line that edges share under TALA once ([#668](https://github.com/sebastian-software/ferrigura/issues/668)) ([ab9eaab](https://github.com/sebastian-software/ferrigura/commit/ab9eaab5fed093a3334b0f36483a3c8ae4649655))
* **render:** draw a line that merged edges share once ([#659](https://github.com/sebastian-software/ferrigura/issues/659)) ([ab78c3f](https://github.com/sebastian-software/ferrigura/commit/ab78c3f4036346a3d247dcc5624406efe5627064))
* **render:** draw a state that a note names before any other statement ([#653](https://github.com/sebastian-software/ferrigura/issues/653)) ([959220a](https://github.com/sebastian-software/ferrigura/commit/959220ab76037d45ec07d14b88d67cee81015a0a))
* **render:** give the side tip of a decision to the merged branch that crosses no other ([#656](https://github.com/sebastian-software/ferrigura/issues/656)) ([ef23341](https://github.com/sebastian-software/ferrigura/commit/ef23341e3bfc4a420642601f439e54e43b41a1b6))
* **render:** keep the markers of class and ER relations clear of each other ([#658](https://github.com/sebastian-software/ferrigura/issues/658)) ([001243d](https://github.com/sebastian-software/ferrigura/commit/001243d48c520142254fc3c665c88396e60ffe41))
* **render:** let slanted shapes fill the box TALA gives them ([#661](https://github.com/sebastian-software/ferrigura/issues/661)) ([2662933](https://github.com/sebastian-software/ferrigura/commit/26629337f9541cefb9c4b2131aad015d6028379a))
* **render:** wrap long texts of a quadrant chart and keep them in view ([#650](https://github.com/sebastian-software/ferrigura/issues/650)) ([475e7a0](https://github.com/sebastian-software/ferrigura/commit/475e7a037d187207993f8e369198f74291d85ca2))
* **syntax:** read long runs in link texts in linear time ([#665](https://github.com/sebastian-software/ferrigura/issues/665)) ([821fa61](https://github.com/sebastian-software/ferrigura/commit/821fa6192b7fd104c73f744b2227cd07d519e5ca))

## [0.18.0](https://github.com/sebastian-software/ferrigura/compare/v0.17.1...v0.18.0) (2026-12-25)


### ⚠ BREAKING CHANGES

* the `experimental-tala` Cargo feature is gone. Enable `tala` instead.

### Features

* make TALA a layout engine on par with ELK ([#604](https://github.com/sebastian-software/ferrigura/issues/604)) ([d2112d9](https://github.com/sebastian-software/ferrigura/commit/d2112d9d2fc3572f664c9dcd7c93db430e85cb4f))
* read Mermaid 13's group titles, TALA pins, curves, ellipse and config keys ([#613](https://github.com/sebastian-software/ferrigura/issues/613)) ([390f324](https://github.com/sebastian-software/ferrigura/commit/390f324bb660a608a9c97fa30b8d68ee57ba10f3))
* **render:** lay out every flowchart shape with TALA ([#617](https://github.com/sebastian-software/ferrigura/issues/617)) ([4a45753](https://github.com/sebastian-software/ferrigura/commit/4a45753c319c347fd1345d6a72d2dfc6f22f9dfb))
* **render:** run the alike edges of a flowchart together ([#622](https://github.com/sebastian-software/ferrigura/issues/622)) ([7a1f629](https://github.com/sebastian-software/ferrigura/commit/7a1f6299bba97b69df2a256fc28a37f348c6e273))


### Bug Fixes

* **deps:** update rust crate mimalloc to v3 ([#631](https://github.com/sebastian-software/ferrigura/issues/631)) ([b6a3fab](https://github.com/sebastian-software/ferrigura/commit/b6a3fabb91f6502165c3ad34cfdfdcccab28ab80))
* **deps:** update rust napi to v3.18.0 ([#630](https://github.com/sebastian-software/ferrigura/issues/630)) ([f144a20](https://github.com/sebastian-software/ferrigura/commit/f144a206e45e2848ecd5353cb132511982342825))
* **layout:** draw a document's `layout: tala` with TALA ([#615](https://github.com/sebastian-software/ferrigura/issues/615)) ([823172f](https://github.com/sebastian-software/ferrigura/commit/823172f7e0832475fc2ce9921d611705485b70c8))
* **render:** keep a hub's label whole when its node grows for its edges ([#618](https://github.com/sebastian-software/ferrigura/issues/618)) ([1a0ecca](https://github.com/sebastian-software/ferrigura/commit/1a0ecca11aac3e9b0b89cfd2cceda1573623c0b4))
* **render:** read decorations, chart labels and code spans as Mermaid 13 does ([#614](https://github.com/sebastian-software/ferrigura/issues/614)) ([3114600](https://github.com/sebastian-software/ferrigura/commit/31146009bd4af89159734d9699b13d1cc6ee86ee))
* **render:** read label text as Mermaid 13 does ([#610](https://github.com/sebastian-software/ferrigura/issues/610)) ([d87c25f](https://github.com/sebastian-software/ferrigura/commit/d87c25fb61437c8b1d90a7886aa4d40be734f7e5))
* **render:** route edges between two rows of twins to the right places ([#635](https://github.com/sebastian-software/ferrigura/issues/635)) ([a54f95e](https://github.com/sebastian-software/ferrigura/commit/a54f95e7dacabcebc92a7a69e2e259be9b87a056))
* **syntax:** accept any blank after the task id of a gantt click ([#634](https://github.com/sebastian-software/ferrigura/issues/634)) ([9168ddf](https://github.com/sebastian-software/ferrigura/commit/9168ddffc14974b01a05c3a362259ebd489bf26f))
* **syntax:** read diagram text as Mermaid 13 does ([#606](https://github.com/sebastian-software/ferrigura/issues/606)) ([b1e49e8](https://github.com/sebastian-software/ferrigura/commit/b1e49e8b63a780cf5a6472d0c5887010d856d9d7))


### Performance Improvements

* render the fixture corpus 44% faster with identical SVGs ([#632](https://github.com/sebastian-software/ferrigura/issues/632)) ([f214a7d](https://github.com/sebastian-software/ferrigura/commit/f214a7dd40c2dd63631f61d745ed9f002b3b1979))


### Reverts

* docs(homepage): lead with the product's own drawing and the install ([#605](https://github.com/sebastian-software/ferrigura/issues/605)) ([#611](https://github.com/sebastian-software/ferrigura/issues/611)) ([8ca5687](https://github.com/sebastian-software/ferrigura/commit/8ca5687ab47261e881f427da338134935f9dc504))

## [0.17.1](https://github.com/sebastian-software/ferrigura/compare/v0.17.0...v0.17.1) (2026-12-21)


### Bug Fixes

* **deps:** update rust crate libc to v0.2.192 ([#598](https://github.com/sebastian-software/ferrigura/issues/598)) ([abf3d34](https://github.com/sebastian-software/ferrigura/commit/abf3d34d5c3c18c0aad60fb39278ba167f352f97))
* **deps:** update rust crates and build tooling ([#602](https://github.com/sebastian-software/ferrigura/issues/602)) ([d499670](https://github.com/sebastian-software/ferrigura/commit/d499670ef58da59f042fffde3b027e1032c52311))

## [0.17.0](https://github.com/sebastian-software/ferrigura/compare/v0.16.1...v0.17.0) (2026-12-21)


### Features

* **render:** calmer default text, box sizes and edge routing ([#596](https://github.com/sebastian-software/ferrigura/issues/596)) ([c2ed222](https://github.com/sebastian-software/ferrigura/commit/c2ed222733517eecdc679a3c97471692ea71c2a1))

## [0.16.1](https://github.com/sebastian-software/ferrigura/compare/v0.16.0...v0.16.1) (2026-12-19)


### Bug Fixes

* **deps:** drop the unused indexmap dependency of ferrigura-syntax ([#592](https://github.com/sebastian-software/ferrigura/issues/592)) ([a032d65](https://github.com/sebastian-software/ferrigura/commit/a032d65435553b73079e01f59ee50bb18e90fd3b))

## [0.16.0](https://github.com/sebastian-software/ferrigura/compare/v0.15.0...v0.16.0) (2026-12-19)


### ⚠ BREAKING CHANGES

* Removed RenderOptions::compat from ferrigura, --compat from ferrigura-cli, and compat from @ferrigura/core render options.

### Features

* remove compat rendering mode ([#584](https://github.com/sebastian-software/ferrigura/issues/584)) ([23e5073](https://github.com/sebastian-software/ferrigura/commit/23e50730a06c0ebd893ee09a6b2c144ac87ef6c9))

## [0.15.0](https://github.com/sebastian-software/ferrigura/compare/v0.14.0...v0.15.0) (2026-12-19)


### Features

* **render:** compact process nodes and align frame legends ([#559](https://github.com/sebastian-software/ferrigura/issues/559)) ([1f61226](https://github.com/sebastian-software/ferrigura/commit/1f61226efbe9a4387d0af9e31b1bffc05c5702f1))


### Bug Fixes

* **deps:** update rust crate kurbo to v0.13.2 ([#558](https://github.com/sebastian-software/ferrigura/issues/558)) ([e0d0c4a](https://github.com/sebastian-software/ferrigura/commit/e0d0c4af3d4170df130ec344feff1c5ff03bf010))
* **render:** avoid panic on single-point natural curves ([#577](https://github.com/sebastian-software/ferrigura/issues/577)) ([8378822](https://github.com/sebastian-software/ferrigura/commit/83788226af0be03b226bdbfa3bbdf508e8cec0c9))

## [0.14.0](https://github.com/sebastian-software/ferrigura/compare/v0.13.0...v0.14.0) (2026-12-18)


### Features

* **flowchart:** choose TALA for shorter feedback loops and support both looks ([#524](https://github.com/sebastian-software/ferrigura/issues/524)) ([c900e7d](https://github.com/sebastian-software/ferrigura/commit/c900e7d4e8666e88691d8ed5cb8504e0c2fdc2e1))
* **mindmap:** taper main branches and render leaves as plain text ([#528](https://github.com/sebastian-software/ferrigura/issues/528)) ([6a9c11d](https://github.com/sebastian-software/ferrigura/commit/6a9c11d9c1e52e4ce1cb23d1d00c9f3d7e09473a))
* **render:** align class members and highlight entity keys ([#530](https://github.com/sebastian-software/ferrigura/issues/530)) ([b7c0fdb](https://github.com/sebastian-software/ferrigura/commit/b7c0fdb7d2105479ff706d6dbc43693edb0ccbbe))
* **render:** distinguish flowchart steps and sequence messages by role ([#529](https://github.com/sebastian-software/ferrigura/issues/529)) ([df2d693](https://github.com/sebastian-software/ferrigura/commit/df2d6939f6e29b7ad81c8c7c6a58978a26390c75))
* **render:** refine Gantt, XY, pie and quadrant charts ([#533](https://github.com/sebastian-software/ferrigura/issues/533)) ([9ccf021](https://github.com/sebastian-software/ferrigura/commit/9ccf02139feb96f3dcc73f6863fd9e905aec7f58))
* **render:** set group titles into borders and unify diagram notes ([#534](https://github.com/sebastian-software/ferrigura/issues/534)) ([5c0a7f9](https://github.com/sebastian-software/ferrigura/commit/5c0a7f9b7e8b8860f53a78858e265b796660c927))
* **render:** share a blue palette across the default diagram styles ([#531](https://github.com/sebastian-software/ferrigura/issues/531)) ([c531f39](https://github.com/sebastian-software/ferrigura/commit/c531f39c5a69b4916446bd99dca22d79418768ff))


### Bug Fixes

* **deps:** update rust crates ([#520](https://github.com/sebastian-software/ferrigura/issues/520)) ([81e9a7a](https://github.com/sebastian-software/ferrigura/commit/81e9a7a15803d41afde78b052e04f3d5db44c0d3))
* **flowchart:** keep the main path aligned through feedback loops ([#525](https://github.com/sebastian-software/ferrigura/issues/525)) ([ffee62c](https://github.com/sebastian-software/ferrigura/commit/ffee62cb742219d966bd2ea761aa8a9eae57501c))
* **flowchart:** route decision branches through diamond tips ([#527](https://github.com/sebastian-software/ferrigura/issues/527)) ([cf840bb](https://github.com/sebastian-software/ferrigura/commit/cf840bb30bb595668dbf9dcab1b501706e4a320c))
* **flowchart:** share one layer gap across both sides of edge labels ([#526](https://github.com/sebastian-software/ferrigura/issues/526)) ([761c4ab](https://github.com/sebastian-software/ferrigura/commit/761c4ab7f97ff8520fb5a10b793181399cf91936))
* **render:** align class markers and tighten default graph spacing ([#521](https://github.com/sebastian-software/ferrigura/issues/521)) ([a285b49](https://github.com/sebastian-software/ferrigura/commit/a285b4974aa0439f034962666ac1c10a2456fa23))
* **render:** shorten TALA connectors and align staggered rows ([#523](https://github.com/sebastian-software/ferrigura/issues/523)) ([d1f52b0](https://github.com/sebastian-software/ferrigura/commit/d1f52b042b259163347628470c2b307c5b468b0f))


### Performance Improvements

* cut render time across corpus and reduce TALA hotspot overhead ([#545](https://github.com/sebastian-software/ferrigura/issues/545)) ([3e7010d](https://github.com/sebastian-software/ferrigura/commit/3e7010d9fcfac41005a1720248a81a149f9a552a))
* **elk:** cut NetworkSimplex, monitor, import, and placement allocations ([#550](https://github.com/sebastian-software/ferrigura/issues/550)) ([0cb2bcd](https://github.com/sebastian-software/ferrigura/commit/0cb2bcdbb5ed6efdf716589fd7cba4605a035611))
* **model,ferrigura:** share default site config and views across cold renderers and avoid theme value clones ([#554](https://github.com/sebastian-software/ferrigura/issues/554)) ([5405602](https://github.com/sebastian-software/ferrigura/commit/5405602b960d5cb9c76c038c629d3f021327ecb6))
* **model,path,render:** speed up 3-decimal formatting, axis-aligned path length, and Gantt/SVG hot paths ([#553](https://github.com/sebastian-software/ferrigura/issues/553)) ([ae33984](https://github.com/sebastian-software/ferrigura/commit/ae3398407b347051518e6745f161feb4ab374e46))
* **render:** stream markers, accessibility, pie, and unified SVG assembly ([#549](https://github.com/sebastian-software/ferrigura/issues/549)) ([06eb206](https://github.com/sebastian-software/ferrigura/commit/06eb206194f8d27d834bd3cfa24a92264a4a6f03))
* speed up internal hashing, SVG escaping, path bounds, and font embedding ([#548](https://github.com/sebastian-software/ferrigura/issues/548)) ([897d793](https://github.com/sebastian-software/ferrigura/commit/897d793cb83a8ab7e16b91255dbdd8c6706a85db))
* **tala:** skip nested flavor spawns and prune overlap, obstruction, and symmetry hot loops ([#551](https://github.com/sebastian-software/ferrigura/issues/551)) ([747cf54](https://github.com/sebastian-software/ferrigura/commit/747cf54f9b7bb09fa897a83770271d1d00380dd0))
* **text,render:** share shape cache across renders, cut label work, and use ASCII bitmask subset keys ([#552](https://github.com/sebastian-software/ferrigura/issues/552)) ([15069d3](https://github.com/sebastian-software/ferrigura/commit/15069d35c4cf039a7e4d535a18607fbd56742a23))
* **text:** replace O(n) shape cache eviction scan with O(1) slab LRU and Arc&lt;str&gt; keys ([#555](https://github.com/sebastian-software/ferrigura/issues/555)) ([8267769](https://github.com/sebastian-software/ferrigura/commit/826776982ed587295d42d086c7096e3a0dacd5b0))

## [0.13.0](https://github.com/sebastian-software/ferrigura/compare/v0.12.1...v0.13.0) (2026-12-14)


### ⚠ BREAKING CHANGES

* **api:** TextError::Shape carries a String. Match Error with a fallback arm. Hidden harness functions now live under ferrigura::probes.

### Features

* **api:** stabilize public error types and check Rust and TypeScript consumers ([#514](https://github.com/sebastian-software/ferrigura/issues/514)) ([04ce34d](https://github.com/sebastian-software/ferrigura/commit/04ce34d211a37a7c1a68aa67ad6e3da12b25582f)), closes [#438](https://github.com/sebastian-software/ferrigura/issues/438) [#26](https://github.com/sebastian-software/ferrigura/issues/26)
* **fonts:** report missing glyphs and subset OpenType outlines ([#516](https://github.com/sebastian-software/ferrigura/issues/516)) ([cdaf9d5](https://github.com/sebastian-software/ferrigura/commit/cdaf9d57b8084b3de35644d7d05c4ba723d10373)), closes [#45](https://github.com/sebastian-software/ferrigura/issues/45) [#52](https://github.com/sebastian-software/ferrigura/issues/52) [#53](https://github.com/sebastian-software/ferrigura/issues/53)


### Performance Improvements

* **fonts:** keep more font subsets within the renderer cache budget ([#518](https://github.com/sebastian-software/ferrigura/issues/518)) ([24b3948](https://github.com/sebastian-software/ferrigura/commit/24b39485a421950dbb22e290bffd502aaa3efb79))

## [0.12.1](https://github.com/sebastian-software/ferrigura/compare/v0.12.0...v0.12.1) (2026-12-13)

### Packaging

* Publish the 0.12.0 changes from an approved release tag for both crates.io and npm ([#465](https://github.com/sebastian-software/ferrigura/pull/465)). Rendering and APIs are unchanged from 0.12.0.
* Upgrading from 0.11.0? See the [0.12.0 migration notes](https://github.com/sebastian-software/ferrigura/releases/tag/v0.12.0) for the new Rust font requirements and `RenderOptions` fields.

## [0.12.0](https://github.com/sebastian-software/ferrigura/compare/v0.11.0...v0.12.0) (2026-12-13)


### ⚠ BREAKING CHANGES

* **fonts:** Rust callers using defaults need a local font directory or a populated cache. RenderOptions literals must include the new fields or use Default.

### Features

* **fonts:** load verified defaults on demand and support external SVG fonts ([#478](https://github.com/sebastian-software/ferrigura/issues/478)) ([8c92258](https://github.com/sebastian-software/ferrigura/commit/8c92258ce0e49e0ca67908e2712b913fbe4eed71))
* **fonts:** offer six additional catalog families in the CLI and Node.js ([#476](https://github.com/sebastian-software/ferrigura/issues/476)) ([778289f](https://github.com/sebastian-software/ferrigura/commit/778289fcecdf01b957e8c05318dd5442ab16c931))
* **theme:** support a shared accent color for diagram roles ([#508](https://github.com/sebastian-software/ferrigura/issues/508)) ([b207baa](https://github.com/sebastian-software/ferrigura/commit/b207baa8b589a2b8c82bf3b8e08ee312feb944ec)), closes [#278](https://github.com/sebastian-software/ferrigura/issues/278)


### Bug Fixes

* align parsing and layout with Mermaid 12.4.1 ([#473](https://github.com/sebastian-software/ferrigura/issues/473)) ([5edcca6](https://github.com/sebastian-software/ferrigura/commit/5edcca6e00e84da05197e84c1589ae7c8031a91a))
* bound container traversal and Markdown link scanning ([#470](https://github.com/sebastian-software/ferrigura/issues/470)) ([e6938d4](https://github.com/sebastian-software/ferrigura/commit/e6938d46d97c19af4644aa72eecac1a294b1c377))
* **class:** sanitize labels with the effective host and diagram settings ([#500](https://github.com/sebastian-software/ferrigura/issues/500)) ([afb6c5a](https://github.com/sebastian-software/ferrigura/commit/afb6c5ad5100615c6e479d7c7d83bd03bddf7aba)), closes [#30](https://github.com/sebastian-software/ferrigura/issues/30)
* **config:** honor locked theme settings and report YAML error positions ([#484](https://github.com/sebastian-software/ferrigura/issues/484)) ([8ac7342](https://github.com/sebastian-software/ferrigura/commit/8ac7342f27cd0bbc9fbddb46e12316cbe51d74e8)), closes [#427](https://github.com/sebastian-software/ferrigura/issues/427) [#429](https://github.com/sebastian-software/ferrigura/issues/429)
* **config:** honor XY chart site options and expose Boolean warnings ([#494](https://github.com/sebastian-software/ferrigura/issues/494)) ([524a34c](https://github.com/sebastian-software/ferrigura/commit/524a34cde59f9fbd7b068e97d3b48cf548a60dfc)), closes [#428](https://github.com/sebastian-software/ferrigura/issues/428) [#445](https://github.com/sebastian-software/ferrigura/issues/445)
* **deps:** update rust crate harfrust to v0.16.2 ([#102](https://github.com/sebastian-software/ferrigura/issues/102)) ([a7cc895](https://github.com/sebastian-software/ferrigura/commit/a7cc895a84037eed79e4a5f1bbcc3fca2dd4cf64))
* **deps:** update Rust crate indexmap to v2.15.0 ([#498](https://github.com/sebastian-software/ferrigura/issues/498)) ([da74ab1](https://github.com/sebastian-software/ferrigura/commit/da74ab17a01fa9b8043d99c0030af5d45d3712ce))
* **deps:** update rust crates ([#411](https://github.com/sebastian-software/ferrigura/issues/411)) ([523c4cf](https://github.com/sebastian-software/ferrigura/commit/523c4cfe81b1b577ab744ed9260bcd02d6634ddb))
* **deps:** update rust napi to v3.17.0 ([#413](https://github.com/sebastian-software/ferrigura/issues/413)) ([ae7e961](https://github.com/sebastian-software/ferrigura/commit/ae7e9617ae79f42694706663e03df380622f8eba))
* **fonts:** validate font inputs and catch panics at the Node boundary ([#482](https://github.com/sebastian-software/ferrigura/issues/482)) ([d4afefd](https://github.com/sebastian-software/ferrigura/commit/d4afefd5e54055758f89942b1a7099f97c6b9704))
* **gantt:** handle Unicode section names and strengthen regression checks ([#467](https://github.com/sebastian-software/ferrigura/issues/467)) ([4bbc769](https://github.com/sebastian-software/ferrigura/commit/4bbc769119f60e08f02221ed7f909d2cb83e01df))
* **gantt:** match legacy dates and verify documented diagram limits ([#503](https://github.com/sebastian-software/ferrigura/issues/503)) ([b9c45f7](https://github.com/sebastian-software/ferrigura/commit/b9c45f75964d5c9b2e0d060f70ca7e817c77ce4a))
* handle extreme layout sizes, CLI failures and text errors ([#472](https://github.com/sebastian-software/ferrigura/issues/472)) ([a270b25](https://github.com/sebastian-software/ferrigura/commit/a270b258643bc0ec7859cadcac9d1ee6c627c0ce))
* honor the mindmap engine and report unsupported headers accurately ([#474](https://github.com/sebastian-software/ferrigura/issues/474)) ([1c685d8](https://github.com/sebastian-software/ferrigura/commit/1c685d8d9c445c6158f5e4061e590e69243834fa))
* keep empty Gantt charts and sequence blocks free of NaN coordinates ([#469](https://github.com/sebastian-software/ferrigura/issues/469)) ([bac64a0](https://github.com/sebastian-software/ferrigura/commit/bac64a009cb84e47665b2a4b4c2600706333b5cc))
* **labels:** split HTML blocks at line breaks before wrapping ([#496](https://github.com/sebastian-software/ferrigura/issues/496)) ([1e58fb9](https://github.com/sebastian-software/ferrigura/commit/1e58fb933f13a8a80ab7b91d9fbc918a4ae5ca78))
* **layout:** apply documented fallbacks for unsupported ELK options ([#495](https://github.com/sebastian-software/ferrigura/issues/495)) ([96a0bec](https://github.com/sebastian-software/ferrigura/commit/96a0bec993ae0527235bbabfe8fbe878524b2b53)), closes [#426](https://github.com/sebastian-software/ferrigura/issues/426) [#451](https://github.com/sebastian-software/ferrigura/issues/451)
* **layout:** bound placement work on large layered graphs ([#507](https://github.com/sebastian-software/ferrigura/issues/507)) ([3c9a4d4](https://github.com/sebastian-software/ferrigura/commit/3c9a4d4dc28a226e885886a8e1d12ba182709886)), closes [#424](https://github.com/sebastian-software/ferrigura/issues/424)
* **layout:** resolve nested flowchart defaults and measure styled ER text ([#483](https://github.com/sebastian-software/ferrigura/issues/483)) ([ac58c25](https://github.com/sebastian-software/ferrigura/commit/ac58c2519279576962f9706e54583300bcca16a3))
* **parser:** report original entity positions in eight diagram types ([#492](https://github.com/sebastian-software/ferrigura/issues/492)) ([b8013cc](https://github.com/sebastian-software/ferrigura/commit/b8013cce533378aa1db6b9aa3db0f2ef634378c8)), closes [#443](https://github.com/sebastian-software/ferrigura/issues/443)
* **state:** keep composite titles visible over class fills ([#489](https://github.com/sebastian-software/ferrigura/issues/489)) ([25c1a45](https://github.com/sebastian-software/ferrigura/commit/25c1a459785e897211b6025f5aadc2f61e453d2e)), closes [#279](https://github.com/sebastian-software/ferrigura/issues/279) [#280](https://github.com/sebastian-software/ferrigura/issues/280)
* **svg:** distinguish render options in generated IDs ([#485](https://github.com/sebastian-software/ferrigura/issues/485)) ([c06f121](https://github.com/sebastian-software/ferrigura/commit/c06f12136b7e22eaab2f94c0c41ad9e4ef62f444))
* **svg:** scope font variables and omit unused sequence icons ([#481](https://github.com/sebastian-software/ferrigura/issues/481)) ([651ab76](https://github.com/sebastian-software/ferrigura/commit/651ab7648d6cacc9e0344b80191653b6024ba75d))
* **tala:** exclude test data from the crate and reuse Rust builds in CI ([#480](https://github.com/sebastian-software/ferrigura/issues/480)) ([dc173cd](https://github.com/sebastian-software/ferrigura/commit/dc173cd4d11b5ef6133dd736547db02e2bc6d3c8))
* **tala:** render cyclic shapes and chains beyond 32 nodes ([#509](https://github.com/sebastian-software/ferrigura/issues/509)) ([c8457d3](https://github.com/sebastian-software/ferrigura/commit/c8457d30d4225967ae3f51907fc3873398ed3b29)), closes [#425](https://github.com/sebastian-software/ferrigura/issues/425)


### Performance Improvements

* **tala:** optimize the layout engine for speed in release builds ([#501](https://github.com/sebastian-software/ferrigura/issues/501)) ([2605926](https://github.com/sebastian-software/ferrigura/commit/2605926c57239272f938fbd762f2cfbb29f10eb4)), closes [#453](https://github.com/sebastian-software/ferrigura/issues/453)
* **text:** avoid repeated suffix shaping and skip Markdown setup for plain labels ([#493](https://github.com/sebastian-software/ferrigura/issues/493)) ([92887de](https://github.com/sebastian-software/ferrigura/commit/92887de0462814901e4926aa44ca08185eb501a2)), closes [#447](https://github.com/sebastian-software/ferrigura/issues/447) [#448](https://github.com/sebastian-software/ferrigura/issues/448)

## [0.11.0](https://github.com/sebastian-software/ferrigura/compare/v0.10.0...v0.11.0) (2026-11-29)


### ⚠ BREAKING CHANGES

* every diagram type draws in ferrigura's own look by default, colors included. `RenderOptions.design`, `design: true` and `--design` are removed. `compat: true` keeps Mermaid's geometry and look.

### Features

* render flowcharts with native TALA in the CLI and npm package using `--layout-engine tala` or `layoutEngine: 'tala'`. In Rust, enable the `tala` feature ([#403](https://github.com/sebastian-software/ferrigura/pull/403)) ([7b037db](https://github.com/sebastian-software/ferrigura/commit/7b037db0da669e6277a491a12446f32853ec11db))
* draw every diagram in ferrigura's own look by default ([#302](https://github.com/sebastian-software/ferrigura/issues/302)) ([393b2f5](https://github.com/sebastian-software/ferrigura/commit/393b2f5af69765a199278d74cf4afff8482d552c)), closes [#297](https://github.com/sebastian-software/ferrigura/issues/297) [#298](https://github.com/sebastian-software/ferrigura/issues/298) [#299](https://github.com/sebastian-software/ferrigura/issues/299) [#300](https://github.com/sebastian-software/ferrigura/issues/300) [#301](https://github.com/sebastian-software/ferrigura/issues/301) [#270](https://github.com/sebastian-software/ferrigura/issues/270) [#269](https://github.com/sebastian-software/ferrigura/issues/269) [#271](https://github.com/sebastian-software/ferrigura/issues/271) [#272](https://github.com/sebastian-software/ferrigura/issues/272) [#273](https://github.com/sebastian-software/ferrigura/issues/273) [#274](https://github.com/sebastian-software/ferrigura/issues/274) [#275](https://github.com/sebastian-software/ferrigura/issues/275) [#276](https://github.com/sebastian-software/ferrigura/issues/276) [#277](https://github.com/sebastian-software/ferrigura/issues/277)

## [0.10.0](https://github.com/sebastian-software/ferrigura/compare/v0.9.0...v0.10.0) (2026-11-27)


### ⚠ BREAKING CHANGES

* ferrigura no longer draws requirement, block, use case, agentflow, swimlane, tree view, ishikawa, treemap, Git graph, C4, architecture, sankey, venn, radar, packet, cynefin, event modeling, railroad, wardley, timeline, user journey, kanban and info diagrams. A text of one of these types gives `Error::Unsupported`. The constructors of these types in `diagrams`, the addon features of the same names, and the hidden `RenderOptions` fields `git_graph_seed` and `random_seed` are removed.

### Features

* center a node over its fan and keep a chain straight in the design mode ([#263](https://github.com/sebastian-software/ferrigura/issues/263)) ([00fbdad](https://github.com/sebastian-software/ferrigura/commit/00fbdadc389bd55ad5c78a9ba8206e30201abe91))
* draw a flat decision and take its side branches out of its side tips in the design mode ([#234](https://github.com/sebastian-software/ferrigura/issues/234)) ([7542a1b](https://github.com/sebastian-software/ferrigura/commit/7542a1bae42fbad46b0e912188db3662fcd09f9a))
* draw class diagrams in the design mode ([#257](https://github.com/sebastian-software/ferrigura/issues/257)) ([9db42f2](https://github.com/sebastian-software/ferrigura/commit/9db42f2ecddc36d5b7f4f780b078c41bbc76d7fd))
* draw self-loops beside their node in the design mode ([#258](https://github.com/sebastian-software/ferrigura/issues/258)) ([7abd935](https://github.com/sebastian-software/ferrigura/commit/7abd93518816877d974b01d1583db5ecac689b35))
* draw state diagrams in the design mode ([#236](https://github.com/sebastian-software/ferrigura/issues/236)) ([210986c](https://github.com/sebastian-software/ferrigura/commit/210986cac14507dd343179dc1dca09ecb4f4e41b))
* draw ten diagram types and remove the others ([#282](https://github.com/sebastian-software/ferrigura/issues/282)) ([f0c87da](https://github.com/sebastian-software/ferrigura/commit/f0c87da37b0bbd489515d9371393ad507d8575a5))
* keep a word whole in a label in the design mode ([#259](https://github.com/sebastian-software/ferrigura/issues/259)) ([e238f45](https://github.com/sebastian-software/ferrigura/commit/e238f45062928842638a96f19d84315f35c56546))


### Bug Fixes

* **cli,node:** harden font/file loading and remove duplicate reads, copies, and config coercions ([#288](https://github.com/sebastian-software/ferrigura/issues/288)) ([e732b01](https://github.com/sebastian-software/ferrigura/commit/e732b01347846e399695bcf2634fd093b38898e1))
* **deps:** update rust crate napi-build to v2.7.0 ([e4f309d](https://github.com/sebastian-software/ferrigura/commit/e4f309d7413217971d674871ea45a1b4454d6c48))
* **deps:** update rust crate sha2 to v0.11.2 ([#265](https://github.com/sebastian-software/ferrigura/issues/265)) ([3438cb8](https://github.com/sebastian-software/ferrigura/commit/3438cb84084e37a25c77dd896bde2ee6574c9b7a))
* **deps:** update rust crates ([#289](https://github.com/sebastian-software/ferrigura/issues/289)) ([43939a4](https://github.com/sebastian-software/ferrigura/commit/43939a4bd41fa950efb2b2f376a45fc3ffbfc92d))
* **deps:** update rust napi to v3.16.3 ([3991e23](https://github.com/sebastian-software/ferrigura/commit/3991e2390928088b4b5b2e3be597d249e791e75b))
* **model,syntax,render,elk,cose:** eliminate infinite loops, ReDoS, OOMs, and edge-case panics ([#293](https://github.com/sebastian-software/ferrigura/issues/293)) ([c351677](https://github.com/sebastian-software/ferrigura/commit/c3516773bd011a890eb3f3556f8406d6dd4ac05c))
* **pie:** emit valid 7-parameter SVG arc commands for full-circle slices ([#264](https://github.com/sebastian-software/ferrigura/issues/264)) ([6d3aa08](https://github.com/sebastian-software/ferrigura/commit/6d3aa0884f40959c069f6220f356bdd4456a89b9)), closes [#245](https://github.com/sebastian-software/ferrigura/issues/245)
* **render:** escape user-controlled CSS and IDs in &lt;style&gt; blocks and prevent unscoped classDef injection ([#290](https://github.com/sebastian-software/ferrigura/issues/290)) ([c0e175e](https://github.com/sebastian-software/ferrigura/commit/c0e175e2982d90468ec9495cdd1c7a2e13818062))
* **render:** sanitize link and image URLs according to securityLevel ([#266](https://github.com/sebastian-software/ferrigura/issues/266)) ([b82dbbc](https://github.com/sebastian-software/ferrigura/commit/b82dbbcf6f4edf6f5829e582f5ad6eab351c957c))
* **syntax,model,elk,render:** guard unbounded recursion and convert ELK DFS passes to iterative stacks ([#292](https://github.com/sebastian-software/ferrigura/issues/292)) ([ae0c000](https://github.com/sebastian-software/ferrigura/commit/ae0c0005ba2986fc9a58f0d26330b1548a8b4877))
* **syntax:** bound YAML alias expansion and eliminate cyclic anchor leak ([#262](https://github.com/sebastian-software/ferrigura/issues/262)) ([3d0217b](https://github.com/sebastian-software/ferrigura/commit/3d0217b3fc3877e96ed3cd33f21668bf82e32527))
* **xychart:** remove duplicate embedded [@font-face](https://github.com/font-face) rules ([#261](https://github.com/sebastian-software/ferrigura/issues/261)) ([a148288](https://github.com/sebastian-software/ferrigura/commit/a148288269390c099ebdd3eba5fc9f4d3e8402fd))


### Performance Improvements

* **cose:** eliminate hot-loop allocations and precompute cooling exponent in classic CoSE ([#294](https://github.com/sebastian-software/ferrigura/issues/294)) ([cc08ca7](https://github.com/sebastian-software/ferrigura/commit/cc08ca7d095d479d40eb014fee79611a7aff65ee)), closes [#255](https://github.com/sebastian-software/ferrigura/issues/255)
* **elk:** eliminate hot-sweep allocations, LNode bloat, and NetworkSimplex O(N²) overhead ([#286](https://github.com/sebastian-software/ferrigura/issues/286)) ([d6bd856](https://github.com/sebastian-software/ferrigura/commit/d6bd85617558894bbec5926904f9ce8ce96b77aa)), closes [#249](https://github.com/sebastian-software/ferrigura/issues/249)
* **jsmath,path:** add bit-exact math fast paths and zero-allocation path bounding boxes ([#284](https://github.com/sebastian-software/ferrigura/issues/284)) ([674213f](https://github.com/sebastian-software/ferrigura/commit/674213f3dc7e946c3af10a23b85f43da5138a73d)), closes [#253](https://github.com/sebastian-software/ferrigura/issues/253)
* **model,ferrigura:** cache resolved views, theme tokens, and directive configs across renders ([#287](https://github.com/sebastian-software/ferrigura/issues/287)) ([70fbb4d](https://github.com/sebastian-software/ferrigura/commit/70fbb4d498555a88ce8d125632d14fa485bbea67)), closes [#188](https://github.com/sebastian-software/ferrigura/issues/188)
* **render,syntax:** eliminate remaining O(N²) hotspots and redundant full-document copies ([#296](https://github.com/sebastian-software/ferrigura/issues/296)) ([2bcb47d](https://github.com/sebastian-software/ferrigura/commit/2bcb47d31fad5bdc2bb8a23acd15b7e35b5f35f3)), closes [#254](https://github.com/sebastian-software/ferrigura/issues/254)
* **render:** eliminate redundant base64 font CSS copies and static Element attribute key allocations ([#291](https://github.com/sebastian-software/ferrigura/issues/291)) ([113ca21](https://github.com/sebastian-software/ferrigura/commit/113ca2157e9536192558c09cea6c80c8cf651a48))
* **text,render:** optimize font embedding, measurement, wrapping, and font resolution ([#285](https://github.com/sebastian-software/ferrigura/issues/285)) ([05bdb7d](https://github.com/sebastian-software/ferrigura/commit/05bdb7dc92a328a7664931f7d4415294121c4414))

## [0.9.0](https://github.com/sebastian-software/ferrigura/compare/v0.8.2...v0.9.0) (2026-11-23)


### Features

* add a design mode for flowcharts ([#210](https://github.com/sebastian-software/ferrigura/issues/210)) ([b07ee57](https://github.com/sebastian-software/ferrigura/commit/b07ee57355d70b138d9f681a3e58f2cda761a0b2))
* **cli:** fetch pinned catalog fonts ([#185](https://github.com/sebastian-software/ferrigura/issues/185)) ([362faf2](https://github.com/sebastian-software/ferrigura/commit/362faf2464a608809b6154c9efe09c3a338e7c4d))
* **cli:** support protected font downloads ([#208](https://github.com/sebastian-software/ferrigura/issues/208)) ([2127f8e](https://github.com/sebastian-software/ferrigura/commit/2127f8e01e8301a9b87a8ea85733ada19848deeb))
* **elk:** port the network simplex node placement and use it in the design mode ([#222](https://github.com/sebastian-software/ferrigura/issues/222)) ([bfa668d](https://github.com/sebastian-software/ferrigura/commit/bfa668dd2a740fb460e975c48851e1f2e26de834))
* expand the static font catalog ([#186](https://github.com/sebastian-software/ferrigura/issues/186)) ([c49f2ab](https://github.com/sebastian-software/ferrigura/commit/c49f2aba3023b0b9cce8565251788d088f52f7c1))
* **node:** resolve pinned catalog fonts ([#189](https://github.com/sebastian-software/ferrigura/issues/189)) ([0cbe74d](https://github.com/sebastian-software/ferrigura/commit/0cbe74df8b42a3c9f61fa0d31c8b88a139615d5a))
* **node:** support protected font downloads ([#209](https://github.com/sebastian-software/ferrigura/issues/209)) ([a3dddb1](https://github.com/sebastian-software/ferrigura/commit/a3dddb12b82404027aa35ee89f59cf601e235a6e))
* place the nodes of the design mode on axes and bundle the edges of a side ([#227](https://github.com/sebastian-software/ferrigura/issues/227)) ([7dbc32b](https://github.com/sebastian-software/ferrigura/commit/7dbc32b8578e8aea1d27f3da63243b2f69ca3c09))


### Bug Fixes

* accept binary content type for font downloads ([#179](https://github.com/sebastian-software/ferrigura/issues/179)) ([7af2b41](https://github.com/sebastian-software/ferrigura/commit/7af2b41551700455db50ee6d054cb68da12c907d))
* **deps:** update rust crates ([#101](https://github.com/sebastian-software/ferrigura/issues/101)) ([85eed85](https://github.com/sebastian-software/ferrigura/commit/85eed855f3b3f2c910eaef92d7f7bc327122d812))
* **port:** do not walk into dependency folders of the reference checkout ([#231](https://github.com/sebastian-software/ferrigura/issues/231)) ([78c6915](https://github.com/sebastian-software/ferrigura/commit/78c6915740f7bf49dde3e33cfe0203506f2b9570))


### Performance Improvements

* batch cubic length samples ([#183](https://github.com/sebastian-software/ferrigura/issues/183)) ([3a092cb](https://github.com/sebastian-software/ferrigura/commit/3a092cb9ea8096be28d8eb1e78fdf86ab6448d94))
* **elk:** key property holders by a dense option index ([#212](https://github.com/sebastian-software/ferrigura/issues/212)) ([4c4438a](https://github.com/sebastian-software/ferrigura/commit/4c4438a010358940fd244b0ae912ba6214ff0ffb))
* **elk:** read layout options without intermediate string pairs ([#229](https://github.com/sebastian-software/ferrigura/issues/229)) ([cd6a6d9](https://github.com/sebastian-software/ferrigura/commit/cd6a6d9b2bd0ab039103e7122fbac43f790fa6ed))
* **elk:** skip unused ordering log formatting ([#198](https://github.com/sebastian-software/ferrigura/issues/198)) ([5ffd2ab](https://github.com/sebastian-software/ferrigura/commit/5ffd2ab078e5531b0ec2078db784f6243e7910f1))
* **ferrigura:** resolve directive configurations with less work ([#214](https://github.com/sebastian-software/ferrigura/issues/214)) ([343532c](https://github.com/sebastian-software/ferrigura/commit/343532c3d30d501cabb0627cbc6e87bb0eccf252))
* **jsmath:** add a double-double fast path for sin and cos ([#213](https://github.com/sebastian-software/ferrigura/issues/213)) ([ab31e97](https://github.com/sebastian-software/ferrigura/commit/ab31e9731f6e9e813b14569e53eafa357a56e815))
* **model:** reduce number formatting allocations ([#182](https://github.com/sebastian-software/ferrigura/issues/182)) ([2e22739](https://github.com/sebastian-software/ferrigura/commit/2e227391209f39f36ef552aeae76278c5f333d27))
* **render:** avoid line-jump segment allocations ([#190](https://github.com/sebastian-software/ferrigura/issues/190)) ([4b60958](https://github.com/sebastian-software/ferrigura/commit/4b609583a696049596e5efda0fcb4a9aef67ce45))
* **render:** avoid resolving direction for every node ([#192](https://github.com/sebastian-software/ferrigura/issues/192)) ([ae0c4a9](https://github.com/sebastian-software/ferrigura/commit/ae0c4a9280c94d2f0763414ae5aeb24f1221b20e))
* **render:** borrow measured outlines during layout ([#201](https://github.com/sebastian-software/ferrigura/issues/201)) ([f3e61bf](https://github.com/sebastian-software/ferrigura/commit/f3e61bf03495cd727472bde00588097a7e17af2a))
* **render:** consume finished ELK arena nodes ([#202](https://github.com/sebastian-software/ferrigura/issues/202)) ([9ec9bbb](https://github.com/sebastian-software/ferrigura/commit/9ec9bbb4ddc99e90579469e25a0abbdd48a3253f))
* **render:** format coordinates without a heap string ([#223](https://github.com/sebastian-software/ferrigura/issues/223)) ([c8db1cb](https://github.com/sebastian-software/ferrigura/commit/c8db1cbc52c42daa7f88373d53fe19d5d471e737))
* **render:** parse an edge's path once for its length and bounds ([#224](https://github.com/sebastian-software/ferrigura/issues/224)) ([6e12a57](https://github.com/sebastian-software/ferrigura/commit/6e12a57cbfcd3b24e9e28062c858edde2bfb73aa))
* **render:** reduce flowchart SVG assembly allocations ([#207](https://github.com/sebastian-software/ferrigura/issues/207)) ([3ba6b01](https://github.com/sebastian-software/ferrigura/commit/3ba6b01fd674346ad2e9182921fb04f2d3330752))
* **render:** reuse ELK input when rendering ([#206](https://github.com/sebastian-software/ferrigura/issues/206)) ([eb1dbca](https://github.com/sebastian-software/ferrigura/commit/eb1dbca6c13e4967d692965d7a4e70a3655d60d1))
* **render:** reuse flowchart stylesheet buffer ([#195](https://github.com/sebastian-software/ferrigura/issues/195)) ([3a598b3](https://github.com/sebastian-software/ferrigura/commit/3a598b32e053d7d63de031b9fccd958828979060))
* **render:** write SVG text into its buffer instead of through format! ([#218](https://github.com/sebastian-software/ferrigura/issues/218)) ([caacd52](https://github.com/sebastian-software/ferrigura/commit/caacd52fa4357dcb371035c4b2bb475baaeae06a))
* **render:** write the flowchart style sheet into one buffer ([#226](https://github.com/sebastian-software/ferrigura/issues/226)) ([b0e43a4](https://github.com/sebastian-software/ferrigura/commit/b0e43a4f7fbc1b6bad633cf08db506b2baa343e8))
* **swimlane:** dedup candidate paths by integer keys ([#211](https://github.com/sebastian-software/ferrigura/issues/211)) ([1d09e51](https://github.com/sebastian-software/ferrigura/commit/1d09e514d8bffb374ef78bf61d0c1efc71d1a5a4))
* **swimlane:** hash the candidate-path dedup sets with a local hasher ([#217](https://github.com/sebastian-software/ferrigura/issues/217)) ([ee3aa20](https://github.com/sebastian-software/ferrigura/commit/ee3aa205db69250d19814859c69a2d5128747956))
* **text:** reuse registered CFF font bytes ([#196](https://github.com/sebastian-software/ferrigura/issues/196)) ([e2e9666](https://github.com/sebastian-software/ferrigura/commit/e2e9666639a8e0ba36b94d223eac082722c710d7))
* **text:** reuse shape plans per face ([#216](https://github.com/sebastian-software/ferrigura/issues/216)) ([d3fb6e2](https://github.com/sebastian-software/ferrigura/commit/d3fb6e2d9942f0fcc1d2186389d662e4a36800be))
* use mimalloc in the CLI and the Node.js addon ([#215](https://github.com/sebastian-software/ferrigura/issues/215)) ([c9e655c](https://github.com/sebastian-software/ferrigura/commit/c9e655c8f12d219362c853dc027b390a2174b0eb))

## [0.8.2](https://github.com/sebastian-software/ferrigura/compare/v0.8.1...v0.8.2) (2026-11-21)


### Bug Fixes

* **deps:** update URL parsing to 2.5.9 ([#164](https://github.com/sebastian-software/ferrigura/issues/164)) ([be8a0a7](https://github.com/sebastian-software/ferrigura/commit/be8a0a7fe4000c49f001ad8e4001c889f69c788d))


### Performance Improvements

* batch quadratic length samples ([#174](https://github.com/sebastian-software/ferrigura/issues/174)) ([1c15781](https://github.com/sebastian-software/ferrigura/commit/1c15781bbc4a8e2f86ec041835fa23fe25cf468d))
* compile fCoSE constraints before simulation ([#145](https://github.com/sebastian-software/ferrigura/issues/145)) ([e985573](https://github.com/sebastian-software/ferrigura/commit/e9855738242f088f225efa00f51b85e42d321c93))
* **cose:** reuse graph traversal during layout ([#153](https://github.com/sebastian-software/ferrigura/issues/153)) ([7ae27d2](https://github.com/sebastian-software/ferrigura/commit/7ae27d2bf0b174d31c4ce8eff2ab26f0898bd5a4))
* **fcose:** reuse repulsion neighborhood storage ([#144](https://github.com/sebastian-software/ferrigura/issues/144)) ([20f1f0c](https://github.com/sebastian-software/ferrigura/commit/20f1f0c4b83ce8e7d3044d217689c2fa6aeb6815))
* **flowchart:** reuse fixed geometry angles ([#172](https://github.com/sebastian-software/ferrigura/issues/172)) ([e4bedaf](https://github.com/sebastian-software/ferrigura/commit/e4bedafebab7aff5fee06e55f9cf8119f7ee8a15))
* **jsmath:** speed up correctly rounded acos ([#154](https://github.com/sebastian-software/ferrigura/issues/154)) ([96689a9](https://github.com/sebastian-software/ferrigura/commit/96689a9a5af335d774dc71f9020970eaad65dc41))
* **jsmath:** speed up fixed-point division ([#139](https://github.com/sebastian-software/ferrigura/issues/139)) ([5439b2a](https://github.com/sebastian-software/ferrigura/commit/5439b2ad376cbbe33afc626fda3cc8a124336c79))
* prepare diagram sources once per render ([#142](https://github.com/sebastian-software/ferrigura/issues/142)) ([df0b29a](https://github.com/sebastian-software/ferrigura/commit/df0b29a478afff200b694373d813ddafb77684ab))
* **radar:** reuse chart directions ([#166](https://github.com/sebastian-software/ferrigura/issues/166)) ([284a7ec](https://github.com/sebastian-software/ferrigura/commit/284a7eca61da56d830a03fe38c6f6ec94f76fbb4))
* reuse animated path lengths ([#167](https://github.com/sebastian-software/ferrigura/issues/167)) ([7ecd6cd](https://github.com/sebastian-software/ferrigura/commit/7ecd6cd52e117993b9b86d92f5c499cc5234ec36))
* reuse shaped text within a render ([#160](https://github.com/sebastian-software/ferrigura/issues/160)) ([f6fc797](https://github.com/sebastian-software/ferrigura/commit/f6fc797d5d9481c3936bcce2d18cc1f3916bd899))
* **swimlane:** reuse candidate crossing totals ([#168](https://github.com/sebastian-software/ferrigura/issues/168)) ([79b98a2](https://github.com/sebastian-software/ferrigura/commit/79b98a292c76a39212ffb85ef1c4142ead30ccf4))
* **swimlane:** reuse crossing repair geometry ([#155](https://github.com/sebastian-software/ferrigura/issues/155)) ([25c2a94](https://github.com/sebastian-software/ferrigura/commit/25c2a94da420b9afa9732674bd270e3206d58ef1))
* **swimlane:** speed up route key rounding ([#138](https://github.com/sebastian-software/ferrigura/issues/138)) ([5899e64](https://github.com/sebastian-software/ferrigura/commit/5899e64f96ca3120fa42ce7914daf818aaadfc57))
* **text:** reuse font subsets across renders ([#161](https://github.com/sebastian-software/ferrigura/issues/161)) ([22427a6](https://github.com/sebastian-software/ferrigura/commit/22427a6275331ebb07ba0cf1fadf4367ae8ca8af))
* **text:** reuse label shaping results ([#141](https://github.com/sebastian-software/ferrigura/issues/141)) ([2eed139](https://github.com/sebastian-software/ferrigura/commit/2eed139ee63d01521c2523d2787963a57376f0e3))
* **text:** skip repeated font byte comparisons ([#171](https://github.com/sebastian-software/ferrigura/issues/171)) ([6050009](https://github.com/sebastian-software/ferrigura/commit/6050009cd357ee528012f24ed9d8fe31b1b408e2))
* **venn:** skip unused text layout ([#143](https://github.com/sebastian-software/ferrigura/issues/143)) ([81d3d8f](https://github.com/sebastian-software/ferrigura/commit/81d3d8fd7fab7c8ab97ccef01c6c9ee1a2c24177))

## [0.8.1](https://github.com/sebastian-software/ferrigura/compare/v0.8.0...v0.8.1) (2026-11-21)


### Bug Fixes

* **deps:** update rust napi to v3.16.2 ([#103](https://github.com/sebastian-software/ferrigura/issues/103)) ([2415cc8](https://github.com/sebastian-software/ferrigura/commit/2415cc82228682fd8f617de78698bdf42dce6ff7))
* **deps:** update the Rust text stack together ([#114](https://github.com/sebastian-software/ferrigura/issues/114)) ([7485fa4](https://github.com/sebastian-software/ferrigura/commit/7485fa4610556581260454aa58d5794abd176f74))
* honor effective wrapping in C4 diagrams ([#118](https://github.com/sebastian-software/ferrigura/issues/118)) ([b6fab8d](https://github.com/sebastian-software/ferrigura/commit/b6fab8d062184845604c4ff7465188ca35340b4d))
* **venn:** include fmin license and attribution ([#113](https://github.com/sebastian-software/ferrigura/issues/113)) ([9346f2e](https://github.com/sebastian-software/ferrigura/commit/9346f2eaf37c423a35b6310b38a3bb21dba10b5b))

## [0.8.0](https://github.com/sebastian-software/ferrigura/compare/v0.7.0...v0.8.0) (2026-11-19)


### Features

* expose a fixed render clock ([#111](https://github.com/sebastian-software/ferrigura/issues/111)) ([7560d14](https://github.com/sebastian-software/ferrigura/commit/7560d14d564d4f8f82854fec4916514598829eaa))


### Bug Fixes

* enforce host input and edge limits ([#109](https://github.com/sebastian-software/ferrigura/issues/109)) ([3047a07](https://github.com/sebastian-software/ferrigura/commit/3047a07feef6d155c255946bf92e5a237cd95b89))

## [0.7.0](https://github.com/sebastian-software/ferrigura/compare/v0.6.0...v0.7.0) (2026-11-10)


### Features

* add a general compat option and fix diagram styling ([#85](https://github.com/sebastian-software/ferrigura/issues/85)) ([ce5d30f](https://github.com/sebastian-software/ferrigura/commit/ce5d30fed54325fefe51d13f16bb8b313114e124))
* **fonts:** render with host-supplied fonts across Rust, CLI and Node ([#94](https://github.com/sebastian-software/ferrigura/issues/94)) ([a9877dd](https://github.com/sebastian-software/ferrigura/commit/a9877dd25a537d1e1ca58f6deee86a8e5c8a1dd5))
* **render:** add optional SVG draw animation ([#86](https://github.com/sebastian-software/ferrigura/issues/86)) ([0966dcb](https://github.com/sebastian-software/ferrigura/commit/0966dcbb105aae94d06976618e659a28620937be))
* **text:** measure and embed explicit local fonts ([#93](https://github.com/sebastian-software/ferrigura/issues/93)) ([69f1b63](https://github.com/sebastian-software/ferrigura/commit/69f1b635485d91c74a3620fc4f0e0174359a7fef))


### Bug Fixes

* **fonts:** preserve regular metrics in sequence and journey ([#96](https://github.com/sebastian-software/ferrigura/issues/96)) ([01b8eb2](https://github.com/sebastian-software/ferrigura/commit/01b8eb239eb501c6a9ea553cf8b8857320044599))
* **render:** mask edge labels consistently across diagram types ([#95](https://github.com/sebastian-software/ferrigura/issues/95)) ([375fc03](https://github.com/sebastian-software/ferrigura/commit/375fc03bd7ce308eabc87f1c9d12bff6a5cc9941))
* **render:** match Mermaid's class and state colors ([8560f29](https://github.com/sebastian-software/ferrigura/commit/8560f29f09655a76950ade9bbf1f22da6a6fb17d))
* **site:** let the size table scroll on narrow screens ([f51b8ee](https://github.com/sebastian-software/ferrigura/commit/f51b8ee0a6790912ddfb7c7fe903cc2cf5830d94))

## [0.6.0](https://github.com/sebastian-software/ferrigura/compare/v0.5.0...v0.6.0) (2026-11-09)


### Features

* GitHub as the header's mark, on Ardo 6.4 ([#76](https://github.com/sebastian-software/ferrigura/issues/76)) ([bb2ae20](https://github.com/sebastian-software/ferrigura/commit/bb2ae20f1e83a4f3ae4673549ce487480ca8549d))


### Bug Fixes

* **mindmap:** size cloud and bang nodes as Chromium 158 maps their boxes ([a775fac](https://github.com/sebastian-software/ferrigura/commit/a775facf69d4a1e03e8631f0e6653239e6d872ab))
* **mindmap:** size cloud and bang nodes as Chromium 158 maps their boxes ([cd40108](https://github.com/sebastian-software/ferrigura/commit/cd40108ba7ecd0ab0e217cb70372129a7d19e916))
* **port:** check pie scopes against the page's color-scheme ([ab4f541](https://github.com/sebastian-software/ferrigura/commit/ab4f5417b38d9afbd45c779a19369a35938aa58e))
* **port:** check pie scopes against the page's color-scheme ([ef4d988](https://github.com/sebastian-software/ferrigura/commit/ef4d98895a3c156ddf63bdfa640f3d2fb8f6e6ab))

## [0.5.0](https://github.com/sebastian-software/ferrigura/compare/v0.4.0...v0.5.0) (2026-11-08)


### ⚠ BREAKING CHANGES

* **render:** an inline diagram in a page that declares no color-scheme now stays light instead of following the operating system. Pages with a dark mode should declare color-scheme.

### Features

* **homepage:** adopt the Monografie page system ([0657a0f](https://github.com/sebastian-software/ferrigura/commit/0657a0f044337f135e9c98ad54961a911351411b))
* **homepage:** adopt the Monografie page system ([bf79617](https://github.com/sebastian-software/ferrigura/commit/bf79617ea9b757b1143cd42c9e0468aa956d039d))
* **homepage:** show documentation sections in the Ferra section rail ([4a8ad09](https://github.com/sebastian-software/ferrigura/commit/4a8ad0943493cbdab5ed816a408217087d5380b2))
* **homepage:** show documentation sections in the Ferra section rail ([1f4b99c](https://github.com/sebastian-software/ferrigura/commit/1f4b99c395cdf859cd0da70c843fdd5a9e739834))
* let a program register only the diagram types it draws ([d46bc10](https://github.com/sebastian-software/ferrigura/commit/d46bc102c05500efe60e9aaab1ef98c217a868f7))
* let a program register only the diagram types it draws ([350566f](https://github.com/sebastian-software/ferrigura/commit/350566fc38aa9d2a156610dc23ada3f2c420b3d8))
* pick the diagram types of the Node addon with cargo features ([b25691b](https://github.com/sebastian-software/ferrigura/commit/b25691bbee1b5d6a32891ba01b74814f3b69d09f))
* pick the diagram types of the Node addon with cargo features ([c4ed46f](https://github.com/sebastian-software/ferrigura/commit/c4ed46f2c3f176148ff6b51ec2d424112cf06046))
* **render:** follow the page's color-scheme with light-dark() ([75527d9](https://github.com/sebastian-software/ferrigura/commit/75527d9d94dfe7b221082626fa88a054d51a8e3e))


### Performance Improvements

* **build:** cut the shipped binaries by 35 to 45 percent ([8869152](https://github.com/sebastian-software/ferrigura/commit/8869152faba508ab0b25bcf45b1e764df2af29aa))
* **build:** cut the shipped binaries by 35 to 45 percent ([1f09a90](https://github.com/sebastian-software/ferrigura/commit/1f09a903b7aee2451f01922a441b3c9846266e0b))
* **deps:** drop the regex crate for 1.2 MB smaller binaries ([8561294](https://github.com/sebastian-software/ferrigura/commit/8561294676f9d13d2dce81535185e3aacbe2fe38))
* **deps:** drop the regex crate for 1.2 MB smaller binaries ([7775af6](https://github.com/sebastian-software/ferrigura/commit/7775af65b45ab9733afbae0d7c5cf3794a3721ff))
* read only the configuration sections a diagram type renders with ([d9e5087](https://github.com/sebastian-software/ferrigura/commit/d9e508722583596fc219550fb74945f9fa2a7817))
* read only the configuration sections a diagram type renders with ([e04ebbf](https://github.com/sebastian-software/ferrigura/commit/e04ebbf8f916fbe9923a8210271e6a832b48c01c))

## [0.4.0](https://github.com/sebastian-software/ferrigura/compare/v0.3.1...v0.4.0) (2026-11-04)


### Features

* **flowchart:** improve default routing and label backgrounds ([#19](https://github.com/sebastian-software/ferrigura/issues/19)) ([3714ca8](https://github.com/sebastian-software/ferrigura/commit/3714ca8e13d9732e34eb93973e957af08b731215))

## [0.3.1](https://github.com/sebastian-software/ferrigura/compare/v0.3.0...v0.3.1) (2026-11-04)


### Bug Fixes

* **deps:** update Rust napi to v3.16.1 ([897d309](https://github.com/sebastian-software/ferrigura/commit/897d3090f505510a359cdaeaa9acbad9c186338d))

## 0.3.0 (2026-10-27)

The first public baseline. ferrigura renders the diagram text of all 33 diagram types of Mermaid 12.2.0 to SVG, in Rust and without a browser:

* the library `ferrigura` and the command-line tool `ferrigura-cli` on crates.io, and a Node.js addon with its npm packages in `node/`
* the layouts ported from their sources: ELK Layered, cose-bilkent, fcose, the tidy tree, swimlanes and Venn diagrams
* text measured with embedded fonts, so the output is the same on every machine
* parsers checked against Mermaid 12.2.0 model by model, and the geometry of the output checked against Mermaid 12.2.0 in Chromium
