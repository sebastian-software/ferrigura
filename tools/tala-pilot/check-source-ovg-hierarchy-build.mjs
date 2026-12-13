// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_OVG_HIERARCHY_BUILD ';
const records = (lines) =>
  lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
const cases = records(
  await observeSourceTest(checkout, {
    observer: 'trace-source-ovg-hierarchy-build-test.go.txt',
    packageName: 'routing',
    testPattern: '^TestFerriguraSourceOvgHierarchyBuild$',
  })
);
assert.equal(cases.length, 16);
const directory = mkdtempSync(join(tmpdir(), 'tala-source-ovg-hierarchy-build-'));
try {
  const input = join(directory, 'cases.json');
  writeFileSync(input, JSON.stringify(cases.map(({ input }) => input)));
  const output = execFileSync(
    resolve(nativeTests),
    ['source_ovg_hierarchy_build_matches_pinned_go', '--nocapture', '--ignored'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_OVG_HIERARCHY_BUILD_INPUTS: input },
      maxBuffer: 16_000_000,
    }
  );
  const actual = records(output.split('\n'));
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index].work, expected.work, `${name} work`);
    assert.deepEqual(actual[index].restored, expected.restored, `${name} restored bodies`);
    assert.deepEqual(actual[index].trace, expected.trace, `${name} ordered visibility graph`);
  }
} finally {
  rmSync(directory, { recursive: true, force: true });
}
console.log(
  `Matched ${cases.length} pinned Go hierarchy builds including ports, rank lanes, resource limits and axis restoration.`
);
