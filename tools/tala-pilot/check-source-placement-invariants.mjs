import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = (
  await Promise.all([
    observeSourceTest(d2, {
      observer: 'trace-source-invariant-errors-test.go.txt',
      packageName: 'invariant',
      testPattern: '^Test(New|Errorf)$',
      sourceHooks: {
        'errors_test.go': (source) => {
          for (const [name, call] of [
            ['new', 'err := New("broken ownership")'],
            ['formatted', 'err := Errorf("node %d has no owner", 42)'],
          ]) {
            assert.equal(source.split(call).length, 2);
            source = source.replace(
              call,
              call + `\n\temitFerriguraInvariantError(t, "${name}", err)`
            );
          }
          return source;
        },
      },
    }),
    observeSourceTest(d2, {
      observer: 'trace-source-placement-invariants-test.go.txt',
      packageName: 'placement',
      testPattern: '^TestValidate(PlacedNodes|GridAlignment)$',
      sourceHooks: {
        'layout_invariants_test.go': (source) => {
          for (const [name, children] of [
            ['placed', 'placed'],
            ['unplaced', 'placed, unplaced'],
          ]) {
            const check = `if err := validatePlacedNodes(root, []*layoutgraph.Node{${children}});`;
            assert.equal(source.split(check).length, 2);
            source = source.replace(
              check,
              `emitFerriguraPlacementInvariant(t, "${name}", validatePlacedNodes(root, []*layoutgraph.Node{${children}}))\n\t${check}`
            );
          }
          const cases = ['grid', 'offset', 'fractional', 'fixed', 'zero-cell', 'fractional-cell'];
          const checkGrid = 'if err := validateGridAlignment(g);';
          assert.equal(source.split(checkGrid).length, cases.length + 1);
          return source.replaceAll(checkGrid, () => {
            const name = cases.shift();
            return `emitFerriguraPlacementInvariant(t, "${name}", validateGridAlignment(g))\n\t${checkGrid}`;
          });
        },
      },
    }),
  ])
).flat();

const rust = ['source_invariant_retains_', 'source_placement_validation_'].flatMap((pattern) =>
  execFileSync(resolve(tests), [pattern, '--nocapture'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 16_000_000,
  }).split('\n')
);
const receipts = (lines) => lines.filter((line) => line.startsWith('FERRIGURA_INVARIANT ')).sort();
const expected = receipts(go);
assert.equal(expected.length, 10);
assert.deepEqual(receipts(rust), expected);
console.log('Matched all ten pinned invariant classifications and exact diagnostics.');
