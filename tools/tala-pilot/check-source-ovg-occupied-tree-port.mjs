import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, binary] = process.argv.slice(2);
const prefix = 'FERRIGURA_OVG_TREE_OCCUPIED ';
const records = (lines) =>
  lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
const go = records(
  await observeSourceTest(checkout, {
    observer: 'trace-source-ovg-tree-test.go.txt',
    packageName: 'routing',
    testPattern: '^TestFerriguraSourceOccupiedAlignedTreePort$',
  })
);
assert.equal(go.length, 2);
if (binary) {
  const temp = mkdtempSync(join(tmpdir(), 'tala-source-ovg-tree-'));
  try {
    // The stock builder's Go maps can change raw final vertex indices between
    // runs. Both lanes must walk the exact same linked vertex inventory.
    const observations = join(temp, 'observations.json');
    writeFileSync(observations, JSON.stringify(go));
    const output = execFileSync(
      binary,
      ['source_add_tree_nodes_shares_occupied_aligned_port', '--nocapture'],
      {
        encoding: 'utf8',
        env: {
          ...process.env,
          TALA_SOURCE_OVG_TREE_TRACE: '1',
          TALA_SOURCE_OVG_OCCUPIED_TREE_OBSERVATIONS: observations,
        },
      }
    );
    assert.deepEqual(records(output.split('\n')), go);
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}
console.log('[' + go.map((record) => JSON.stringify(record)).join(',\n') + ']');
