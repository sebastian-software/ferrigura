// Replay guarded Go lane reassignment against the native positioned stage.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [d2, rust] = process.argv.slice(2).map((arg) => resolve(arg));
assert(d2 && rust, 'Pass the pinned D2 checkout and the Rust pilot executable.');
const pin = 'b463ea5d47272f4da6e1e08012dbb15a6a4dbcde';
assert.equal(
  execFileSync('git', ['-C', d2, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
  pin
);
const scratch = await mkdtemp(join(tmpdir(), 'tala-duplicate-routes-'));
const packageDir = 'd2layouts/d2talalayout/internal/routing';
const prefix = 'TALA_DUPLICATE_ROUTES ';
try {
  const source = join(d2, packageDir, 'reorder_duplicates_test.go');
  const extension = await readFile(
    new URL('trace-duplicate-routes.go.txt', import.meta.url),
    'utf8'
  );
  const test = join(scratch, 'reorder_duplicates_test.go');
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    test,
    (await readFile(source, 'utf8')).replace('import (', 'import (\n"encoding/json"\n"fmt"') +
      extension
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
      '^Test(PilotDuplicateRouteOrdering|ReorderDuplicates.*)$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 60_000 }
  );
  const records = go
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(records.length, 7);
  for (const { name, input, expected, polls, firstChange } of records) {
    const actual = JSON.parse(
      execFileSync(rust, ['--reorder-duplicate-routes'], {
        encoding: 'utf8',
        input: JSON.stringify(input),
        timeout: 60_000,
      })
    );
    assert.deepEqual(actual, { ...expected, polls }, name);
    console.log(
      `${name} · ${actual.work} work units · ${polls} polls · first change ${firstChange}`
    );
  }
} finally {
  await rm(scratch, { force: true, recursive: true });
}
