// Replays the pinned shape border transaction with its actual endpoint work.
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
const scratch = await mkdtemp(join(tmpdir(), 'tala-shape-border-stage-'));
const packageDir = 'd2layouts/d2talalayout/internal/routing';
const prefix = 'TALA_TRACE_SHAPE_BORDER ';
try {
  const source = join(d2, packageDir, 'stage_context_atomicity_test.go');
  const extension = await readFile(
    new URL('trace-shape-border-stage.go.txt', import.meta.url),
    'utf8'
  );
  const test = join(scratch, 'stage_context_atomicity_test.go');
  const overlay = join(scratch, 'overlay.json');
  const reference = join(scratch, 'reference.json');
  const imports = 'import (\n"encoding/json"\n"fmt"';
  await writeFile(test, (await readFile(source, 'utf8')).replace('import (', imports) + extension);
  await writeFile(overlay, JSON.stringify({ Replace: { [source]: test } }));
  const go = execFileSync(
    'go',
    [
      'test',
      '-overlay',
      overlay,
      `./${packageDir}`,
      '-run',
      '^Test(PilotTraceShapeBorderStage|TraceEdgesCancellationAfterMutationRollsBack)$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 60_000 }
  );
  const records = go
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(records.length, 10);
  await writeFile(reference, JSON.stringify(records));
  const rust = execFileSync(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'ferrigura-tala',
      'ovg_seed::flat_search::shape_trace::tests::traced_circle_routes_remain_unchanged_when_publication_is_cancelled',
      '--',
      '--exact',
    ],
    {
      cwd: fileURLToPath(new URL('../..', import.meta.url)),
      env: { ...process.env, TALA_TEST_TRACE_STAGE_ORACLE: reference },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
      timeout: 60_000,
    }
  );
  assert.match(rust, /test result: ok\. 1 passed/, 'The native replay did not execute.');
  for (const { name, status, work } of records)
    console.log(`${name} · ${status} · ${work} route-kernel units each`);
} finally {
  await rm(scratch, { force: true, recursive: true });
}
