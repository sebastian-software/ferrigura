// Compare the isolated source placement driver with live pinned Go checkpoints.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'usage: node check-source-orthogonal.mjs <Go> <traced Go> <Rust>'
);

const graph = JSON.parse(
  await readFile(new URL('captures/observatory-services.measured.json', import.meta.url), 'utf8')
);
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
const prefix = 'TALA_PILOT_SIZELESS ';
const iterationPrefix = 'TALA_PILOT_SIZED_ITERATION ';
const stageNames = new Map([
  ['sourceInitialized', 'initialized'],
  ['firstPass', 'firstSizelessPass'],
  ['fullPhase', 'sizeless'],
  ['sizedTransition', 'sizedTransition'],
  ['sizedPhase', 'sizedPhase'],
]);
const stepNames = new Map([
  ['pass', 'sizedPass'],
  ['compaction', 'sizedCompaction'],
  ['settlingPass', 'settlingPass'],
]);

for (const seed of [1, 2, 3]) {
  const input = JSON.stringify(graph);
  const args = ['--seed', String(seed)];
  const expectedPlacement = execFileSync(reference, args, { ...options, input });
  const observed = spawnSync(tracedReference, args, {
    ...options,
    input,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_ORTHOGONAL_SCOPE: '1',
      TALA_PILOT_TRACE_SIZELESS: '1',
      TALA_PILOT_TRACE_SIZED_ITERATIONS: '1',
    },
  });
  assert.ifError(observed.error);
  assert.equal(observed.status, 0, observed.stderr);
  assert.equal(observed.stdout, expectedPlacement, 'Tracing changed the Go layout');

  const stages = parse(observed.stderr, prefix).filter(({ stage }) => stageNames.has(stage));
  const iterations = parse(observed.stderr, iterationPrefix).map(({ value }) => value);
  const expected = stages.map(({ stage, expected }) => ({
    stage: stageNames.get(stage),
    state: expected,
  }));
  assert.deepEqual(
    expected.map(({ stage }) => stage),
    ['initialized', 'firstSizelessPass', 'sizeless', 'sizedTransition', 'sizedPhase']
  );
  expected.splice(
    4,
    0,
    ...iterations.map(({ step, iteration, positions }) => ({
      stage: stepNames.get(step),
      state: { iteration, positions },
    }))
  );

  const native = JSON.parse(
    execFileSync(rust, ['--source-orthogonal-checkpoints'], {
      ...options,
      input: JSON.stringify({ graph, seed }),
    })
  );
  assert.equal(native.length, expected.length, `seed ${seed}: checkpoint count`);
  for (const [index, checkpoint] of expected.entries()) {
    assert.deepEqual(
      native[index],
      checkpoint,
      `seed ${seed}: checkpoint ${index} ${checkpoint.stage}`
    );
  }
  console.log(
    `Seed ${seed} matched the prepared scope and ${native.length - 1} local placement checkpoints.`
  );
}

function parse(stderr, prefix) {
  return stderr
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
}
