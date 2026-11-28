// Observe the pinned straight-line fallback's actual polls and stage budget.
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
const scratch = await mkdtemp(join(tmpdir(), 'tala-straight-fallback-'));
const scope = 'd2layouts/d2talalayout/internal/routing';
try {
  const goTest = join(d2, scope, 'straight_fallback_atomicity_test.go');
  const goCoordinator = join(d2, scope, 'coordinator.go');
  const test = join(scratch, 'straight_fallback_atomicity_test.go');
  const coordinator = join(scratch, 'coordinator.go');
  const overlay = join(scratch, 'overlay.json');
  const oracle = join(scratch, 'straight-fallback.json');
  const extension = await readFile(
    new URL('trace-straight-fallback.go.txt', import.meta.url),
    'utf8'
  );
  const constructor = 'guard.pollAlways = true';
  const original = await readFile(goCoordinator, 'utf8');
  assert(original.includes(constructor), 'Missing pinned straight-line work guard constructor.');
  await writeFile(
    coordinator,
    original.replace(
      constructor,
      constructor +
        '\n\t\tif observer, ok := ctx.(interface { observeStraightFallbackGuard(*routeWorkGuard) }); ok { observer.observeStraightFallbackGuard(guard) }'
    )
  );
  await writeFile(
    test,
    (await readFile(goTest, 'utf8')).replace('import (', 'import (\n"encoding/json"\n"fmt"') +
      extension
  );
  await writeFile(
    overlay,
    JSON.stringify({ Replace: { [goTest]: test, [goCoordinator]: coordinator } })
  );
  const stdout = execFileSync(
    'go',
    [
      'test',
      '-overlay',
      overlay,
      './' + scope,
      '-run',
      '^TestPilotTraceStraightFallback$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', timeout: 60_000 }
  );
  const prefix = 'TALA_STRAIGHT_FALLBACK ';
  const cases = stdout
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(cases.length, 4);
  await writeFile(oracle, JSON.stringify(cases));
  const rust = execFileSync(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'ferrigura-tala',
      'ovg_seed::flat_search::line::tests::atomicity::completed_straight_fallback_matches_pinned_go',
      '--',
      '--exact',
    ],
    {
      cwd: fileURLToPath(new URL('../..', import.meta.url)),
      env: { ...process.env, TALA_TEST_STRAIGHT_FALLBACK: oracle },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
      timeout: 60_000,
    }
  );
  assert.match(
    rust,
    /test result: ok\. 1 passed/,
    'The Rust straight-line fallback replay did not run.'
  );
  for (const { name, polls, work, replacements } of cases) {
    console.log(
      `${name} · ${polls} polls · ${work} units · replacement polls ${replacements.join(', ')}`
    );
  }
} finally {
  await rm(scratch, { force: true, recursive: true });
}
