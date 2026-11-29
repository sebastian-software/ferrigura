import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-initial-reachability-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestInitializeNodesMidReachabilityCancellationRestoresExactPositions$',
  sourceHooks: {
    'atomicity_test.go': (source) => {
      const poll = 'return probe.Err()';
      const restored = 'for node, position := range positions {';
      assert.equal(source.split(poll).length, 2);
      assert.equal(source.split(restored).length, 2);
      return source
        .replace(
          poll,
          `err := probe.Err()
		if err != nil {
			emitFerriguraInitialReachability(ctx.node)
		}
		return err`
        )
        .replace(
          restored,
          `for _, node := range g.Nodes {
		emitFerriguraInitialReachability(node)
	}
	${restored}`
        );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_initialization_cancels_during_second_component_and_keeps_positions', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) =>
  lines.filter((line) => line.startsWith('FERRIGURA_INITIALIZATION_REACHABILITY '));
const expected = receipts(go);
assert.equal(expected.length, 134);
assert.deepEqual(receipts(rust), expected);
console.log('Matched the original reachability interruption and all 133 restored positions.');
