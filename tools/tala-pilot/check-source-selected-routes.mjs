// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the native test executable.');
const prefix = 'TALA_SOURCE_SELECTED_ROUTES ';
const records = (lines) =>
  lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
const cases = records(
  await observeSourceTest(checkout, {
    observer: 'trace-source-selected-routes-test.go.txt',
    packageName: 'routing',
    testPattern: '^TestFerriguraSourceSelectedRoutes$',
  })
);
assert(cases.length > 100);
const temp = mkdtempSync(join(tmpdir(), 'tala-source-selected-routes-'));
try {
  const input = join(temp, 'cases.json');
  writeFileSync(input, JSON.stringify(cases.map(({ input }) => input)));
  const output = execFileSync(
    resolve(nativeTests),
    ['source_selected_routes_match_pinned_go', '--nocapture', '--ignored'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_SELECTED_ROUTES_INPUT: input },
      maxBuffer: 16_000_000,
    }
  );
  const actual = records(output.split('\n'));
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    for (const field of Object.keys(expected)) {
      assert.deepEqual(actual[index][field], expected[field], `${name} ${field}`);
    }
  }
} finally {
  rmSync(temp, { recursive: true, force: true });
}
console.log(
  `Matched ${cases.length} source selected-route preparations, including assignments, copies and work.`
);
