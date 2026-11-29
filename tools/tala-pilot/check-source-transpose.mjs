// Observe source Transpose selection, quarter turns, and transaction execution.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({ options: { d2: { type: 'string' }, rust: { type: 'string' } } });
assert(values.d2 && values.rust, 'Pass --d2 and --rust.');
const upstream = resolve(values.d2);
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: upstream }).trim(), pin);

const temporary = await mkdtemp(join(tmpdir(), 'tala-source-transpose-'));
try {
  const placement = 'd2layouts/d2talalayout/internal/placement';
  const original = join(upstream, placement, 'transpose.go');
  const witnesses = join(temporary, 'transpose_witness_test.go');
  const fork = join(temporary, 'transpose.go');
  const overlay = join(temporary, 'overlay.json');
  await copyFile(new URL('trace-source-transpose-test.go.txt', import.meta.url), witnesses);
  const source = await readFile(original, 'utf8');
  const afterAcquire = 'reachableFrom := func(';
  const beforeScore = 'calcLength := func()';
  assert.equal(source.split(afterAcquire).length, 2);
  assert.equal(source.split(beforeScore).length, 2);
  const initialScore = 'bestLength, err := calcLength()';
  const trialScore = 'length, scoreErr := calcLength()';
  for (const anchor of [initialScore, trialScore]) assert.equal(source.split(anchor).length, 2);
  await writeFile(
    fork,
    source
      .replace(
        initialScore,
        'bestLength, err := observeSourceTransposeScore(ctx, node, calcLength)'
      )
      .replace(trialScore, 'length, scoreErr := observeSourceTransposeScore(ctx, node, calcLength)')
      .replace(
        afterAcquire,
        'defer func() { observeSourceTransposeReach(ctx, reachabilityGuard.Used()) }()\n\t' +
          afterAcquire
      )
      .replace(
        beforeScore,
        'if observeSourceTransposePlan(ctx, transposeNodes, centerNode) { return false, transposePlanObserved }\n\t' +
          beforeScore
      )
  );
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [original]: fork,
        [join(upstream, placement, 'pilot_source_transpose_test.go')]: witnesses,
      },
    })
  );
  const prefix = 'TALA_SOURCE_TRANSPOSE_PLAN ';
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^Test(PilotSourceTransposePlan|PilotSourceTransposeExecution|TransposeRejectsDiagonalSecondNeighbor|TransposeMidReachabilityCancellationReturnsErrorWithoutMutation)$',
      '-v',
      `./${placement}`,
    ],
    { ...options, cwd: upstream, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const lines = go.stdout.split('\n');
  assert.equal(
    go.status,
    0,
    go.stderr + lines.filter((line) => !line.startsWith('TALA_SOURCE_TRANSPOSE_')).join('\n')
  );
  const cases = lines.flatMap((line) =>
    line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []
  );
  assert.equal(cases.length, 56);
  const actual = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-transpose-plan'], {
      ...options,
      input: JSON.stringify(cases.map(({ input }) => input)),
    })
  );
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected }] of cases.entries()) {
    assert.deepEqual(actual[index], expected, name);
  }
  console.log(
    `${cases.length} source Transpose plans and raw rotations match Go order, work, polls, and exact position bits.`
  );
  const executionPrefix = 'TALA_SOURCE_TRANSPOSE_EXECUTION ';
  const executions = lines.flatMap((line) =>
    line.startsWith(executionPrefix) ? [JSON.parse(line.slice(executionPrefix.length))] : []
  );
  assert.equal(executions.length, 76);
  const actualExecutions = JSON.parse(
    execFileSync(resolve(values.rust), ['--source-transpose-execution'], {
      ...options,
      input: JSON.stringify(executions.map(({ input }) => input)),
    })
  );
  assert.equal(actualExecutions.length, executions.length);
  for (const [index, { name, execution, polls, positions }] of executions.entries()) {
    assert.deepEqual(actualExecutions[index], { execution, polls, positions }, name);
  }
  const stageCounts = executions.reduce((totals, { execution }) => {
    totals[execution.stageStatus] = (totals[execution.stageStatus] ?? 0) + 1;
    return totals;
  }, {});
  assert(stageCounts.cancelled > 0 && stageCounts.limit > 0 && stageCounts.ok > 0);
  assert(executions.some(({ execution }) => execution.changed));
  const originalPositions = (input) =>
    input.graph.nodes.map(
      ({ position }) =>
        position &&
        [position.x, position.y].map((coordinate) => {
          const bytes = Buffer.alloc(8);
          bytes.writeDoubleBE(coordinate);
          return bytes.toString('hex');
        })
    );
  assert(
    executions.some(
      ({ execution, input, positions }) =>
        execution.stageStatus === 'cancelled' &&
        JSON.stringify(positions) !== JSON.stringify(originalPositions(input))
    ),
    'The sweep must exercise cancellation after an earlier pivot has committed.'
  );
  console.log(
    `${executions.length} source Transpose executions match Go transaction work, polls, rollback, and final ordered geometry with the native positioned scorer.`
  );
} finally {
  await rm(temporary, { recursive: true, force: true });
}
