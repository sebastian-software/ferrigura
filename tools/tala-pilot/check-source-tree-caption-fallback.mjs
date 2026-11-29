// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the native test executable.');
const captionPrefix = 'TALA_SOURCE_TREE_CAPTION ';
const treePrefix = 'TALA_SOURCE_ANNOTATED_TREE ';
const records = (lines, prefix) =>
  lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));

const source = await observeSourceTest(checkout, {
  observer: 'trace-source-tree-caption-fallback-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestFerriguraSource(TreeCaptionFallback|AnnotatedTreeBudget)$',
});
const cases = records(source, captionPrefix);
assert.equal(cases.length, 141);
assert(
  cases.some(({ expected }) => expected[1][1]),
  'Expected a source opposing-caption veto.'
);
const [tree] = records(source, treePrefix);
assert(tree, 'Missing the actual stock tree fallback receipt.');
const temp = mkdtempSync(join(tmpdir(), 'tala-source-tree-caption-fallback-'));
try {
  const input = join(temp, 'cases.json');
  writeFileSync(input, JSON.stringify(cases.map(({ input }) => input)));
  const output = execFileSync(
    resolve(nativeTests),
    ['source_tree_caption_checks_match_pinned_go', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_TREE_CAPTION_INPUT: input },
      maxBuffer: 16_000_000,
    }
  );
  const actual = records(output.split('\n'), captionPrefix);
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }

  const named = execFileSync(
    resolve(nativeTests),
    ['source_annotated_tree_keeps_ready_routes_when_alternates_exhaust', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_SOURCE_ANNOTATED_TREE_TRACE: '1' },
    }
  );
  const [receipt] = records(named.split('\n'), treePrefix);
  assert.deepEqual(receipt, {
    ...tree,
    ports: tree.points.map((points, index) => [index, [points[0], points.at(-1)]]),
    flavor: '',
    distance: null,
  });
} finally {
  rmSync(temp, { recursive: true, force: true });
}
console.log(
  `Matched ${cases.length} source caption checks and the complete annotated tree budget case.`
);
