// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and native test executable.');
const prefix = 'TALA_SOURCE_MOVE_POINT_ALIAS ';
const receipts = (lines) =>
  lines.flatMap((line) => {
    const offset = line.indexOf(prefix);
    return offset < 0 ? [] : [line.slice(offset + prefix.length)];
  });

const expected = receipts(
  await observeSourceTest(checkout, {
    observer: 'trace-source-sized-move-test.go.txt',
    packageName: 'placement',
    testPattern: '^TestFerriguraOptimizerSharedPointRollback$',
  })
);
assert.equal(expected.length, 4);
const actual = execFileSync(
  resolve(nativeTests),
  ['source_optimizer_preserves_shared_point_during_translation_and_rollback', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000 }
);
assert.deepEqual(receipts(actual.split('\n')), expected);
console.log(
  'Matched four live shared-position translations and atomic rollback checkpoints against pinned Go.'
);
