// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout, 'Pass the pinned Go checkout and the native test executable.');
const go = await observeSourceTest(checkout, {
  observer: 'trace-source-topology-backing-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestTopologyRollbackRestoresEveryExactSliceBacking$',
  sourceHooks: {
    'atomicity_p1_test.go': (code) => {
      const marker = 't.Fatal("edge route point value was not restored")\n\t}';
      assert.equal(code.split(marker).length, 2);
      return code.replace(
        marker,
        marker + '\n\tobserveFerriguraTopologyBacking(g, node, cluster, sequence, tree, edge)'
      );
    },
  },
});
const prefix = 'TALA_SOURCE_TOPOLOGY_BACKING ';
const receipts = (lines) =>
  lines
    .flatMap((line) => {
      const at = line.indexOf(prefix);
      return at < 0 ? [] : [JSON.parse(line.slice(at + prefix.length))];
    })
    .sort((left, right) => left[0].localeCompare(right[0]));
const expected = receipts(go);
assert.equal(expected.length, 9);
if (nativeTests) {
  const native = execFileSync(
    resolve(nativeTests),
    [
      'topology_rollback_restores_initialized_group_tree_hub_and_uncle_backings',
      '--nocapture',
      '--test-threads=1',
    ],
    { encoding: 'utf8', timeout: 60_000 }
  ).split('\n');
  assert.deepEqual(receipts(native), expected);
  console.log(
    'Matched the original topology rollback and all nine initialized backing inventories, including their shared object identities.'
  );
} else {
  console.log(JSON.stringify(expected));
}
