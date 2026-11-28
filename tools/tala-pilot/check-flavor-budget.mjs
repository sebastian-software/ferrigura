// Compare the native flavor coordinator against pinned Go's sequential scheduler.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

assert(process.argv[2], 'Pass the pinned D2 checkout.');
const d2 = resolve(process.argv[2]);
const pin = 'b463ea5d47272f4da6e1e08012dbb15a6a4dbcde';
assert.equal(
  execFileSync('git', ['-C', d2, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
  pin
);
const scratch = await mkdtemp(join(tmpdir(), 'tala-flavor-budget-'));
const packageDir = 'd2layouts/d2talalayout/internal/routing';
try {
  const source = join(d2, packageDir, 'route_flavor_worker_test.go');
  const extension = await readFile(new URL('trace-flavor-budget.go.txt', import.meta.url), 'utf8');
  const test = join(scratch, 'route_flavor_worker_test.go');
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    test,
    (await readFile(source, 'utf8')).replace('import (', 'import (\n"math"') + extension
  );
  await writeFile(overlay, JSON.stringify({ Replace: { [source]: test } }));
  const go = execFileSync(
    'go',
    [
      'test',
      '-tags=scheduler.none',
      '-overlay',
      overlay,
      `./${packageDir}`,
      '-run',
      '^Test(PilotSequentialFlavorBudgetMatrix|RouteFlavorOrdinaryFailureAllowsSuccessfulFallback|RouteFlavorAggregateFailureRejectsSuccessfulFallback|AllRouteFlavorFailuresUseDeclaredOrder|RouteFlavorCountBoundsWholeOperation|SharedCrossingIndexMatchesOwnIndex)$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 60_000 }
  );
  const digest = go.match(/^TALA_FLAVOR_BUDGET ([0-9a-f]{16})$/m)?.[1];
  assert.ok(digest, 'The pinned observer did not report the coordinator digest.');
  const rust = execFileSync(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'ferrigura-tala',
      'ovg_seed::flat_search::flavors::tests::flavor_coordinator_matches_pinned_fallback_and_aggregate_matrix',
      '--',
      '--exact',
    ],
    {
      cwd: fileURLToPath(new URL('../..', import.meta.url)),
      env: { ...process.env, TALA_TEST_FLAVOR_BUDGET_DIGEST: digest },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
      timeout: 60_000,
    }
  );
  assert.match(
    rust,
    /test result: ok\. 1 passed/,
    'The native coordinator replay did not execute.'
  );
  console.log(`Go and Rust flavor budget and outcome digest ${digest}`);
} finally {
  await rm(scratch, { force: true, recursive: true });
}
