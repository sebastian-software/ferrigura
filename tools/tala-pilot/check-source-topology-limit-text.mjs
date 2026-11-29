import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-topology-limit-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^TestTopologyLimitErrorsDoNotNameTheReference$',
  sourceHooks: {
    'topology_limit_text_test.go': (source) => {
      const engine = 'err := validateEngineGraph(context.Background(), "test", build())';
      const combine =
        'if err := validateCombineNodeTopology(context.Background(), []*Graph{g}); err == nil || err.Error() != wantCombine {';
      assert.equal(source.split(engine).length, 2);
      assert.equal(source.split(combine).length, 2);
      return source.replace(engine, engine + '\n\t\temitFerriguraTopologyLimit(run, err)').replace(
        combine,
        `err := validateCombineNodeTopology(context.Background(), []*Graph{g})
	emitFerriguraTopologyLimit("combine", err)
	if err == nil || err.Error() != wantCombine {`
      );
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['source_topology_reference_limit_reports_the_operation_without_the_reference', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_TOPOLOGY_LIMIT '));
const expected = receipts(go);
assert.equal(expected.length, 21);
assert.deepEqual(receipts(rust), expected);
console.log('Matched all 21 pinned engine and CombineSubgraphs topology-limit diagnostics.');
