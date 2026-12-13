// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_OVG_BUILD ';
const records = (
  await observeSourceTest(checkout, {
    observer: 'trace-source-ovg-build-test.go.txt',
    packageName: 'routing',
    testPattern: '^TestPilotCompletedOVG$',
  })
).filter((line) => line.startsWith(prefix));
assert.equal(records.length, 1);
const cases = JSON.parse(records[0].slice(prefix.length));
assert.equal(cases.length, 5);
const directory = mkdtempSync(join(tmpdir(), 'tala-source-ovg-build-'));
try {
  const input = join(directory, 'cases.json');
  writeFileSync(input, JSON.stringify(cases));
  const output = execFileSync(
    resolve(nativeTests),
    ['complete_source_ovg_matches_pinned_go', '--nocapture', '--ignored'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_OVG_BUILD_CASES: input },
    }
  );
  assert.match(output, /verified complete Go visibility graph cases/);
} finally {
  rmSync(directory, { recursive: true, force: true });
}
console.log(
  `Matched ${cases.length} pinned Go visibility graph builds, including vertex and distance bits and resource limits.`
);
