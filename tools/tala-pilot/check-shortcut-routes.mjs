// Compare the native shortcut transaction's path choices with pinned Go.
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
const scratch = await mkdtemp(join(tmpdir(), 'tala-shortcut-routes-'));
const packageDir = 'd2layouts/d2talalayout/internal/routing';
const prefix = 'TALA_SHORTCUT_ROUTES ';
try {
  const source = join(d2, packageDir, 'shortcut_routes_test.go');
  const extension = await readFile(
    new URL('trace-shortcut-routes.go.txt', import.meta.url),
    'utf8'
  );
  const test = join(scratch, 'shortcut_routes_test.go');
  const overlay = join(scratch, 'overlay.json');
  const imports =
    'import (\n"encoding/json"\n"fmt"\n"github.com/d2lang/d2/d2layouts/d2talalayout/internal/labeling"';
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
      '^Test(PilotShortcut(Routes|Capacity)|Shortcut.*)$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 60_000 }
  );
  const records = go
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(records.length, 14);
  assert.equal(records.filter(({ goSearchWork }) => goSearchWork !== undefined).length, 10);
  const capacityPrefix = 'TALA_SHORTCUT_CAPACITY ';
  const capacity = go.split('\n').find((line) => line.startsWith(capacityPrefix));
  assert.ok(capacity, 'The pinned observer did not test rollback backing capacity.');
  console.log(capacity.slice(capacityPrefix.length));
  for (const { name, input, expected, goWork, goSearchWork, checkedOwnership } of records) {
    const { work, ...actual } = JSON.parse(
      execFileSync(rust, ['--shortcut-routes'], {
        encoding: 'utf8',
        input: JSON.stringify(input),
        timeout: 60_000,
      })
    );
    assert.deepEqual(actual, expected, name);
    const counters = goWork === 0 ? `Rust ${work} units` : `Go ${goWork} / Rust ${work} units`;
    let search = '';
    if (goSearchWork !== undefined) {
      const ownershipWork = checkedOwnership ? input.nodeEdges.flat().length : 0;
      assert.equal(work - ownershipWork, goSearchWork, `${name} search work`);
      search = ` · ${goSearchWork} search units each`;
    }
    console.log(`${name} · ${actual.status} · ${counters}${search}`);
  }
} finally {
  await rm(scratch, { force: true, recursive: true });
}
