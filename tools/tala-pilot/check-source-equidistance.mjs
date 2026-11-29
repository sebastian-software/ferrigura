// Observe the stage's two independent work guards without mutating the D2 checkout.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const upstream = resolve(checkout);
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: upstream }).trim(), pin);

const temporary = await mkdtemp(join(tmpdir(), 'tala-source-equidistance-'));
try {
  const placement = 'd2layouts/d2talalayout/internal/placement';
  const tests = join(temporary, 'equidistance_witness_test.go');
  await copyFile(new URL('trace-source-equidistance-test.go.txt', import.meta.url), tests);
  const replacements = { [join(upstream, placement, 'pilot_source_equidistance_test.go')]: tests };
  for (const [file, anchor, observer] of [
    [
      'equidistance.go',
      'scores := placementcost.NewEdgeLengthSession',
      'observeSourceEqWork(ctx, "reach", reachabilityGuard.Used())',
    ],
    [
      'types.go',
      'snapshots := make([]nodePositionSnapshot',
      'observeSourceEqWork(ctx, "position", guard.Used())',
    ],
  ]) {
    const source = join(upstream, placement, file);
    const original = await readFile(source, 'utf8');
    assert.equal(original.split(anchor).length, 2, file);
    const patched = join(temporary, file);
    let instrumented = original.replace(anchor, `defer func() { ${observer} }()\n\t${anchor}`);
    if (file === 'equidistance.go') {
      const committed = '\treturn true, nil\n}';
      assert.equal(instrumented.split(committed).length, 2);
      instrumented = instrumented.replace(committed, '\tobserveSourceEqCommit(ctx)\n' + committed);
    }
    await writeFile(patched, instrumented);
    replacements[source] = patched;
  }
  const overlay = join(temporary, 'overlay.json');
  await writeFile(overlay, JSON.stringify({ Replace: replacements }));
  const prefix = 'TALA_SOURCE_EQUIDISTANCE ';
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^Test(PilotSourceEquidistance|EquidistanceDoesNotReportAlreadyCenteredNodeAsMoved|EquidistanceMidReachabilityCancellationIsAtomic)$',
      '-v',
      `./${placement}`,
    ],
    { ...options, cwd: upstream, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const lines = go.stdout.split('\n');
  assert.equal(
    go.status,
    0,
    go.stderr + lines.filter((line) => !line.startsWith(prefix)).join('\n')
  );
  const cases = lines.flatMap((line) =>
    line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []
  );
  assert.equal(cases.length, 59);
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-equidistance'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  const interrupted = cases.find(({ name }) => name === 'named-mid-reachability-cancellation');
  assert(interrupted);
  assert.equal(interrupted.expected.reachWork, 64);
  assert.equal(interrupted.expected.status, 'cancelled');
  assert(cases.some(({ name, expected }) => name === 'connected-near' && expected.changed));
  assert(cases.some(({ expected }) => expected.status === 'limit'));
  assert(
    cases.some(({ expected, commits }) => expected.status === 'cancelled' && commits > 0),
    'The cancellation matrix must include a successful earlier candidate.'
  );
  console.log(`Pinned mid-reach cancellation stopped on poll ${interrupted.input.cancelAt}.`);
  console.log(
    `Matched ${cases.length} source Equidistance layouts, guarded work, polls, and rollback checkpoints.`
  );
} finally {
  await rm(temporary, { recursive: true, force: true });
}
