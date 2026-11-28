// Compare production visibility index queries and work against pinned Go.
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
const scratch = await mkdtemp(join(tmpdir(), 'tala-ovg-index-'));
const scope = 'd2layouts/d2talalayout/internal/routing';
try {
  const goTest = join(d2, scope, 'ovg_aligned_owners_test.go');
  const test = join(scratch, 'ovg_aligned_owners_test.go');
  const overlay = join(scratch, 'overlay.json');
  const oracle = join(scratch, 'ovg-index.json');
  const extension = await readFile(new URL('trace-ovg-index.go.txt', import.meta.url), 'utf8');
  const original = await readFile(goTest, 'utf8');
  await writeFile(
    test,
    original.replace('import (', 'import (\n"encoding/json"\n"fmt"\n"math"\n"strings"') + extension
  );
  await writeFile(overlay, JSON.stringify({ Replace: { [goTest]: test } }));
  const stdout = execFileSync(
    'go',
    [
      'test',
      '-overlay',
      overlay,
      './' + scope,
      '-run',
      '^TestPilotCaptureOVGIndexes$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', timeout: 60_000 }
  );
  const prefix = 'TALA_OVG_INDEX ';
  const line = stdout.split('\n').find((line) => line.startsWith(prefix));
  assert(line, 'The pinned Go index capture did not run.');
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
      'ovg_seed::index::tests::reproduces_live_go_port_index_work_and_output',
      '--',
      '--exact',
    ],
    {
      cwd: fileURLToPath(new URL('../..', import.meta.url)),
      env: { ...process.env, TALA_TEST_OVG_INDEX: oracle },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
      timeout: 60_000,
    }
  );
  assert.match(rust, /test result: ok\. 1 passed/, 'The native index comparison did not run.');
  const used = (index) => parseInt(results[index], 16);
  console.log(`aligned owners · 169 queries · ${used(1)} units · ${results[0]}`);
  console.log(`proximity · 1000 queries · ${used(2)} hits · ${used(3)} units`);
  console.log(`unobstructed ports · 1000 queries · ${used(4)} hits · ${used(5)} units`);
  console.log(`blocked ports · 1000 queries · ${used(6)} hits · ${used(7)} units`);
  console.log(
    `deterministic construction and merge order · 20 x 10 builds · ${results[8]} · ${results[9]}`
  );
} finally {
  await rm(scratch, { force: true, recursive: true });
}
