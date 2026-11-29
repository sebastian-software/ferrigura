// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the native test executable.');
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-sized-swap-cancel-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestSizedSwapRestoresPositionsOnSymmetryCancellation$',
  sourceHooks: {
    'sized_optimizer_test.go': (code) => {
      const fields = 'type cancelAfterSwapChecks struct {';
      const guard = '\treturn optim.bestSwapCandidateGuarded(ctx, node, guard)';
      const poll = 'func (ctx *cancelAfterSwapChecks) Err() error {';
      const swapped = '\tif ctx.node.TopLeft != nil && *ctx.node.TopLeft == ctx.swappedTo {';
      const end = `t.Fatalf("second position after cancellation = %p %v; want %p %v", second.TopLeft, second.TopLeft, secondPoint, secondPosition)
	}`;
      for (const anchor of [fields, guard, poll, swapped, end])
        assert.equal(code.split(anchor).length, 2);
      return code
        .replace(fields, fields + '\n\ttracePolls, traceSwapped int\n\ttraceWork func() uint64')
        .replace(
          guard,
          '\tif trace, ok := ctx.(*cancelAfterSwapChecks); ok { trace.traceWork = guard.Used }\n' +
            guard
        )
        .replace(poll, poll + '\n\tctx.tracePolls++')
        .replace(swapped, swapped + '\n\t\tctx.traceSwapped++')
        .replace(end, end + '\n\tobserveFerriguraSwapCancellation(ctx)');
    },
  },
});
const native = execFileSync(
  resolve(nativeTests),
  ['source_sized_swap_restores_both_positions_during_symmetry_cancellation', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');
const receipts = (line) => /FERRIGURA_SIZED_SWAP_CANCEL .*$/u.exec(line)?.[0] ?? [];
const expected = source.flatMap(receipts);
assert.equal(expected.length, 1);
assert.deepEqual(native.flatMap(receipts), expected);
console.log(
  'Matched the original speculative swap, its cancellation polls and work, and both restored positions.'
);
