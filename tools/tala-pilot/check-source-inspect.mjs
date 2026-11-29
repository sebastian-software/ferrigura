// Compare the shared arena's positioned diagnostics with the pinned Go source.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [checkout, native] = process.argv.slice(2);
assert(checkout && native, 'Pass the pinned D2 checkout and the native probe.');
const root = resolve(checkout);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 24_000_000, cwd: root };
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin && execFileSync('git', ['rev-parse', 'HEAD'], options).trim() === pin);

const scratch = await mkdtemp(join(tmpdir(), 'tala-inspect-'));
try {
  const quality = 'd2layouts/d2talalayout/internal/quality';
  const labeling = 'd2layouts/d2talalayout/internal/labeling';
  const observer = join(scratch, 'inspection_test.go');
  const fixture = join(scratch, 'label_fixture.go');
  await copyFile(new URL('trace-source-inspect-test.go.txt', import.meta.url), observer);
  await copyFile(new URL('trace-source-place-labels-observer.go.txt', import.meta.url), fixture);
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [join(root, quality, 'ferrigura_source_inspection_test.go')]: observer,
        [join(root, labeling, 'ferrigura_source_inspection_label_fixture.go')]: fixture,
      },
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
      '^(TestPilotSourceInspect|TestInspectFindsRepairTriggersWithoutChangingLegacyScore|TestInspectRejectsCancellationBeforeWork|TestInteriorCrossingsDistinguishForksFromThroughCrossings)$',
      '-v',
      `./${quality}`,
    ],
    { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const marker = 'TALA_SOURCE_INSPECT ';
  const lines = go.stdout.split('\n');
  assert.equal(
    go.status,
    0,
    go.stderr + lines.filter((line) => !line.startsWith(marker)).join('\n')
  );
  const cases = lines
    .filter((line) => line.startsWith(marker))
    .map((line) => JSON.parse(line.slice(marker.length)));
  assert.equal(cases.length, 64);
  const results = JSON.parse(
    execFileSync(resolve(native), ['--source-inspect'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(results.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(results[index], expected, name);
  }
  console.log(
    `Matched ${cases.length} pinned Inspect metrics, work, errors and cancellation checkpoints.`
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
