# Visual regression review

The pull request workflow builds the base revision and the proposed merge on the same runner. Both CLIs render the **same** Mermaid inputs from the proposed merge, with the same time, SVG ID and color schemes. Each CLI loads the offline fonts pinned in its own checkout so the comparison includes typeface changes. The homepage's own checks cover changes to the example sources. Keep the existing snapshot checks for the complete corpus.

The input set combines the gallery and hierarchy examples of the homepage, the e2e paths in [corpus.txt](./corpus.txt), and nine layout examples with both ELK and TALA. Both light and dark renderings use the default style. The list includes nested groups, loops, decision branches, labels and chart axes. Add fixtures to the manifest by their paths under `e2e/diagrams`. A case must render on both revisions, unless the base does not draw its diagram type yet: with `--base`, such a case is an empty drawing, so the report shows the new one as a change.

## Local comparison

Start at the repository root with a linked checkout of the base in `$BASE`. Install the harness dependencies and its Chromium build as described in [Developing ferrigura](../../../docs/DEVELOPING.md).

```sh
out=$(mktemp -d)
cargo build --locked --manifest-path "$BASE/Cargo.toml" --target-dir "$out/base" -p ferrigura-cli
cargo build --locked --target-dir "$out/merge" -p ferrigura-cli
node tools/port/visual/render.mjs --base "$BASE" "$out/base/debug/ferrigura" "$out/before"
node tools/port/visual/render.mjs "$out/merge/debug/ferrigura" "$out/after"
node tools/port/visual/compare.mjs "$out/before" "$out/after" "$out/report"
node --test tools/port/visual/compare.test.mjs
```

Open `$out/report/index.html` locally. In CI, download and extract the `visual-diff` artifact and open its `index.html`. The report shows only changed pairs. Use the slider or select a single image. Pink marks changed pixels in the difference view. The complete counts are in `summary.json`.

Chromium decodes each SVG as an image, offline. The rasterizer resolves the SVG root dimensions and inline maximum sizes in a 1440 × 900 viewport, rounds them up to whole pixels and places both images at the top left on a common light or dark background. A difference in any RGB channel or an area present in only one image counts as a change. The comparison has zero tolerance. Changes to SVG markup with identical visible pixels do not trigger review. Missing files, invalid drawings and oversized canvases fail the job.

## Requiring review

The workflow reports differences by default. To enforce acceptance on a protected branch:

1. Configure the GitHub environment `visual-review` with required reviewers. Leave secrets and credentials out of this environment. Only the approval job uses it and that job runs no checkout or PR code.
2. Set the repository variable `VISUAL_REVIEW_REQUIRED` to `true`. Check with a PR that changes a rendering that the review job actually waits for approval. An environment without a reviewer rule does not enforce approval.
3. Require the final `visual-regression` status check in the branch ruleset. Keep the existing required checks.

The comparison uploads the report before the approval job. Accept intentional differences using **Review deployments** for the run, or reject them and push a correction. A new PR commit starts a fresh comparison and cancels the previous run. Identical pixels need no approval. A failed comparison or rejected review fails the final check. No approval applies to releases.
