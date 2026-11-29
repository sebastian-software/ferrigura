// Trace actual BinPack classification without changing any packing decisions.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, binary] = process.argv.slice(2);
const lines = await observeSourceTest(checkout, {
  observer: 'trace-source-packing-membership-test.go.txt',
  packageName: 'packing',
  testPattern: '^TestFerriguraSourcePackingMembership$',
  sourceHooks: {
    'binpack.go': (source) => {
      const start = '\t// For this container level, split subgraphs';
      const finish = '\tif len(containedSubgraphs) == 0 {';
      assert.equal(source.split(start).length, 2);
      assert.equal(source.split(finish).length, 2);
      return source
        .replace(start, '\tferriguraPackingStart[root] = guard.Used()\n' + start)
        .replace(
          finish,
          '\tferriguraPackingMembershipTrace(root, edgesPlaced, fixedNodesSubgraph, crossContainerSubgraphs, containedSubgraphs, guard.Used())\n' +
            finish
        );
    },
  },
});
const prefix = 'FERRIGURA_PACK_MEMBERSHIP ';
const go = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(go.length, 30);
if (binary) {
  const output = execFileSync(
    binary,
    ['source_packing_membership_matches_pinned_go', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_PACKING_TRACE: '1' },
    }
  );
  const rust = output
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.deepEqual(rust, go);
}
console.log(JSON.stringify(go, null, 2));
