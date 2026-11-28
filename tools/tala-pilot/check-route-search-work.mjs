// Compare search budget state transitions and named resource tests with pinned Go.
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
