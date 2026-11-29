// Compare the source graph fixture codec with pinned Go, including poll ordinals.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { isDeepStrictEqual, parseArgs } from 'node:util';

const { values: { d2, rust, oracle } } = parseArgs({ options: {
  d2: { type: 'string' }, rust: { type: 'string' }, oracle: { type: 'string' },
} });
assert(d2 && rust, 'Pass --d2 and --rust.');
const root = resolve(d2);
const build = await readFile(new URL('./reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(build)?.[1];
const options = { encoding: 'utf8', timeout: 120_000, maxBuffer: 32_000_000 };
const goOptions = { ...options, cwd: root };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], goOptions).trim(), pin);
assert.equal(execFileSync('git', ['status', '--porcelain', '--untracked-files=all'], goOptions), '');

const scratch = await mkdtemp(join(tmpdir(), 'tala-source-graph-json-'));
try {
  const probe = join(scratch, 'pilot_source_graph_json_test.go');
  await copyFile(new URL('trace-source-graph-json-test.go.txt', import.meta.url), probe);
  const overlay = join(scratch, 'overlay.json');
  const scope = 'd2layouts/d2talalayout/internal/graphjson';
  await writeFile(overlay, JSON.stringify({ Replace: { [join(root, scope, basename(probe))]: probe } }));
  const go = execFileSync('go', ['test', '-mod=readonly', '-count=1', `-overlay=${overlay}`, '-v', `./${scope}`], {
    ...goOptions, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' },
  });
  const prefix = 'TALA_SOURCE_GRAPH_JSON ';
  const rows = go.split('\n').filter((line) => line.startsWith(prefix)).map((line) => JSON.parse(line.slice(prefix.length)));
  assert(rows.length >= 85, 'Source graph codec witnesses are missing.');
  const outputs = JSON.parse(execFileSync(resolve(rust), ['--source-graph-json'], {
    ...options, input: JSON.stringify(rows.map(({ input }) => input)),
  }));
  const normalized = (value) => value === null ? null : JSON.parse(value, (_, scalar, context) => (
    typeof scalar === 'number' && !Number.isSafeInteger(scalar) && /^-?\d+$/.test(context.source)
      ? BigInt(context.source) : scalar
  ));
  const category = (name, value) => name.startsWith('malformed-syntax') ? (value === null ? null : 'malformed') : value;
  if (oracle) await writeFile(resolve(oracle), JSON.stringify({ rows, outputs }));
  assert.equal(outputs.length, rows.length);
  const mismatches = rows.flatMap(({ name, expected }, i) => {
    const output = outputs[i];
    const values = { ...expected, result: normalized(expected.result), error: category(name, expected.error) };
    const actual = { ...output, result: normalized(output.result), error: category(name, output.error) };
    const differences = Object.keys(values).filter((key) => !isDeepStrictEqual(values[key], actual[key]));
    return differences.length ? [`${name}: ${differences.join(', ')}`] : [];
  });
  assert.deepEqual(mismatches, []);
  console.log(`${rows.length} source graph JSON round trips match pinned Go wire values, errors and cancellation polls.`);
} finally {
  await rm(scratch, { recursive: true, force: true });
}
