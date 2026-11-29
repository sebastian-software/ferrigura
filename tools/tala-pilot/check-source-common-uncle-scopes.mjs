// Observe the common-uncle input of the pinned Go orthogonal placer.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [source, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(source && rust, 'usage: node check-source-common-uncle-scopes.mjs <D2 checkout> <Rust>');
const pin = 'b463ea5d47272f4da6e1e08012dbb15a6a4dbcde';
assert.equal(
  execFileSync('git', ['rev-parse', 'HEAD'], { cwd: source, encoding: 'utf8' }).trim(),
  pin
);

const late = [
  ['Late', null],
  ['Early', null],
  ['A', null],
  ['B', null],
  ['Leader', 'Early'],
  ['X', 'Late'],
  ['Y', 'Late'],
  ['Z', 'Late'],
];
const tie = [
  ['Leader', 'A'],
  ['X', 'B'],
  ['X', 'A'],
  ['X', 'B'],
  ['Y', 'B'],
  ['Z', 'A'],
  ['X', 'Y'],
  ['Y', 'Z'],
];
const largest = [
  ['Leader', 'A'],
  ['X', 'B'],
  ['Y', 'B'],
  ['X', 'A'],
  ['Y', 'A'],
  ['Z', 'A'],
  ['X', 'Y'],
  ['Y', 'Z'],
];
const inputs = [
  [late, tie],
  [late, largest],
  [[['Outer', null], ...late.map(([node, parent]) => [node, parent ?? 'Outer'])], tie],
  [
    [
      ['X', null],
      ['Y', null],
    ],
    [['X', 'Y']],
  ],
].map(([nodes, edges]) => ({
  nodes: nodes.map(([id, parentId]) => ({
    id,
    parentId,
    isGroup: nodes.some(([, parent]) => parent === id),
    shape: 'rect',
    width: 80,
    height: 60,
    label: '',
    labelWidth: 0,
    labelHeight: 0,
  })),
  edges: edges.map(([source, target], slot) => ({
    id: String(slot),
    source,
    target,
    sourceArrow: false,
    targetArrow: true,
    label: '',
    labelWidth: 0,
    labelHeight: 0,
  })),
}));

const scratch = mkdtempSync(join(tmpdir(), 'tala-common-uncle-scopes-'));
const pkg = 'd2layouts/d2talalayout/internal/placement';
try {
  const original = join(source, pkg, 'node_placement.go');
  const replacement = join(scratch, 'node_placement.go');
  const probe = join(scratch, 'common_uncle_scope_test.go');
  const input = join(scratch, 'inputs.json');
  const overlay = join(scratch, 'overlay.json');
  const anchor = '\tobstacles []geo.Box, seed ...int64) error {\n';
  const text = readFileSync(original, 'utf8');
  assert.equal(text.split(anchor).length, 2, 'source observer hook');
  writeFileSync(
    replacement,
    text.replace(anchor, anchor + '\ttraceCommonUncleInput(ctx, root, subgraph)\n')
  );
  writeFileSync(
    probe,
    readFileSync(new URL('trace-source-common-uncle-scopes.go.txt', import.meta.url))
  );
  writeFileSync(input, JSON.stringify(inputs));
  writeFileSync(
    overlay,
    JSON.stringify({
      Replace: {
        [original]: replacement,
        [join(source, pkg, 'common_uncle_scope_test.go')]: probe,
      },
    })
  );
  const result = execFileSync(
    'go',
    [
      'test',
      '-overlay',
      overlay,
      '-mod=readonly',
      '-count=1',
      '-run',
      '^TestPilotSource(CommonUncleScopes|ExternalUncleAxis)$',
      '-v',
      `./${pkg}`,
    ],
    {
      cwd: source,
      env: { ...process.env, TALA_SOURCE_COMMON_UNCLES_PROBE: input },
      encoding: 'utf8',
      timeout: 60_000,
    }
  );
  const prefix = 'TALA_SOURCE_COMMON_UNCLE_SCOPES ';
  const expected = result
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(expected.length, inputs.length);
  assert.deepEqual(
    expected.map((scopes) => scopes.length),
    [1, 1, 1, 0]
  );
  for (const [index, graph] of inputs.entries()) {
    const actual = execFileSync(rust, ['--source-common-uncle-scopes'], {
      input: JSON.stringify(graph),
      encoding: 'utf8',
      timeout: 20_000,
    });
    assert.deepEqual(JSON.parse(actual), expected[index], `source fixture ${index}`);
  }
  assert(result.includes('--- PASS: TestPilotSourceExternalUncleAxis'));
  console.log(
    `Matched common-uncle inputs for ${expected.flat().length} live orthogonal scopes, an empty control, and four external sibling score fixtures.`
  );
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
