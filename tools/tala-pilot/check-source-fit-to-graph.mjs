// Compare fitted dimensions and expanded fixed bounds with the pinned Go source.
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

const temp = await mkdtemp(join(tmpdir(), 'tala-source-fit-to-graph-'));
try {
  const internal = 'd2layouts/d2talalayout/internal';
  const overlay = join(temp, 'overlay.json');
  const files = [
    ['trace-source-container-padding-test.go.txt', 'placement/pilot_source_padding_test.go'],
    ['trace-source-fit-to-graph-test.go.txt', 'placement/pilot_source_fit_test.go'],
    ['trace-source-fit-bounds.go.txt', 'layoutgraph/pilot_source_fit_bounds.go'],
  ];
  const replacement = await Promise.all(
    files.map(async ([file, target], index) => {
      const destination = join(temp, `observer-${index}.go`);
      await copyFile(new URL(file, import.meta.url), destination);
      return [join(root, internal, target), destination];
    })
  );
  await writeFile(overlay, JSON.stringify({ Replace: Object.fromEntries(replacement) }));
  const observed = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^TestPilotSourceFitToGraph$',
      '-v',
      `./${internal}/placement`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_FRAME_FIT ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 801);
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-fit-to-graph'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  const outcome = (name) => actual[cases.findIndex((entry) => entry.name === name)];
  assert.equal(outcome('unplaced-content').failed, true);
  assert.equal(outcome('unplaced-excluded-narrow-child').failed, false);
  assert.equal(outcome('unplaced-excluded-wide-child').failed, true);
  assert.deepEqual(
    outcome('fixed-origin').regularBounds,
    outcome('body-edges-round').regularBounds
  );
  assert.notDeepEqual(
    outcome('fixed-origin').bounds.slice(0, 2),
    outcome('fixed-origin').regularBounds.slice(0, 2)
  );
  console.log(
    `${cases.length} source fit, inside placement, and nested synchronization comparisons matched Go at exact float bits.`
  );
} finally {
  await rm(temp, { recursive: true, force: true });
}
