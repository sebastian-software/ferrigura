// Pins the native snapshot fixtures to work counts observed in unmodified Go functions.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const checkout = process.argv[2];
assert(checkout, 'Pass the pinned D2 checkout.');
const root = resolve(checkout);
const build = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(build)?.[1];
assert(pin, 'The Go reference must declare a D2 pin.');
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000, cwd: root };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], options).trim(), pin);

const temp = await mkdtemp(join(tmpdir(), 'tala-source-topology-snapshot-'));
try {
  const observer = join(temp, 'trace_test.go');
  await copyFile(new URL('trace-source-topology-snapshot-test.go.txt', import.meta.url), observer);
  const packageName = 'd2layouts/d2talalayout/internal/layoutgraph';
  const overlay = join(temp, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: { [join(root, packageName, 'source_snapshot_observer_test.go')]: observer },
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
      '^TestPilotSourceTopologySnapshot$',
      '-v',
      `./${packageName}`,
    ],
    { ...options, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const expected = [];
  for (const [capacity, total, capture, charge] of [
    [5, 147, [64, 128, 147, 147], [64, 147, 147, 147]],
    [520, 662, [64, 128, 192, 256, 320, 384, 448, 512, 576, 640, 662, 662], [64, 662, 662, 662]],
  ]) {
    expected.push(`TALA_SOURCE_SNAPSHOT capacity=${capacity} units=${total} checked=${total + 2}`);
    for (const [bulk, polls] of [
      [false, capture],
      [true, charge],
    ]) {
      polls.forEach((units, index) => {
        expected.push(
          `TALA_SOURCE_SNAPSHOT_POLL capacity=${capacity} charge=${bulk} poll=${index + 2} units=${units}`
        );
      });
    }
    if (capacity === 5) expected.push('TALA_SOURCE_SNAPSHOT_ROLLBACK exact');
  }
  assert.deepEqual(
    output.split('\n').filter((line) => line.startsWith('TALA_SOURCE_SNAPSHOT')),
    expected
  );
  console.log('Go matched the snapshot fixtures at 813 work limits and 24 cancellation polls.');
} finally {
  await rm(temp, { recursive: true, force: true });
}
