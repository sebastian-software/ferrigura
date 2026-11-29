// Compare selected branch reassignment, including route backings, with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { isDeepStrictEqual, parseArgs } from 'node:util';

const {
  values: { d2, rust, oracle },
} = parseArgs({
  options: {
    d2: { type: 'string' },
    rust: { type: 'string' },
    oracle: { type: 'string' },
  },
});
assert(d2 && rust, 'Pass --d2 and --rust.');
const root = resolve(d2);
const build = await readFile(new URL('./reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(build)?.[1];
const options = { encoding: 'utf8', timeout: 120_000, maxBuffer: 24_000_000 };
const goOptions = { ...options, cwd: root };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], goOptions).trim(), pin);
assert.equal(
  execFileSync('git', ['status', '--porcelain', '--untracked-files=all'], goOptions),
  ''
);

const scratch = await mkdtemp(join(tmpdir(), 'tala-source-branch-slots-'));
try {
  const probe = join(scratch, 'branch_slots_test.go');
  await copyFile(new URL('trace-source-branch-slots-test.go.txt', import.meta.url), probe);
  const overlay = join(scratch, 'overlay.json');
  const scope = 'd2layouts/d2talalayout';
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [join(root, scope, 'pilot_source_branch_slots_test.go')]: probe,
      },
    })
  );
  const checks = [
    'TestPilotSourceBranchSlots',
    'TestBranchSlotsPreserveAuthoredPathDirection',
    'TestAppendingEquivalentHierarchyBranchesPreservesOrder',
    'TestBranchOrderPreservesRoutedGeometry',
    'TestBranchSlotsKeepAuthoredObjectsAndEdges',
  ];
  const go = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      `^(${checks.join('|')})$`,
      '-v',
      `./${scope}`,
    ],
    { ...goOptions, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_BRANCH_SLOTS ';
  const rows = go
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert(rows.length >= 75, 'Source branch witnesses are missing.');
  const preserveSignedZero = (_, raw) => (Object.is(raw, -0) ? JSON.rawJSON('-0.0') : raw);
  const results = JSON.parse(
    execFileSync(resolve(rust), ['--source-branch-slots'], {
      ...options,
      input: JSON.stringify(
        rows.map(({ input }) => input),
        preserveSignedZero
      ),
    })
  );
  assert.equal(results.length, rows.length);
  if (oracle)
    await writeFile(resolve(oracle), JSON.stringify({ rows, results }, preserveSignedZero));
  const mismatches = rows.flatMap(({ name, expected }, i) => {
    const differences = Object.keys(expected).filter(
      (key) => !isDeepStrictEqual(results[i][key], expected[key])
    );
    return differences.length ? [`${name}: ${differences.join(', ')}`] : [];
  });
  assert.deepEqual(mismatches, []);
  const changed = results.filter(({ routes }) =>
    routes.some(({ originalEdge }, slot) => originalEdge !== slot)
  ).length;
  console.log(
    `${rows.length} source branch comparisons match pinned Go position/route identities, bits and cancellation polls (${changed} rearranged).`
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
