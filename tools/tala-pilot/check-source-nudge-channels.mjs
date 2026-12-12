// Compare the source pipeline's guarded channel nudge with the pinned Go oracle.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the native probe.');
const root = resolve(checkout);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 32_000_000, cwd: root };
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin && execFileSync('git', ['rev-parse', 'HEAD'], options).trim() === pin);
const scratch = await mkdtemp(join(tmpdir(), 'tala-nudge-'));
try {
  const engine = 'd2layouts/d2talalayout/internal/engine';
  const routing = 'd2layouts/d2talalayout/internal/routing';
  const labeling = 'd2layouts/d2talalayout/internal/labeling';
  const source = join(root, routing, 'route_stage_guard.go');
  const original = await readFile(source, 'utf8');
  const at = '\treturn runAtomicRouteStageWithGuard(g, extraEdges, guard, fn)';
  assert.equal(original.split(at).length, 2);
  const patched = join(scratch, 'route_stage_guard.go');
  await writeFile(
    patched,
    original.replace(
      at,
      `
    if observer, ok := ctx.(interface{ ChannelWork(uint64) }); ok && location == "NudgeChannels" {
      defer func() { observer.ChannelWork(guard.used) }()
    }
    ` + at
    )
  );
  const files = [
    [routing, 'ferrigura_nudge_test.go', 'trace-source-nudge-test.go.txt'],
    [routing, 'ferrigura_nudge_observer.go', 'trace-source-nudge-observer.go.txt'],
    [engine, 'ferrigura_nudge_routed_test.go', 'trace-source-nudge-engine-test.go.txt'],
    [labeling, 'ferrigura_nudge_label_fixture.go', 'trace-source-place-labels-observer.go.txt'],
  ];
  const replacements = { [source]: patched };
  for (const [owner, filename, fixture] of files) {
    const stem = join(scratch, filename);
    await copyFile(new URL(fixture, import.meta.url), stem);
    replacements[join(root, owner, filename)] = stem;
  }
  const overlay = join(scratch, 'overlay.json');
  await writeFile(overlay, JSON.stringify({ Replace: replacements }));
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^(TestPilotSourceNudge.*|TestNudgeChannels.*|TestChannel.*)$',
      '-v',
      `./${routing}`,
      `./${engine}`,
    ],
    { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const marker = 'TALA_SOURCE_NUDGE ';
  const lines = go.stdout.split('\n');
  assert.equal(
    go.status,
    0,
    go.stderr + lines.filter((line) => !line.startsWith(marker)).join('\n')
  );
  const cases = lines
    .filter((line) => line.startsWith(marker))
    .map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(cases.length, 105);
  const square = cases.find(({ name }) => name === 'square');
  assert.equal(square.input.fixture.graph.edges[0].route[1].x, 120);
  assert.equal(square.expected.routes[0][1][0], '4068fffffec00000');
  const nativeInput = join(scratch, 'native.json');
  await writeFile(nativeInput, JSON.stringify(cases.map(({ input }) => input)));
  const output = execFileSync(
    resolve(native),
    ['source_nudge_matches_pinned_go', '--nocapture', '--ignored'],
    {
      ...options,
      env: { ...process.env, TALA_SOURCE_NUDGE_INPUT: nativeInput },
    }
  );
  const results = output
    .split('\n')
    .filter((line) => line.startsWith(marker))
    .map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(results.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(results[index], expected, name);
  }
  console.log(
    `Matched ${cases.length} pinned NudgeEdgeChannels paths, backing, work and cancellation checkpoints.`
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
