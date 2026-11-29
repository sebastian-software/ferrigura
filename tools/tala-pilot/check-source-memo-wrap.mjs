import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-memo-wrap-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestEvaluationOrderContainerMemoWrapAddsEntries$',
  sourceHooks: {
    'eval_order_test.go': (source) => {
      const check = 'if m.hits.wrap != hits+1 || geometryOf(container) != want {';
      assert.equal(source.split(check).length, 2);
      return source.replace(
        check,
        'emitFerriguraMemoWrap(preset, i, container, &m)\n\t\t\t' + check
      );
    },
  },
});
const native = execFileSync(
  resolve(tests),
  ['source_container_memo_wrap_retains_entries_when_storage_grows', '--nocapture'],
  { encoding: 'utf8', timeout: 30_000 }
).split('\n');

const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_MEMO_WRAP '));
const expected = receipts(go);
assert.equal(expected.length, 15);
assert.deepEqual(receipts(native), expected);
console.log('Matched all 15 original container memo insertions and repeated wraps.');
