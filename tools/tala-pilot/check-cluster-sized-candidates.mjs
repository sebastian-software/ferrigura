import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    reference: { type: 'string' },
    trace: { type: 'string' },
    ferrigura: { type: 'string' },
    rust: { type: 'string' },
  },
});
assert(values.reference && values.trace && values.ferrigura && values.rust);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
const publishing = await readFile(
  new URL('captures/publishing-flow.measured.json', import.meta.url),
  'utf8'
);
check('Publishing Flow', publishing);
for (const [name, file] of [
  ['Artifact Distribution', 'artifact-distribution.mmd'],
  ['Long Prefix', 'long-prefix.mmd'],
  ['Right-to-Left Cluster', 'right-to-left-cluster.mmd'],
]) {
  const source = fileURLToPath(new URL(`corpus/${file}`, import.meta.url));
  const measured = execFileSync(resolve(values.ferrigura), ['measure', source], options);
  check(name, measured);
}

function check(name, input) {
  const graph = JSON.parse(input);
  const baseline = execFileSync(resolve(values.reference), ['--default'], { ...options, input });
  const traced = spawnSync(resolve(values.trace), ['--default'], {
    ...options,
    input,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_SIZELESS: '1',
      TALA_PILOT_TRACE_CLUSTER_LOCAL: '1',
      TALA_PILOT_TRACE_SIZED_ITERATIONS: '1',
    },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(traced.stdout, baseline, `${name}: the local trace changed the default layout`);

  const records = (prefix) =>
    traced.stderr
      .split('\n')
      .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  const candidates = records('TALA_PILOT_SIZELESS ').sort((a, b) => a.seed - b.seed);
  const steps = records('TALA_PILOT_SIZED_ITERATION ');
  assert.deepEqual(
    candidates.map(({ seed }) => seed),
    [1, 2, 3],
    name
  );
  for (const { stage, seed, expected } of candidates) {
    assert.equal(stage, 'firstSizedCandidates', name);
    assert(expected.points.length > 0, `${name} seed ${seed}: empty candidate list`);
    const run = (operation) =>
      JSON.parse(
        execFileSync(resolve(values.rust), [operation], {
          ...options,
          input: JSON.stringify({ graph, seed }),
        })
      );
    assert.deepEqual(
      run('--cluster-sized-candidates'),
      expected,
      `${name} seed ${seed}: first sized candidate search`
    );
    const captured = steps.filter((record) => record.seed === seed).map(({ value }) => value);
    assert.deepEqual(
      new Set(captured.map(({ step }) => step)),
      new Set(['pass', 'compaction', 'settlingPass'])
    );
    const actual = run('--cluster-sized-phase');
    assert.equal(actual.length, captured.length, `${name} seed ${seed}: sized step count`);
    for (const [index, value] of captured.entries()) {
      assert.deepEqual(
        actual[index],
        value,
        `${name} seed ${seed}: ${value.step} ${value.iteration}`
      );
    }
  }
  console.log(
    `${name} matched the first candidate search and ${steps.length} sized optimizer snapshots for all three seeds.`
  );
}
