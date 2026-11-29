// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const source = await observeSourceTest(checkout, {
  observer: 'trace-source-bin-pack-rollback-test.go.txt',
  packageName: 'packing',
  testPattern:
    '^TestBinPack(Canceled|CancellationRestoresState|CancellationRestoresExactGeometryAndRoute|PanicRestoresExactGeometryAndRoute|CandidateRejectionRestoresRouteBackingBeforeNextCandidate)$',
  sourceHooks: {
    'atomicity_test.go': (code) => {
      const fields = 'type packingMutationProbe struct {';
      const poll = 'func (ctx *packingMutationProbe) Err() error {';
      const mutation = '\t\tctx.observed = true\n\t\tif ctx.panicMode';
      for (const anchor of [fields, poll, mutation]) assert.equal(code.split(anchor).length, 2);
      const originals = [
        ['TestBinPackCancellationRestoresExactGeometryAndRoute', 'cancel'],
        ['TestBinPackPanicRestoresExactGeometryAndRoute', 'panic'],
        ['TestBinPackCandidateRejectionRestoresRouteBackingBeforeNextCandidate', 'candidate'],
      ];
      for (const [test, mode] of originals) {
        const start = code.indexOf(`func ${test}(`);
        const end = code.indexOf('\nfunc ', start);
        assert(start >= 0 && end > start, test);
        let body = code.slice(start, end);
        if (mode === 'candidate') {
          const assertion = 'original.assertRestored(t)';
          assert.equal(body.split(assertion).length, 3);
          const [before, between, after] = body.split(assertion);
          body =
            before +
            assertion +
            '\n\tobserveRestoredRouteBacking("after rejection", edge)' +
            between +
            assertion +
            '\n\tobserveRestoredRouteBacking("after retry", edge)' +
            after;
        } else {
          const assertion = 'route.assertRestored(t)';
          assert.equal(body.split(assertion).length, 2);
          body = body.replace(
            assertion,
            assertion + `\n\tobserveRestoredRouteBacking("${mode}", edge)`
          );
        }
        code = code.slice(0, start) + body + code.slice(end);
      }
      return code
        .replace(fields, fields + '\n\ttraceWork func() int64\n\ttracePolls int')
        .replace(poll, poll + '\n\tctx.tracePolls++')
        .replace(mutation, mutation.replace('\n', '\n\t\tobserveSourceRoutedPackProbe(ctx)\n'));
    },
    'cancellation_test.go': (code) => {
      const mutated = 'if ctx.node.TopLeft.X >= 100000 || ctx.node.TopLeft.Y >= 100000 {';
      assert.equal(code.split(mutated).length, 2);
      return code.replace(
        mutated,
        mutated + '\n\t\tobserveSourceUnroutedPackProbe(ctx.node.TopLeft)'
      );
    },
    'binpack.go': (code) => {
      const pack = '\treturn packAtomic(ctx, g, root, guard)';
      assert.equal(code.split(pack).length, 2);
      return code.replace(pack, '\trememberSourceBinPackGuard(ctx, guard)\n' + pack);
    },
  },
});
const receipts = (lines) =>
  lines
    .flatMap((line) => {
      const match = /TALA_SOURCE_BIN_PACK_(ROLLBACK|UNROUTED|BACKING).*$/u.exec(line);
      return match ? [match[0]] : [];
    })
    .sort();
const expected = receipts(source);
assert.equal(expected.length, 7);
const native = spawnSync(
  resolve(nativeTests),
  [
    'packing::atomicity_tests::',
    'routed_candidate_rejection_restores_the_same_route_storage_before_retry',
    '--nocapture',
    '--test-threads=1',
  ],
  { encoding: 'utf8', timeout: 120_000 }
);
assert.equal(native.status, 0, native.error?.message ?? native.stdout + native.stderr);
assert.match(native.stdout, /test result: ok\. 5 passed;/);
assert.deepEqual(receipts(native.stdout.split('\n')), expected);
console.log(
  'Matched all five original BinPack cases, including the exact initialized route backing on rollback.'
);
