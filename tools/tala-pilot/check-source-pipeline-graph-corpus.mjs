import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { access, readdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { isDeepStrictEqual } from 'node:util';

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
  try {
    const value = execFileSync(resolve(binary), ['--source-pipeline-graph'], {
      encoding: 'utf8', input: `{"graph":${input},"seed":123}`,
      timeout: 180_000, maxBuffer: 16_000_000,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    const actual = parseGraph(value);
    if (isDeepStrictEqual(actual, expected)) {
      results.push({ name, status: 'ok' });
    } else {
      results.push({ name, status: 'different', ...findDifferences(actual, expected) });
    }
  } catch (error) {
    results.push({
      name, status: 'failed',
      error: String(error.stderr || error.message).trim().split('\n').slice(0, 4).join('\n'),
    });
  }
}
assert(results.length > 0, 'No pinned source engine fixtures found');
const exact = results.filter(({ status }) => status === 'ok').length;
const report = { exact, total: results.length, results };
if (reportPath) await writeFile(resolve(reportPath), JSON.stringify(report, null, 2) + '\n');
console.log(`${exact}/${results.length} original engine pipeline golden graphs match.`);
for (const row of results.filter(({ status }) => status !== 'ok')) {
  console.log(`${row.name}: ${row.error ?? `${row.fields} fields, first at ${row.first[0]?.path}`}`);
}
process.exitCode = exact === results.length ? 0 : 1;
