// Compare requested cluster geometry against the pinned Go optimization.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: { d2: { type: 'string' }, rust: { type: 'string' }, 'stage-oracle': { type: 'string' } },
});
assert(values.d2 && values.rust, 'Pass --d2 and --rust.');
const root = resolve(values.d2);
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);

const temporary = await mkdtemp(join(tmpdir(), 'tala-source-cluster-flip-'));
try {
  const path = 'd2layouts/d2talalayout/internal/placement';
  const original = join(root, path, 'cluster_optimization.go');
  const trace = join(temporary, 'cluster_flip_test.go');
  const fork = join(temporary, 'cluster_optimization.go');
  const overlay = join(temporary, 'overlay.json');
  await copyFile(new URL('trace-source-cluster-flip-test.go.txt', import.meta.url), trace);
  const source = await readFile(original, 'utf8');
  const vote = 'c.DesiredArrangement = desiredArrangement';
  const candidate = 'c.Container.PositionContainerChildren(true)\n\t\t\t}\n\t\t\treturn nil';
  assert.equal(source.split(vote).length, 2);
  assert.equal(source.split(candidate).length, 2);
  await writeFile(
    fork,
    source
      .replace(vote, `${vote}\n\tsourceClusterFlipPreference(ctx, c)`)
      .replace(
        candidate,
        candidate.replace(
          'return nil',
          'sourceClusterFlipCandidate(ctx, c, tryCenter)\n\t\t\treturn nil'
        )
      )
  );
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: { [original]: fork, [join(root, path, 'pilot_cluster_flip_test.go')]: trace },
    })
  );
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^TestPilotSourceClusterFlip(Stages)?$',
      '-v',
      `./${path}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const observed = go.stdout;
  assert.equal(
    go.status,
    0,
    `${go.stderr}${observed
      .split('\n')
      .filter((line) => !line.startsWith('TALA_SOURCE_CLUSTER'))
      .join('\n')}`
  );
  const stagePrefix = 'TALA_SOURCE_CLUSTER_FLIP_STAGE ';
  const stageCases = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(stagePrefix) ? [JSON.parse(line.slice(stagePrefix.length))] : []
    );
  assert.equal(stageCases.length, 440);
  if (values['stage-oracle']) {
    await writeFile(resolve(values['stage-oracle']), `${JSON.stringify(stageCases)}\n`);
  }
  const stage = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-cluster-flip-stage'], {
      ...options,
      input: JSON.stringify(stageCases.map(({ input }) => input)),
    })
  );
  assert.equal(stage.length, stageCases.length);
  for (const [index, { name, expected }] of stageCases.entries()) {
    assert.deepEqual(stage[index], expected, name);
  }
  const prefix = 'TALA_SOURCE_CLUSTER_FLIP ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-cluster-flip'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(cases.length, 35);
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  const candidates = cases.reduce((total, { expected }) => total + expected.candidates.length, 0);
  console.log(
    `${cases.length} source cluster votes and ${candidates} requested flip geometries matched Go.`
  );
  console.log(
    `${stageCases.length} completed source cluster flip outcomes matched Go geometry, work, polls and rollback.`
  );
} finally {
  await rm(temporary, { recursive: true, force: true });
}
