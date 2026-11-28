// Compare the original Go builder's later-stage counters with the Rust construction.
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
const scratch = await mkdtemp(join(tmpdir(), 'tala-ovg-later-'));
const scope = 'd2layouts/d2talalayout/internal/routing';
try {
  const source = join(d2, scope, 'ovg_cancellation_test.go');
  const test = join(scratch, 'ovg_cancellation_test.go');
  const overlay = join(scratch, 'overlay.json');
  const oracle = join(scratch, 'resources.json');
  const extension = await readFile(
    new URL('trace-ovg-later-resources.go.txt', import.meta.url),
    'utf8'
  );
  await writeFile(
    test,
    (await readFile(source, 'utf8')).replace('import (', 'import (\n"encoding/json"\n"fmt"') +
      extension
  );
  await writeFile(overlay, JSON.stringify({ Replace: { [source]: test } }));
  const stdout = execFileSync(
    'go',
    [
      'test',
      '-overlay',
      overlay,
      './' + scope,
      '-run',
      '^TestPilotCaptureOVGLaterResources$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', timeout: 60_000 }
  );
  const prefix = 'TALA_OVG_LATER_RESOURCES ';
  const line = stdout.split('\n').find((line) => line.startsWith(prefix));
  assert(line, 'The pinned Go resource capture did not run.');
  const results = JSON.parse(line.slice(prefix.length));
  assert.equal(results.length, 10);
  await writeFile(oracle, JSON.stringify(results));
  const rust = execFileSync(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'ferrigura-tala',
      'ovg_seed::index::tests::later::matches_pinned_go_later_phase_work_and_storage_counters',
      '--',
      '--exact',
    ],
    {
      cwd: fileURLToPath(new URL('../..', import.meta.url)),
      env: { ...process.env, TALA_TEST_OVG_LATER_RESOURCES: oracle },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
      timeout: 60_000,
    }
  );
  assert.match(rust, /test result: ok\. 1 passed/, 'The native resource comparison did not run.');
  for (const { name, used, nodes, edges, points, links } of results) {
    console.log(
      `${name} · ${used} work · ${nodes}/${edges} node/edge reservations · ${points}/${links} retained points/links`
    );
  }
} finally {
  await rm(scratch, { force: true, recursive: true });
}
