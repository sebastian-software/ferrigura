import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { access, readdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, binary, reportPath] = process.argv.slice(2);
assert(checkout && binary, 'Pass the pinned D2 checkout and native executable.');
const root = resolve(checkout);
const pinScript = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(pinScript)?.[1];
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8' }).trim(), pin);
const fixtures = join(root, 'd2layouts/d2talalayout/internal/testdata/layout');
const dirs = (await readdir(fixtures, { withFileTypes: true }))
  .filter((entry) => entry.isDirectory()).map((entry) => entry.name).sort();
const exists = async (path) => access(path).then(() => true, () => false);

function parseGraph(text) {
  return JSON.parse(text, (_key, value, context) => {
    if (typeof value === 'number' && !Number.isSafeInteger(value)
        && /^-?\d+$/.test(context?.source ?? '')) {
      return { integer: context.source };
    }
    return value;
  });
}

function findDifferences(actual, expected) {
  let fields = 0;
  const first = [];
  function scan(a, e, path) {
    if (Object.is(a, e)) return;
    if (a && e && typeof a === 'object' && typeof e === 'object'
        && Array.isArray(a) === Array.isArray(e)) {
      for (const key of new Set([...Object.keys(e), ...Object.keys(a)])) {
        scan(a[key], e[key], [...path, key]);
      }
      return;
    }
    fields++;
    if (first.length < 6) first.push({ path: path.join('.'), actual: a, expected: e });
  }
  scan(actual, expected, []);
  return { fields, first };
}

function runCase(name, input, expected, seed) {
  try {
    const value = execFileSync(resolve(binary), ['--source-pipeline-graph'], {
      encoding: 'utf8', input: `{"graph":${input},"seed":${seed}}`,
      timeout: 180_000, maxBuffer: 16_000_000,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    const actual = parseGraph(value);
    if (isDeepStrictEqual(actual, expected)) {
      return { name, status: 'ok' };
    }
    return { name, status: 'different', ...findDifferences(actual, expected) };
  } catch (error) {
    return {
      name, status: 'failed',
      error: String(error.stderr || error.message).trim().split('\n').slice(0, 4).join('\n'),
    };
  }
}

const results = [];
for (const name of dirs) {
  const inputPath = join(fixtures, name, 'graph.input.json');
  const expectedPath = join(fixtures, name, 'graph.exp.json');
  const hasInput = await exists(inputPath);
  const hasExpected = await exists(expectedPath);
  if (!hasInput && !hasExpected) continue;
  assert(hasInput && hasExpected, `${name}: expected an input and a golden graph`);
  const input = await readFile(inputPath, 'utf8');
  const expected = parseGraph(await readFile(expectedPath, 'utf8'));
  results.push(runCase(name, input, expected, 123));
}

const seedReceipts = await observeSourceTest(root, {
  observer: 'trace-source-pipeline-seed-test.go.txt',
  packageName: 'engine',
  testPattern: '^TestLayoutOutputAcrossSeeds$',
  sourceHooks: {
    'layout_seed_regression_test.go': (source) => {
      const digest = 'digest := sha256.Sum256(output)';
      assert.equal(source.split(digest).length, 2);
      return source.replace(digest, 'emitFerriguraSeededGraph(tc.fixture, tc.seed, output)\n\t\t\t' + digest);
    },
  },
});
const seeded = [];
for (const line of seedReceipts) {
  const receipt = /^FERRIGURA_SEEDED_GRAPH (\S+) (-?\d+) (.+)$/.exec(line);
  if (!receipt) continue;
  const [, name, seed, graph] = receipt;
  assert(dirs.includes(name), `Unexpected original fixture ${name}`);
  const input = await readFile(join(fixtures, name, 'graph.input.json'), 'utf8');
  seeded.push(runCase(`${name}/${seed}`, input, parseGraph(graph), seed));
}
assert.equal(seeded.length, 12, 'Original fixture/seed combinations did not all run');
assert.equal(new Set(seeded.map(({ name }) => name)).size, seeded.length);
const regressionReceipts = await observeSourceTest(root, {
  observer: 'trace-source-pipeline-seed-test.go.txt',
  packageName: 'engine',
  testPattern: '^TestAutolayoutRegression$',
  sourceHooks: {
    'autolayout_test.go': (source) => {
      const check = 'if startGraph, err := readGraph(ctx, graphPath); err != nil {';
      assert.equal(source.split(check).length, 2);
      return source.replace(check, 'emitFerriguraRegressionGraph(t, ctx, filename, seed, g)\n\t\t\t\t' + check);
    },
  },
});
const regressions = [];
for (const line of regressionReceipts) {
  const receipt = /^FERRIGURA_REGRESSION_GRAPH ([\w-]+) (-?\d+) (.+)$/.exec(line);
  if (!receipt) continue;
  const [, name, seed, graph] = receipt;
  const input = await readFile(join(fixtures, '..', 'regression', `${name}.json`), 'utf8');
  regressions.push(runCase(name, input, parseGraph(graph), seed));
}
assert.equal(regressions.length, 18, 'Original Autolayout regression graph count changed');
assert.equal(new Set(regressions.map(({ name }) => name)).size, regressions.length);
regressions.sort((left, right) => left.name.localeCompare(right.name));

assert(results.length > 0, 'No pinned source engine fixtures found');
const exact = results.filter(({ status }) => status === 'ok').length;
const exactSeeds = seeded.filter(({ status }) => status === 'ok').length;
const exactRegressions = regressions.filter(({ status }) => status === 'ok').length;
const report = { exact, total: results.length, results, exactSeeds, seeded, exactRegressions, regressions };
if (reportPath) await writeFile(resolve(reportPath), JSON.stringify(report, null, 2) + '\n');
console.log(`${exact}/${results.length} original engine pipeline golden graphs match.`);
console.log(`${exactSeeds}/${seeded.length} original seeded engine fingerprints match.`);
console.log(`${exactRegressions}/${regressions.length} historical Autolayout regressions match their same-architecture Go output.`);
for (const row of [...results, ...seeded, ...regressions].filter(({ status }) => status !== 'ok')) {
  console.log(`${row.name}: ${row.error ?? `${row.fields} fields, first at ${row.first[0]?.path}`}`);
}
process.exitCode = exact === results.length && exactSeeds === seeded.length
  && exactRegressions === regressions.length ? 0 : 1;
