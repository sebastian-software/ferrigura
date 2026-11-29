import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, binary] = process.argv.slice(2);
const prefix = 'FERRIGURA_PACK_GEOMETRY ';
const records = (lines) =>
  lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
const go = records(
  await observeSourceTest(checkout, {
    observer: 'trace-source-packing-geometry-test.go.txt',
    packageName: 'packing',
    testPattern: '^TestFerriguraSourcePackingGeometry$',
  })
);
assert.equal(go.length, 25);
if (binary) {
  const output = execFileSync(
    binary,
    ['source_packing_geometry_matches_pinned_go', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_PACKING_TRACE: '1' },
    }
  );
  assert.deepEqual(records(output.split('\n')), go);
}
console.log('[' + go.map((record) => JSON.stringify(record)).join(',\n') + ']');
