// Compare source component packing and rollback against pinned Go.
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
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 24_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);

const temp = await mkdtemp(join(tmpdir(), 'tala-source-combine-'));
try {
  const internal = 'd2layouts/d2talalayout/internal';
  const overlay = join(temp, 'overlay.json');
  const files = [
    ['trace-source-combine-test.go.txt', 'packing/pilot_source_combine_test.go'],
    ['trace-source-combine-position.go.txt', 'layoutgraph/pilot_source_combine_position.go'],
  ];
  const replacement = await Promise.all(
    files.map(async ([file, target], index) => {
      const destination = join(temp, `observer-${index}.go`);
      await copyFile(new URL(file, import.meta.url), destination);
      return [join(root, internal, target), destination];
    })
  );
  for (const [file, snapshot] of [
    ['combine.go', false],
    ['combine_snapshot.go', true],
  ]) {
    const original = join(root, internal, 'packing', file);
    const source = await readFile(original, 'utf8');
    const guard =
      /guard, err := limits.NewWorkGuard\(ctx, "CombineSubgraphs", limits.MaxEngineWorkUnits\)\n\tif err != nil \{\n\t\treturn nil, err\n\t\}/g;
    assert.equal([...source.matchAll(guard)].length, 1, file);
    const observed = source.replace(
      guard,
      (match) =>
        `${match}\n\tdefer func() { recordSourceCombineWork(ctx, guard.Used(), ${snapshot}) }()`
    );
    const destination = join(temp, file);
    await writeFile(destination, observed);
    replacement.push([original, destination]);
  }
  await writeFile(overlay, JSON.stringify({ Replace: Object.fromEntries(replacement) }));
  const observed = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^TestPilotSourceCombine$',
      '-v',
      `./${internal}/packing`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_COMBINE ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-combine-subgraphs'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(cases.length, 137);
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  console.log(
    `${cases.length} source combine comparisons matched Go geometry, routes, ownership, work and cancellation.`
  );
} finally {
  await rm(temp, { recursive: true, force: true });
}
