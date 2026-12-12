# Changelog

## [0.12.0](https://github.com/sebastian-software/ferrigura/compare/v0.11.0...v0.12.0) (2026-12-12)


### ⚠ BREAKING CHANGES

* **fonts:** Rust callers using defaults need a local font directory or a populated cache. RenderOptions literals must include the new fields or use Default.

### Features

* **fonts:** load verified defaults on demand and support external SVG fonts ([#478](https://github.com/sebastian-software/ferrigura/issues/478)) ([8c92258](https://github.com/sebastian-software/ferrigura/commit/8c92258ce0e49e0ca67908e2712b913fbe4eed71))
* **fonts:** offer six additional catalog families in the CLI and Node.js ([#476](https://github.com/sebastian-software/ferrigura/issues/476)) ([778289f](https://github.com/sebastian-software/ferrigura/commit/778289fcecdf01b957e8c05318dd5442ab16c931))


### Bug Fixes

* align parsing and layout with Mermaid 12.4.1 ([#473](https://github.com/sebastian-software/ferrigura/issues/473)) ([5edcca6](https://github.com/sebastian-software/ferrigura/commit/5edcca6e00e84da05197e84c1589ae7c8031a91a))
* bound container traversal and Markdown link scanning ([#470](https://github.com/sebastian-software/ferrigura/issues/470)) ([e6938d4](https://github.com/sebastian-software/ferrigura/commit/e6938d46d97c19af4644aa72eecac1a294b1c377))
* **deps:** update rust crate harfrust to v0.16.2 ([#102](https://github.com/sebastian-software/ferrigura/issues/102)) ([a7cc895](https://github.com/sebastian-software/ferrigura/commit/a7cc895a84037eed79e4a5f1bbcc3fca2dd4cf64))
* **deps:** update rust crates ([#411](https://github.com/sebastian-software/ferrigura/issues/411)) ([523c4cf](https://github.com/sebastian-software/ferrigura/commit/523c4cfe81b1b577ab744ed9260bcd02d6634ddb))
* **deps:** update rust napi to v3.17.0 ([#413](https://github.com/sebastian-software/ferrigura/issues/413)) ([ae7e961](https://github.com/sebastian-software/ferrigura/commit/ae7e9617ae79f42694706663e03df380622f8eba))
* **fonts:** validate font inputs and catch panics at the Node boundary ([#482](https://github.com/sebastian-software/ferrigura/issues/482)) ([d4afefd](https://github.com/sebastian-software/ferrigura/commit/d4afefd5e54055758f89942b1a7099f97c6b9704))
* **gantt:** handle Unicode section names and strengthen regression checks ([#467](https://github.com/sebastian-software/ferrigura/issues/467)) ([4bbc769](https://github.com/sebastian-software/ferrigura/commit/4bbc769119f60e08f02221ed7f909d2cb83e01df))
* handle extreme layout sizes, CLI failures and text errors ([#472](https://github.com/sebastian-software/ferrigura/issues/472)) ([a270b25](https://github.com/sebastian-software/ferrigura/commit/a270b258643bc0ec7859cadcac9d1ee6c627c0ce))
* honor the mindmap engine and report unsupported headers accurately ([#474](https://github.com/sebastian-software/ferrigura/issues/474)) ([1c685d8](https://github.com/sebastian-software/ferrigura/commit/1c685d8d9c445c6158f5e4061e590e69243834fa))
* keep empty Gantt charts and sequence blocks free of NaN coordinates ([#469](https://github.com/sebastian-software/ferrigura/issues/469)) ([bac64a0](https://github.com/sebastian-software/ferrigura/commit/bac64a009cb84e47665b2a4b4c2600706333b5cc))
* **svg:** scope font variables and omit unused sequence icons ([#481](https://github.com/sebastian-software/ferrigura/issues/481)) ([651ab76](https://github.com/sebastian-software/ferrigura/commit/651ab7648d6cacc9e0344b80191653b6024ba75d))
* **tala:** exclude test data from the crate and reuse Rust builds in CI ([#480](https://github.com/sebastian-software/ferrigura/issues/480)) ([dc173cd](https://github.com/sebastian-software/ferrigura/commit/dc173cd4d11b5ef6133dd736547db02e2bc6d3c8))

## [0.11.0](https://github.com/sebastian-software/ferrigura/compare/v0.10.0...v0.11.0) (2026-11-29)


### ⚠ BREAKING CHANGES

* every diagram type draws in ferrigura's own look by default, colors included. `RenderOptions.design`, `design: true` and `--design` are removed. `compat: true` keeps Mermaid's geometry and look.

### Features

* add an experimental native TALA flowchart engine ([#317](https://github.com/sebastian-software/ferrigura/issues/317)) ([c86efac](https://github.com/sebastian-software/ferrigura/commit/c86efaca303f508dafcaa22c5582cd19c39ae381))
* draw every diagram in ferrigura's own look by default ([#302](https://github.com/sebastian-software/ferrigura/issues/302)) ([393b2f5](https://github.com/sebastian-software/ferrigura/commit/393b2f5af69765a199278d74cf4afff8482d552c)), closes [#297](https://github.com/sebastian-software/ferrigura/issues/297) [#298](https://github.com/sebastian-software/ferrigura/issues/298) [#299](https://github.com/sebastian-software/ferrigura/issues/299) [#300](https://github.com/sebastian-software/ferrigura/issues/300) [#301](https://github.com/sebastian-software/ferrigura/issues/301) [#270](https://github.com/sebastian-software/ferrigura/issues/270) [#269](https://github.com/sebastian-software/ferrigura/issues/269) [#271](https://github.com/sebastian-software/ferrigura/issues/271) [#272](https://github.com/sebastian-software/ferrigura/issues/272) [#273](https://github.com/sebastian-software/ferrigura/issues/273) [#274](https://github.com/sebastian-software/ferrigura/issues/274) [#275](https://github.com/sebastian-software/ferrigura/issues/275) [#276](https://github.com/sebastian-software/ferrigura/issues/276) [#277](https://github.com/sebastian-software/ferrigura/issues/277)
* **tala:** honor native layout seed options ([#380](https://github.com/sebastian-software/ferrigura/issues/380)) ([a020ba4](https://github.com/sebastian-software/ferrigura/commit/a020ba43daa33e8f0cd6757191df22fc0d854ace))
* **tala:** link compound visibility and boundary tunnels ([#334](https://github.com/sebastian-software/ferrigura/issues/334)) ([0caaccf](https://github.com/sebastian-software/ferrigura/commit/0caaccf1189a1856a39295417daf45e1ad86f5a7))
* **tala:** match label placement on grouped compound routes ([#359](https://github.com/sebastian-software/ferrigura/issues/359)) ([8083c5d](https://github.com/sebastian-software/ferrigura/commit/8083c5d07279d6f2d6e134925b5d9a1dd2f2c1c2))
* **tala:** pack compound layouts after routing ([#348](https://github.com/sebastian-software/ferrigura/issues/348)) ([9d186f9](https://github.com/sebastian-software/ferrigura/commit/9d186f96c57562d1856e3cba87c0b83f9d2442c7))
* **tala:** place selected edge captions ([#364](https://github.com/sebastian-software/ferrigura/issues/364)) ([d684dfe](https://github.com/sebastian-software/ferrigura/commit/d684dfe3ff7a7c2a7b8478ade748017bd5038a3b))
* **tala:** port bounded connected and nested flowcharts ([#318](https://github.com/sebastian-software/ferrigura/issues/318)) ([163ed34](https://github.com/sebastian-software/ferrigura/commit/163ed34dd6e8b1ce6153336134f172e030ef48e2))
* **tala:** port graph crossings and placement scoring ([#349](https://github.com/sebastian-software/ferrigura/issues/349)) ([250ba2f](https://github.com/sebastian-software/ferrigura/commit/250ba2fc7561450c9f677ce5e3720bbb4ef83ad6))
* **tala:** port shaped compound placement and ranked routing ([#350](https://github.com/sebastian-software/ferrigura/issues/350)) ([7be2b22](https://github.com/sebastian-software/ferrigura/commit/7be2b2202c354b7ea49be72076216e6cf1436c81))
* **tala:** port solver work and cancellation contracts ([380b8c4](https://github.com/sebastian-software/ferrigura/commit/380b8c440058517acb9d8852b6247b4e1f725f5e))
* **tala:** render compounds with a nested leaf cluster ([#370](https://github.com/sebastian-software/ferrigura/issues/370)) ([082a86d](https://github.com/sebastian-software/ferrigura/commit/082a86dd81f1a34a45143163b266b39c4f8d4f68))
* **tala:** render connected rectangle compounds with native seed selection ([#336](https://github.com/sebastian-software/ferrigura/issues/336)) ([45baa93](https://github.com/sebastian-software/ferrigura/commit/45baa933efb143392fe0628d695cf0e051f2ef2d))
* **tala:** render grouped compounds through the native flowchart engine ([#357](https://github.com/sebastian-software/ferrigura/issues/357)) ([ac0f5a6](https://github.com/sebastian-software/ferrigura/commit/ac0f5a6ad9af7fd40a76ebe2d705377267748e78))
* **tala:** render ordinary cyclic flowcharts with seeded layout ([d97952b](https://github.com/sebastian-software/ferrigura/commit/d97952bcdf4188cc7f7a15899bf9f428171462a6))
* **tala:** reproduce clustered flowchart placement and routing ([#337](https://github.com/sebastian-software/ferrigura/issues/337)) ([211ff40](https://github.com/sebastian-software/ferrigura/commit/211ff40890f063b6a963f78c9de5a7c854ecc866))
* **tala:** reproduce graph ancestry and reachability ([#347](https://github.com/sebastian-software/ferrigura/issues/347)) ([a357d80](https://github.com/sebastian-software/ferrigura/commit/a357d80fddb9718b661f4cd3ac0f56b5d69fe84d))
* **tala:** reproduce route searches within compound frames ([#335](https://github.com/sebastian-software/ferrigura/issues/335)) ([0601758](https://github.com/sebastian-software/ferrigura/commit/06017580480991d5785d6f63bafe3c9e6808f8e6))
* **tala:** reproduce selected placement orientation trials ([7b3f0bb](https://github.com/sebastian-software/ferrigura/commit/7b3f0bb67359d6cfbf054b4d7b48f3bc1af1d435))
* **tala:** reroute selected positioned edges atomically ([#384](https://github.com/sebastian-software/ferrigura/issues/384)) ([18cee43](https://github.com/sebastian-software/ferrigura/commit/18cee4347fb1dfc3cc32295ec02ee2653f052347))
* **tala:** route bounded compound and parallel flowcharts ([#320](https://github.com/sebastian-software/ferrigura/issues/320)) ([b8b5ffb](https://github.com/sebastian-software/ferrigura/commit/b8b5ffbb5b4d241c1381c9b578648b6f994ef368))
* **tala:** route detached leaf groups and shaped compounds ([#385](https://github.com/sebastian-software/ferrigura/issues/385)) ([547b915](https://github.com/sebastian-software/ferrigura/commit/547b915e8839995d5e6a8f12b8fb67d2299f29db))
* **tala:** route detached rectangular compounds with nearby bodies ([#375](https://github.com/sebastian-software/ferrigura/issues/375)) ([84dab5e](https://github.com/sebastian-software/ferrigura/commit/84dab5e96c7e799e9d07a833832dd19c4a5a0003))
* **tala:** route disconnected rectangular components and loops ([dfdb5e1](https://github.com/sebastian-software/ferrigura/commit/dfdb5e1eb5a306f4cc23002c74a8781a3ff9410c))
* **tala:** route measured shapes and loops natively ([de3415e](https://github.com/sebastian-software/ferrigura/commit/de3415ea880cad3dcabf287f3ac1a00fc0f3e3d9))
* **tala:** route multiple leaf clusters in each seed order ([#374](https://github.com/sebastian-software/ferrigura/issues/374)) ([bbfa4af](https://github.com/sebastian-software/ferrigura/commit/bbfa4af9cf2a7edb1745ca81019c58b8fef16716))
* **tala:** ship native TALA layout for flowcharts ([#403](https://github.com/sebastian-software/ferrigura/issues/403)) ([7b037db](https://github.com/sebastian-software/ferrigura/commit/7b037db0da669e6277a491a12446f32853ec11db))


### Bug Fixes

* **tala:** guard route obstruction scans during packing ([#373](https://github.com/sebastian-software/ferrigura/issues/373)) ([397cd26](https://github.com/sebastian-software/ferrigura/commit/397cd2688a4dc9d850f368095e13f2024c3b37da))
* **tala:** guard route shortcuts and channel nudge transactions ([#371](https://github.com/sebastian-software/ferrigura/issues/371)) ([81b5755](https://github.com/sebastian-software/ferrigura/commit/81b5755cc52c2e1bfedc0275ff1c1502ea53725a))
* **tala:** guard shape border tracing and weighted route search ([#376](https://github.com/sebastian-software/ferrigura/issues/376)) ([9e46e51](https://github.com/sebastian-software/ferrigura/commit/9e46e516fb2e566076d015f416b3916a1ff6ba9e))
* **tala:** keep rebound frame endpoints out of transpose trials ([#377](https://github.com/sebastian-software/ferrigura/issues/377)) ([2bdb8cd](https://github.com/sebastian-software/ferrigura/commit/2bdb8cd075468e5682ce1b59e283e239816f085a))
* **tala:** match Go placement scoring, worker order and cache states ([#369](https://github.com/sebastian-software/ferrigura/issues/369)) ([e4290fd](https://github.com/sebastian-software/ferrigura/commit/e4290fd01b0575066bb3eb4c209e6f7ba3c0c9eb))
* **tala:** match placement symmetry scoring and cancellation ([#351](https://github.com/sebastian-software/ferrigura/issues/351)) ([1afc910](https://github.com/sebastian-software/ferrigura/commit/1afc910e850920015247f491268f74a73b929587))
* **tala:** measure normalized route length and detour during inspection ([#382](https://github.com/sebastian-software/ferrigura/issues/382)) ([ad3f908](https://github.com/sebastian-software/ferrigura/commit/ad3f908231274cc08c2aba48e0c79f5b1b34d300))
* **tala:** poll layout request cancellation during translation ([#388](https://github.com/sebastian-software/ferrigura/issues/388)) ([4dda14c](https://github.com/sebastian-software/ferrigura/commit/4dda14ce9d6c87955da42437738aa3039b283b95))
* **tala:** preserve authored frame constraints during packing ([#352](https://github.com/sebastian-software/ferrigura/issues/352)) ([4ad9fcc](https://github.com/sebastian-software/ferrigura/commit/4ad9fcc3276d064e5db22e55e8eaadc3dffad54d))
* **tala:** preserve compound swap and score memo semantics ([#358](https://github.com/sebastian-software/ferrigura/issues/358)) ([ce386e6](https://github.com/sebastian-software/ferrigura/commit/ce386e6c57e197f26a942200baa7cdb6177d1973))
* **tala:** preserve decorated and anchored packing bounds ([#362](https://github.com/sebastian-software/ferrigura/issues/362)) ([74b6314](https://github.com/sebastian-software/ferrigura/commit/74b6314ef5afa274a82e1a780b67209f4ea4c646))
* **tala:** preserve geometry when moving and fitting frames ([#393](https://github.com/sebastian-software/ferrigura/issues/393)) ([ee437d5](https://github.com/sebastian-software/ferrigura/commit/ee437d55717ce0a8de5d0139ac46ea2c8a5e6284))
* **tala:** preserve Go tie order in large route lists ([#391](https://github.com/sebastian-software/ferrigura/issues/391)) ([b677031](https://github.com/sebastian-software/ferrigura/commit/b6770311e406dc0b2d26e51c97713824f90fe603))
* **tala:** preserve graph ownership and validate adapter topology ([#379](https://github.com/sebastian-software/ferrigura/issues/379)) ([f0b766b](https://github.com/sebastian-software/ferrigura/commit/f0b766b86ce778dda3a6d2ecdcf5e40a2a264942))
* **tala:** preserve label placement on cancellation and work exhaustion ([#361](https://github.com/sebastian-software/ferrigura/issues/361)) ([07138c4](https://github.com/sebastian-software/ferrigura/commit/07138c4ab4c93b6099eba0b8186e7668d0a1980d))
* **tala:** preserve mixed cluster shape routing through packing ([#389](https://github.com/sebastian-software/ferrigura/issues/389)) ([e234b50](https://github.com/sebastian-software/ferrigura/commit/e234b50b350c1b202712e2b8fc2268c097c3f814))
* **tala:** preserve nested cluster placement and shared routes ([#368](https://github.com/sebastian-software/ferrigura/issues/368)) ([ef54db5](https://github.com/sebastian-software/ferrigura/commit/ef54db500c86cecbf0961dde941e7f8cdbf26cd4))
* **tala:** preserve source packing candidate order and anchors ([#356](https://github.com/sebastian-software/ferrigura/issues/356)) ([d7da484](https://github.com/sebastian-software/ferrigura/commit/d7da48443c1fac5d8f58cc888c4cc4dbf8bcaa6b))
* **tala:** preserve straight-route replacement on cancellation ([#397](https://github.com/sebastian-software/ferrigura/issues/397)) ([8d92be5](https://github.com/sebastian-software/ferrigura/commit/8d92be5376873579fb5755ace1641c52fa317460))
* **tala:** refine routes after selecting the default candidate ([7fdbf0c](https://github.com/sebastian-software/ferrigura/commit/7fdbf0cc4d1af5ed2c11194763a3421684901253))
* **tala:** reorder parallel and reversed compound routes ([#366](https://github.com/sebastian-software/ferrigura/issues/366)) ([5107c34](https://github.com/sebastian-software/ferrigura/commit/5107c3460672004505675af086cb451afb08080a))
* **tala:** repair compatible loops in connected diagrams ([#390](https://github.com/sebastian-software/ferrigura/issues/390)) ([46ed719](https://github.com/sebastian-software/ferrigura/commit/46ed71913ba6cc8f3ee3131704c32940bf2d1ee8))
* **tala:** replay bounded near assignment in source order ([#381](https://github.com/sebastian-software/ferrigura/issues/381)) ([e596443](https://github.com/sebastian-software/ferrigura/commit/e596443a6648cbbf647062d454358237afdbd724))
* **tala:** replay seeded placement and framed hub search ([#353](https://github.com/sebastian-software/ferrigura/issues/353)) ([c20a3cb](https://github.com/sebastian-software/ferrigura/commit/c20a3cb4e6f06047b010b94bc8df896e6c15da9d))
* **tala:** restore nested cluster routing order and vessel direction ([#363](https://github.com/sebastian-software/ferrigura/issues/363)) ([237365c](https://github.com/sebastian-software/ferrigura/commit/237365cd4cf1848ab8258f7acc139da50959f645))
* **tala:** reuse guarded edge scoring during placement ([#355](https://github.com/sebastian-software/ferrigura/issues/355)) ([a7d1c43](https://github.com/sebastian-software/ferrigura/commit/a7d1c43f9aa866551a40138e5e6b00a1bfd57f97))
* **tala:** scope routing work and selection by flavor ([#383](https://github.com/sebastian-software/ferrigura/issues/383)) ([b684d80](https://github.com/sebastian-software/ferrigura/commit/b684d80262728fc69cf1c4f7518b323f2d18f7f0))
* **tala:** score crossings between SQL table column edges ([#378](https://github.com/sebastian-software/ferrigura/issues/378)) ([e3cfe71](https://github.com/sebastian-software/ferrigura/commit/e3cfe71deb13d91c7663d5e7c191cc5b28cdfd86))
* **tala:** score fixed packing decorations and preserve routed frames ([#367](https://github.com/sebastian-software/ferrigura/issues/367)) ([cad6ff3](https://github.com/sebastian-software/ferrigura/commit/cad6ff340a869ef96c70a63ace7d69764d78329f))
* **tala:** stop scoring discarded placement candidates early ([#372](https://github.com/sebastian-software/ferrigura/issues/372)) ([80afead](https://github.com/sebastian-software/ferrigura/commit/80afeadfbb70b08fd2d02dac555b7a821d870fa6))
* **tala:** validate painted routes before shrinking packed frames ([#354](https://github.com/sebastian-software/ferrigura/issues/354)) ([fe9277a](https://github.com/sebastian-software/ferrigura/commit/fe9277afb41f975a8572d677fa92764f3c227953))
* **tala:** validate routed packing edge ownership ([3ab6171](https://github.com/sebastian-software/ferrigura/commit/3ab6171dda966d0f72404e5a0d314a5fb58055a6))
* **tala:** validate selected loop repairs by collision pair ([#386](https://github.com/sebastian-software/ferrigura/issues/386)) ([11fe49c](https://github.com/sebastian-software/ferrigura/commit/11fe49cd4b9662dd90ee93e428be0826ea6faf5b))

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
