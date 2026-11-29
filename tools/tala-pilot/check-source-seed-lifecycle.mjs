import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, mode] = process.argv.slice(2);
assert(d2 && (mode === undefined || mode === '--write'), 'Pass the pinned D2 checkout.');
const prefix = 'TALA_SEED_LIFECYCLE ';
const lines = await observeSourceTest(d2, {
  observer: 'trace-source-seed-lifecycle-test.go.txt',
  testPattern:
    '^(TestEvaluateSeedAcceptsUnmodifiedEngineConstraintOutputs|TestSeedResultLifecycle|TestApplySeedResultCancellationLeavesD2GraphUnchanged|TestCloneSeedInputIsIndependent|TestRunSeedLeavesInputUnchanged|TestPilotSourceSeedLifecycle)$',
});
const rows = lines.filter((line) => line.startsWith(prefix));
assert.equal(rows.length, 1);
const actual = JSON.parse(rows[0].slice(prefix.length));
const expected = new URL(
  '../../crates/ferrigura-tala/src/source_engine/authored_edges/positioned/layout/pinned-seed-lifecycle.json',
  import.meta.url
);
if (mode === '--write') {
  await writeFile(expected, JSON.stringify(actual, null, 2) + '\n');
} else {
  assert.deepEqual(actual, JSON.parse(await readFile(expected, 'utf8')));
}
console.log('The original seed lifecycle tests and pinned Go observation pass.');
