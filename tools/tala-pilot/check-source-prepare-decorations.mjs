// Compare label initialization and spacing with the pinned Go Prepare stage.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: { d2: { type: 'string' }, rust: { type: 'string' } },
});
assert(values.d2 && values.rust, 'Pass --d2 and --rust.');
const root = resolve(values.d2);
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin, 'The Go reference must declare a D2 pin.');
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);

const temp = await mkdtemp(join(tmpdir(), 'tala-source-prepare-decorations-'));
try {
  const observer = join(temp, 'trace_test.go');
  await copyFile(
    new URL('trace-source-prepare-decorations-test.go.txt', import.meta.url),
    observer
  );
  const packageName = 'd2layouts/d2talalayout/internal/placement';
  const overlay = join(temp, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: { [join(root, packageName, 'pilot_prepare_decorations_test.go')]: observer },
    })
  );
  const observed = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^TestPilotSourcePrepareDecorations$',
      '-v',
      `./${packageName}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_PREPARE_DECORATIONS ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 122);
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-prepare-decorations'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  console.log(`${cases.length} caption position and spacing comparisons matched Go.`);
} finally {
  await rm(temp, { recursive: true, force: true });
}
