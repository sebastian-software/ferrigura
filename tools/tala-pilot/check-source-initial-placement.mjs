// Compare the local grid and hidden geometry with pinned Go.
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

const temp = await mkdtemp(join(tmpdir(), 'tala-source-initial-placement-'));
try {
  const placement = 'd2layouts/d2talalayout/internal/placement';
  const sources = [
    ['trace-source-container-padding-test.go.txt', 'pilot_source_padding_test.go'],
    ['trace-source-initial-placement-test.go.txt', 'pilot_source_initial_placement_test.go'],
  ];
  const replacement = await Promise.all(
    sources.map(async ([file, target]) => {
      const destination = join(temp, target);
      await copyFile(new URL(file, import.meta.url), destination);
      return [join(root, placement, target), destination];
    })
  );
  const overlay = join(temp, 'overlay.json');
  await writeFile(overlay, JSON.stringify({ Replace: Object.fromEntries(replacement) }));
  const observed = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^TestPilotSourceInitialPlacement$',
      '-v',
      `./${placement}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_INITIAL_SCOPE ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 24);
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-placement-initial'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  assert(cases.find(({ name }) => name === 'ordinary_cycle/2').expected.byGraphDistance);
  assert(!cases.find(({ name }) => name === 'one_fixed/2').expected.byGraphDistance);
  assert(cases.find(({ name }) => name === 'fixed_exhausted/2').expected.failed);
  console.log(`${cases.length} local initialization and nested geometry checkpoints match Go.`);
} finally {
  await rm(temp, { recursive: true, force: true });
}
