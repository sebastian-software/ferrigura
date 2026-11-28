// Compare native channel route outcomes with pinned Go.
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
const scratch = await mkdtemp(join(tmpdir(), 'tala-nudge-routes-'));
const packageDir = 'd2layouts/d2talalayout/internal/routing';
const prefix = 'TALA_NUDGE_ROUTES ';
try {
  const source = join(d2, packageDir, 'nudge_channels_test.go');
  const extension = await readFile(new URL('trace-nudge-routes.go.txt', import.meta.url), 'utf8');
  const test = join(scratch, 'nudge_channels_test.go');
  const overlay = join(scratch, 'overlay.json');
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
      '^Test(PilotNudgeRoutes|(NudgeChannels|Channel).*)$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 60_000 }
  );
  const records = go
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(records.length, 13);
  for (const { name, input, expected } of records) {
    const { work, ...actual } = JSON.parse(
      execFileSync(rust, ['--nudge-routes'], {
        encoding: 'utf8',
        input: JSON.stringify(input),
        timeout: 60_000,
      })
    );
    assert.deepEqual(actual, expected, name);
    if (name.startsWith('cancel') || name === 'oversized') assert.equal(work, 0, name);
    console.log(`${name} · ${actual.status} · ${work} native units`);
  }
} finally {
  await rm(scratch, { force: true, recursive: true });
}
