import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, capture] = process.argv.slice(2);
const output = await observeSourceTest(checkout, {
  observer: 'trace-source-ovg-scale-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestOVGConstructionScalingFingerprint$',
  sourceHooks: {
    'ovg_construction_scaling_test.go': (source) => {
      const build =
        'ovg, err := buildOVGFromGraphWithLimits(t.Context(), ovgScalingGraph(count), nil, defaultOVGBuildLimits())';
      const json = 'data, err := json.Marshal(ovg)';
      assert.equal(source.split(build).length, 2);
      assert.equal(source.split(json).length, 2);
      return source
        .replace(
          build,
          `guard, err := newOVGBuildGuard(t.Context(), defaultOVGBuildLimits())
        if err != nil { t.Fatal(err) }
        ovg, err := buildOVGFromGraphWithGuard(ovgScalingGraph(count), nil, guard)`
        )
        .replace(json, 'observeSourceOVGScale(count, ovg, guard)\n\t\t\t' + json);
    },
  },
});
const prefix = 'TALA_SOURCE_OVG_SCALE ';
const rows = output
  .filter((line) => line.startsWith(prefix))
  .map((line) => line.slice(prefix.length));
assert.deepEqual(
  rows.map((row) => Number(row.split(' ')[0])),
  [32, 128, 256]
);
const snapshot = rows.join('\n') + '\n';
if (capture) {
  await writeFile(resolve(capture), snapshot);
} else {
  const fixture = new URL(
    '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/ovg/tests/scaling.txt',
    import.meta.url
  );
  assert.equal(snapshot, await readFile(fixture, 'utf8'));
}
console.log(
  'Pinned Go compares ordered nodes, link identities, distances and resource charges at three OVG sizes.'
);
