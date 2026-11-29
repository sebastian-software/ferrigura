import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, binary] = process.argv.slice(2);
const prefix = 'FERRIGURA_OVG_TREE ';
const records = (lines) =>
  lines.filter((line) => line.startsWith(prefix)).map((line) => JSON.parse(line.slice(prefix.length)));
const go = records(
  await observeSourceTest(checkout, {
    observer: 'trace-source-ovg-tree-test.go.txt',
    packageName: 'routing',
    testPattern: '^TestFerriguraSourceOvgTreeLane$',
  })
);
assert.equal(go.length, 5);
if (binary) {
  const output = execFileSync(binary, ['source_ovg_tree_lane_matches_pinned_go', '--nocapture'], {
    encoding: 'utf8',
    env: { ...process.env, TALA_SOURCE_OVG_TREE_TRACE: '1' },
  });
  assert.deepEqual(records(output.split('\n')), go);
}
console.log('[' + go.map((record) => JSON.stringify(record)).join(',\n') + ']');
