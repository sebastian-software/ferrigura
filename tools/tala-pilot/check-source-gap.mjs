// Compare the source gap normalization and its single-node operation with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    d2: { type: 'string' },
    rust: { type: 'string' },
    oracle: { type: 'string' },
  },
});
assert(values.d2 && values.rust, 'Pass --d2 and --rust.');
const root = resolve(values.d2);
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);
const temporary = await mkdtemp(join(tmpdir(), 'tala-source-gap-'));
try {
  const placement = 'd2layouts/d2talalayout/internal/placement';
  const trace = join(temporary, 'gap_test.go');
  const overlay = join(temporary, 'overlay.json');
  await copyFile(new URL('trace-source-gap-test.go.txt', import.meta.url), trace);
  await writeFile(
    overlay,
    JSON.stringify({ Replace: { [join(root, placement, 'pilot_gap_test.go')]: trace } })
  );
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^TestPilotSourceGap$',
      '-v',
      `./${placement}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const prefix = 'TALA_SOURCE_GAP ';
  assert.equal(
    go.status,
    0,
    `${go.stderr}${go.stdout
      .split('\n')
      .filter((line) => !line.startsWith(prefix))
      .join('\n')}`
  );
  const cases = go.stdout
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert(cases.length > 100, 'No direct source gap comparisons found.');
  if (values.oracle) await writeFile(resolve(values.oracle), `${JSON.stringify(cases)}\n`);
  const rust = execFileSync(resolve(values.rust), ['--source-gap'], {
    ...options,
    input: JSON.stringify(cases.map(({ input }) => input)),
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  const actual = JSON.parse(rust);
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  console.log(
    `${cases.length} source gap comparisons matched pinned Go body and inner-box bits, routes, scores, memo state, work and polls.`
  );
} finally {
  await rm(temporary, { recursive: true, force: true });
}
