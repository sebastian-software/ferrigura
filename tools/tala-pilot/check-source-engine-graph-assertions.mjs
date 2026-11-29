import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, mode] = process.argv.slice(2);
assert(d2 && (mode === undefined || mode === '--write'), 'Pass the pinned D2 checkout.');
const lines = await observeSourceTest(d2, {
  observer: 'trace-source-engine-checks-test.go.txt',
  packageName: 'engine',
  testPattern: '^(TestCheckOverlap|TestCheckContainers|TestCheckContainerSizes)$',
  sourceHooks: {
    'graph_check_test.go': (source) => {
      assert.equal(source.split('checkOverlap(').length - 1, 6);
      assert.equal(source.split('checkContainers(').length - 1, 10);
      assert.equal(source.split('checkContainersSizes(').length - 1, 3);
      return source
        .replaceAll('checkOverlap(', 'observeEngineOverlap(t, ')
        .replaceAll('checkContainers(', 'observeEngineContainers(t, ')
        .replaceAll('checkContainersSizes(', 'observeEngineContainerSizes(t, ');
    },
  },
});
const prefix = 'TALA_SOURCE_ENGINE_GRAPH_CHECK ';
const rows = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 19);
const pinned = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/testdata/engine-graph-checks.json',
  import.meta.url
);
if (mode === '--write') {
  await writeFile(pinned, `[\n${rows.map((row) => JSON.stringify(row)).join(',\n')}\n]\n`);
} else {
  assert.deepEqual(rows, JSON.parse(await readFile(pinned, 'utf8')));
}
console.log(`${rows.length} original engine graph assertion outcomes match the pinned graphs.`);
