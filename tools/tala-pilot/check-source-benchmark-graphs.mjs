// The unchanged Go engine test reads the same 19 fixtures during the upstream suite.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readdir, readFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';

const [d2, native] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and the native executable.');
const fixtures = join(resolve(d2), 'd2layouts/d2talalayout/internal/testdata/benchmark');
const files = (await readdir(fixtures, { withFileTypes: true }))
  .filter((entry) => entry.isFile() && entry.name.endsWith('.json'))
  .map((entry) => entry.name)
  .sort();
assert.equal(files.length, 19);

for (const filename of files) {
  const input = await readFile(join(fixtures, filename), 'utf8');
  const original = JSON.parse(input);
  const result = JSON.parse(
    execFileSync(resolve(native), ['--source-pipeline-graph'], {
      encoding: 'utf8',
      // Preserve the original integer entity IDs as text on the wire.
      input: `{"graph":${input},"seed":123,"stage_count":0}`,
      timeout: 30_000,
      maxBuffer: 16_000_000,
    })
  );
  for (const field of ['nodes', 'edges']) {
    assert.equal(result[field].length, (original[field] ?? []).length, `${filename}/${field}`);
  }
}
console.log('All 19 original benchmark graphs decode with their original node and edge counts.');
