// Compare the hierarchy stage's ownership and error outcomes against pinned Go.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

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
const options = { encoding: 'utf8', timeout: 120_000, maxBuffer: 4_000_000 };
const goOptions = {
  ...options,
  cwd: root,
  env: { ...process.env, GOFLAGS: '', GOWORK: 'off', GOTOOLCHAIN: 'local' },
};
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
assert.equal(
  execFileSync('git', ['rev-parse', 'HEAD'], goOptions).trim(),
  /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1]
);
assert.equal(
  execFileSync('git', ['status', '--porcelain', '--untracked-files=all'], goOptions),
  ''
);

const scratch = await mkdtemp(join(tmpdir(), 'tala-source-hierarchy-owners-'));
try {
  const scope = 'd2layouts/d2talalayout/internal/hierarchy';
  const tests = [
    'TestPilotSourceHierarchyOwners',
    'TestPlaceHierarchiesRestoresExternalNearOwnerOnSuccess',
    'TestPlaceHierarchyComponentRestoresExternalNearOwnerOnError',
    'TestPlaceHierarchyComponentRestoresExternalNearOwnerOnPanic',
    'TestPilotSourceHierarchyCancellationBoundaries',
    'TestAssignNodeHierarchyLateCancellationRollsBackAllComponents',
    'TestAssignNodeHierarchyRecomputeRollbackRestoresMembership',
    'TestPlaceHierarchiesLateCancellationRollsBackGeometryRoutesAndTopology',
  ];
  const probe = join(scratch, 'owners_test.go');
  await copyFile(new URL('trace-source-hierarchy-owners-test.go.txt', import.meta.url), probe);
  const atomicity = join(scratch, 'atomicity_test.go');
  await copyFile(
    new URL('trace-source-hierarchy-atomicity-test.go.txt', import.meta.url),
    atomicity
  );
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [join(root, scope, 'pilot_source_hierarchy_owners_test.go')]: probe,
        [join(root, scope, 'pilot_source_hierarchy_atomicity_test.go')]: atomicity,
      },
    })
  );
  const output = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      `^(${tests.join('|')})$`,
      '-v',
      `./${scope}`,
    ],
    goOptions
  );
  const prefix = 'TALA_SOURCE_HIERARCHY_OWNERS ';
  const captured = JSON.parse(
    output
      .split('\n')
      .find((line) => line.startsWith(prefix))
      .slice(prefix.length)
  );
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-hierarchy-owners'], {
      ...options,
      input: '',
      stdio: ['pipe', 'pipe', 'pipe'],
    })
  );
  assert.equal(captured.length, 4);
  if (oracle) await writeFile(resolve(oracle), JSON.stringify({ captured, actual }));
  assert.deepEqual(actual, captured);
  console.log('All four hierarchy owner transitions and outcomes match stock Go.');
  const boundaries = 'TALA_SOURCE_HIERARCHY_ATOMICITY ';
  assert.equal(
    output
      .split('\n')
      .find((line) => line.startsWith(boundaries))
      ?.slice(boundaries.length),
    '40,17,40'
  );
  console.log(
    'Stock Go hierarchy cancellation observes the three native rollback boundary polls (40, 17, 40).'
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
