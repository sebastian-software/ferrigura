// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, capture] = process.argv.slice(2);
assert(
  checkout && (nativeTests || capture),
  'Pass the pinned D2 checkout and the native test executable.'
);
const prefix = 'TALA_SOURCE_CANDIDATE_MOVEMENT ';
const receipts = (output) =>
  output.flatMap((line) => {
    const start = line.indexOf(prefix);
    return start < 0 ? [] : [line.slice(start + prefix.length)];
  });
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-candidate-movement-test.go.txt',
  packageName: 'placement',
  testPattern:
    '^TestOptimizerCandidateMovement(MatchesLegacy|PreservesEveryResourceBoundary|PreservesCancellationPolling)$',
  sourceHooks: {
    'candidate_movement_test.go': (code) => {
      const successLoop = 'for _, point := range []geo.Point';
      const compare = 'requireSameGraphNodeGeometry(t, candidateGraph, legacyGraph)';
      const move = 'candidateErr := movement.moveAbs(100, 100, candidateGuard)';
      const exact = 'requireExactOptimizerPositions(t, original)\n\t\t}';
      const pollName = 'func TestOptimizerCandidateMovementPreservesCancellationPolling';
      for (const anchor of [successLoop, pollName]) assert.equal(code.split(anchor).length, 2);
      assert.equal(code.split(exact).length, 3);
      const [beforePoll, poll] = code.split(pollName);
      assert.equal(beforePoll.split(move).length, 2);
      assert.equal(poll.split(move).length, 2);
      assert.equal(beforePoll.split(compare).length, 3);
      const success = beforePoll
        .replace(
          successLoop,
          'observeCandidateCapture(count, movement, candidateGuard.Used())\n\t\tfor step, point := range []geo.Point'
        )
        .replace(
          compare,
          'observeCandidateSuccess(count, step, candidateGraph, candidateGuard.Used())\n\t\t\t' +
            compare
        );
      const limited = success
        .replace(move, move + '\n\t\tpre := candidateMovementDigest(candidateGraph)')
        .replace(
          exact,
          exact +
            '\n\t\tobserveCandidateInterrupted("budget", limit, pre, candidateGraph, candidateGuard.Used(), candidateErr, 0, 0)'
        );
      const canceled = poll
        .replace(move, move + '\n\t\tpre := candidateMovementDigest(candidateGraph)')
        .replace(
          exact,
          exact +
            `
        polls := cancelAt - candidateCtx.remaining
        if candidateErr != nil { polls++ }
        observeCandidateInterrupted("poll", uint64(cancelAt), pre, candidateGraph, candidateGuard.Used(), candidateErr, polls, candidateCtx.remaining)`
        );
      return limited + pollName + canceled;
    },
  },
});
const expected = receipts(source);
assert.equal(expected.filter((row) => row.startsWith('capture ')).length, 3);
assert.equal(expected.filter((row) => row.startsWith('success ')).length, 12);
assert.equal(expected.filter((row) => row.startsWith('budget ')).length, 55);
assert.equal(expected.filter((row) => row.startsWith('poll ')).length, 12);
const fixture = new URL(
  '../../crates/ferrigura-tala/src/layout_graph/source_views/optimizer_geometry/candidate_motion/receipts.txt',
  import.meta.url
);
if (capture) await writeFile(resolve(capture), expected.join('\n') + '\n');
else assert.deepEqual(expected, (await readFile(fixture, 'utf8')).trimEnd().split('\n'));

if (nativeTests) {
  const output = execFileSync(
    resolve(nativeTests),
    [
      'optimizer_geometry::candidate_motion::tests::cached_candidate_movement_',
      '--nocapture',
      '--test-threads=1',
    ],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_CANDIDATE_MOVEMENT_TRACE: '1' },
      timeout: 60_000,
    }
  );
  assert.match(output, /test result: ok\. 3 passed;/);
  assert.deepEqual(receipts(output.split('\n')).sort(), expected.toSorted());
}
console.log(
  `Matched ${expected.length} original candidate capture, movement, limit and cancellation observations.`
);
