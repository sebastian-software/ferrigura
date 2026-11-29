import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-near-owner-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestPlaceNodesPostSplitFailureRestoresNearOnlyExternalOwner$',
  sourceHooks: {
    'cancellation_test.go': (source) => {
      const verifyOwner = 'if external.Graph != owner {';
      assert.equal(source.split(verifyOwner).length, 3);
      return source.replaceAll(
        verifyOwner,
        'emitFerriguraNearOwner(t.Name(), ctx.mutationChecks, external.Graph == owner)\n\t\t' +
          verifyOwner
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['post_split_near_only_owner_is_restored_on_cancellation_and_unwind', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_NEAR_OWNER '));
const expected = receipts(go);
assert.equal(expected.length, 2);
assert.deepEqual(receipts(rust), expected);
console.log(
  'Matched both original post-split failure modes and exact Near-only ownership rollback.'
);
