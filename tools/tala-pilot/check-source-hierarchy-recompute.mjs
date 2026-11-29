// Compare actual hierarchy recomputation and direction handling against pinned Go.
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

const scratch = await mkdtemp(join(tmpdir(), 'tala-source-hierarchy-recompute-'));
try {
  const scope = 'd2layouts/d2talalayout/internal/hierarchy';
  const tests = [
    'TestPilotSourceHierarchyRecompute',
    'TestAssignNodeHierarchyRecomputesContainerMembership',
    'TestHierarchyRespectsSourceArrowDirection',
  ];
  const probe = join(scratch, 'recompute_test.go');
  await copyFile(new URL('trace-source-hierarchy-recompute-test.go.txt', import.meta.url), probe);
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: { [join(root, scope, 'pilot_source_hierarchy_recompute_test.go')]: probe },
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
  const prefix = 'TALA_SOURCE_HIERARCHY_RECOMPUTE ';
  const captured = JSON.parse(
    output
      .split('\n')
      .find((line) => line.startsWith(prefix))
      .slice(prefix.length)
  );
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-hierarchy-recompute'], {
      ...options,
      input: '',
      stdio: ['pipe', 'pipe', 'pipe'],
    })
  );
  if (oracle) await writeFile(resolve(oracle), JSON.stringify({ captured, actual }));
  assert.deepEqual(actual, captured);
  console.log('Both container membership passes and the source-directed DAG match stock Go.');
} finally {
  await rm(scratch, { recursive: true, force: true });
}
