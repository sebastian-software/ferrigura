// Compare search budget state transitions and named resource tests with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { observeSourceTest } from './source-go-observation.mjs';

assert(process.argv[2], 'Pass the pinned D2 checkout.');
const d2 = resolve(process.argv[2]);
const pin = 'b463ea5d47272f4da6e1e08012dbb15a6a4dbcde';
assert.equal(
  execFileSync('git', ['-C', d2, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
  pin
);
const scratch = await mkdtemp(join(tmpdir(), 'tala-route-search-work-'));
const packageDir = 'd2layouts/d2talalayout/internal/routing';
try {
  const source = join(d2, packageDir, 'route_search_guard_stepn_test.go');
  const extension = await readFile(
    new URL('trace-route-search-work.go.txt', import.meta.url),
    'utf8'
  );
  const test = join(scratch, 'route_search_guard_stepn_test.go');
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    test,
    (await readFile(source, 'utf8')).replace('import (', 'import (\n"fmt"') + extension
  );
  await writeFile(overlay, JSON.stringify({ Replace: { [source]: test } }));
  const go = execFileSync(
    'go',
    [
      'test',
      '-overlay',
      overlay,
      `./${packageDir}`,
      '-run',
      '^Test(PilotRouteSearchWorkDigest|RouteSearchWorkGuardStepNMatchesSteps|RouteSearchGuardCancellationPrecedesOverflow|RouteSearchGuardRejectsOverflow|RouteSearchRejectsBeforeEdgeSliceAllocation|RouteSearchScratchReuseKeepsRoutes)$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 60_000 }
  );
  const digest = go.match(/^TALA_ROUTE_SEARCH_WORK ([0-9a-f]{16})$/m)?.[1];
  assert.ok(digest, 'The pinned observer did not report the route-search work digest.');
  const rust = execFileSync(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'ferrigura-tala',
      'ovg_seed::search::work::tests::route_search_bulk_steps_match_literal_steps',
      '--',
      '--exact',
    ],
    {
      cwd: fileURLToPath(new URL('../..', import.meta.url)),
      env: { ...process.env, TALA_TEST_SEARCH_WORK_DIGEST: digest },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
      timeout: 60_000,
    }
  );
  assert.match(
    rust,
    /test result: ok\. 1 passed/,
    'The native route-search work replay did not execute.'
  );
  console.log(`Go and Rust route-search work state fingerprint ${digest}`);
} finally {
  await rm(scratch, { force: true, recursive: true });
}

const crossing = await observeSourceTest(d2, {
  observer: 'trace-source-indexed-crossings-test.go.txt',
  packageName: 'routing',
  testPattern: '^TestOVGEdgeSetIndexedCrossing(s|Work|AggregateWork|SyntheticCancellation)$',
  sourceHooks: {
    'ovg_edge_set_index_test.go': (source) => {
      const seeded = '\tfor range 2000 {';
      const compare = '\t\tif got := set.intersectsWith(query); got != want {';
      const budgetError = '\t\tif err != nil || !got || guard.used != 512 {';
      const flavorLimit =
        '\t\tif got || !errors.Is(err, errRouteSearchWorkLimit) || guard.used != 100 {';
      const stageLimit = '\tif got || !errors.Is(err, errRouteStageWorkLimit)';
      const cancelled = '\tif got || !errors.Is(err, context.Canceled)';
      const footer = '\n}\n\nfunc sparseCrossingFixture';
      for (const anchor of [
        seeded,
        compare,
        budgetError,
        flavorLimit,
        stageLimit,
        cancelled,
        footer,
      ]) {
        assert.equal(source.split(anchor).length, 2, anchor);
      }
      return source
        .replace(seeded, '\tdigest := uint64(0xcbf29ce484222325)\n' + seeded)
        .replace(
          compare,
          `		got := set.intersectsWith(query)
          if got { digest ^= 1 }
          digest *= 0x100000001b3
          if got != want {`
        )
        .replace(footer, '\n\tobserveIndexedCrossingDigest(digest)' + footer)
        .replace(
          budgetError,
          '\t\tobserveIndexedCrossingBudget(transpose, got, guard.used, err)\n' + budgetError
        )
        .replace(
          flavorLimit,
          '\t\tobserveIndexedCrossingBudget(transpose, got, guard.used, err)\n' + flavorLimit
        )
        .replace(
          stageLimit,
          '\tobserveIndexedCrossingAggregate(got, guard.used, aggregate.used, err)\n' + stageLimit
        )
        .replace(
          cancelled,
          '\tobserveIndexedCrossingCancellation(got, guard.used, ctx.remaining, err)\n' + cancelled
        );
    },
  },
});
const crossingDigest = crossing
  .find((line) => /^TALA_SOURCE_INDEXED_CROSSINGS [0-9a-f]{16}$/.test(line))
  ?.split(' ')[1];
assert.ok(crossingDigest);
for (const line of [
  'TALA_SOURCE_INDEXED_CROSSINGS_BUDGET transpose=false found=true used=512 error=<nil>',
  'TALA_SOURCE_INDEXED_CROSSINGS_BUDGET transpose=true found=true used=512 error=<nil>',
  'TALA_SOURCE_INDEXED_CROSSINGS_BUDGET transpose=false found=false used=100 error=TALA route-search work limit exceeded: TALA EdgeRouting flavor ShortestToLongest work exceeds limit 100',
  'TALA_SOURCE_INDEXED_CROSSINGS_BUDGET transpose=true found=false used=100 error=TALA route-search work limit exceeded: TALA EdgeRouting flavor ShortestToLongest work exceeds limit 100',
  'TALA_SOURCE_INDEXED_CROSSINGS_AGGREGATE found=false used=101 aggregate=100 error=TALA route-stage work limit exceeded: TALA EdgeRouting work exceeds limit 100',
  'TALA_SOURCE_INDEXED_CROSSINGS_CANCEL found=false used=9 remaining=0 error=EdgeRouting: context canceled',
]) {
  assert.ok(crossing.includes(line), line);
}
const indexedRust = execFileSync(
  'cargo',
  [
    'test',
    '--locked',
    '-p',
    'ferrigura-tala',
    '--lib',
    'layout_graph::source_views::route_stage::routing_history::segments::tests::',
  ],
  {
    cwd: fileURLToPath(new URL('../..', import.meta.url)),
    env: { ...process.env, TALA_TEST_INDEXED_CROSSINGS_DIGEST: crossingDigest },
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
    timeout: 60_000,
  }
);
assert.match(indexedRust, /test result: ok\. 4 passed/);
console.log(`Go and Rust indexed crossing fingerprint ${crossingDigest} and six budget outcomes.`);
