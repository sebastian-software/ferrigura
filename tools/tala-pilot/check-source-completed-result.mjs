// Differential between the pinned Go result validator and native GraphArena.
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
const options = { encoding: 'utf8', timeout: 75_000, maxBuffer: 24_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);
const temporary = await mkdtemp(join(tmpdir(), 'tala-source-seed-result-'));
try {
  const scope = 'd2layouts/d2talalayout';
  const original = join(root, scope, 'internal/quality/scoring.go');
  const source = await readFile(original, 'utf8');
  const needle =
    '\tscore, area, _, err := evaluateWithAreaLimit(ctx, graph, maxEvaluationWorkUnits)';
  assert.equal(source.split(needle).length, 2);
  const scoring = join(temporary, 'scoring.go');
  const test = join(temporary, 'result_test.go');
  await writeFile(
    scoring,
    source.replace(
      needle,
      `
    observer, observed := ctx.(interface { PilotEvaluationLimit() int64; PilotEvaluationObserve(int64) })
    workLimit := maxEvaluationWorkUnits
    if observed { workLimit = observer.PilotEvaluationLimit() }
    score, area, work, err := evaluateWithAreaLimit(ctx, graph, workLimit)
    if observed { observer.PilotEvaluationObserve(work) }
  `
    )
  );
  await copyFile(new URL('trace-source-completed-result-test.go.txt', import.meta.url), test);
  const overlay = join(temporary, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [original]: scoring,
        [join(root, scope, 'pilot_completed_result_test.go')]: test,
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
      '^TestPilotSourceCompletedSeedResult$',
      '-v',
      `./${scope}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const prefix = 'TALA_SOURCE_COMPLETED_RESULT ';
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
  assert(cases.length > 50, 'No completed seed comparisons found.');
  const stringify = (data) =>
    JSON.stringify(data, (_, raw) => (Object.is(raw, -0) ? JSON.rawJSON('-0.0') : raw));
  if (values.oracle) await writeFile(resolve(values.oracle), `${stringify(cases)}\n`);
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-completed-result'], {
      ...options,
      input: stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected, pollsAllowed }] of cases.entries()) {
    if (pollsAllowed) {
      assert(pollsAllowed.includes(actual[index].polls), name);
      assert.deepEqual(actual[index], { ...expected, polls: actual[index].polls }, name);
    } else {
      assert.deepEqual(actual[index], expected, name);
    }
  }
  console.log(
    `${cases.length} native completed results match pinned Go validity, exact score, consumed sequence edges, work and polls.`
  );
} finally {
  await rm(temporary, { recursive: true, force: true });
}
