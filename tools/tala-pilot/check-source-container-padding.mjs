// Compare both ContainerPadding modes after the pinned Go Prepare stage.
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

const temp = await mkdtemp(join(tmpdir(), 'tala-source-container-padding-'));
try {
  const observer = join(temp, 'trace_test.go');
  await copyFile(
    new URL('trace-source-container-padding-test.go.txt', import.meta.url),
    observer
  );
  const packageName = 'd2layouts/d2talalayout/internal/placement';
  const overlay = join(temp, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: { [join(root, packageName, 'pilot_source_container_padding_test.go')]: observer },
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
      '^TestPilotSourceContainerPadding$',
      '-v',
      `./${packageName}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_CONTAINER_PADDING ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 260);
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-container-padding'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  const result = (name) => actual[cases.findIndex((entry) => entry.name === name)][1];
  assert.deepEqual(result('child-icon-position-0'), [
    [60, 60, 60, 60],
    [74, 74, 74, 74],
  ]);
  assert.deepEqual(result('centered-title-exact-gap'), [
    [115, 60, 5, 60],
    [115, 60, 5, 60],
  ]);
  assert.deepEqual(result('authored-gutters-plain'), [
    [20, 35, 20, 35],
    [20, 35, 20, 35],
  ]);
  assert.deepEqual(result('authored-gutters-border-child-label'), [
    [60, 60, 60, 60],
    [60, 60, 60, 60],
  ]);
  console.log(`${cases.length} prepared container spacing comparisons matched Go in both modes.`);
} finally {
  await rm(temp, { recursive: true, force: true });
}
