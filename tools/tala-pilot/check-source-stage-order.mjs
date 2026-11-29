// Compare the source engine's ordered stages with the live pinned Go driver.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && tracedReference && rust, 'Pass the clean Go, traced Go, and Rust binaries');
const input = await readFile(
  new URL('captures/observatory-services.measured.json', import.meta.url),
  'utf8'
);
const args = ['--seed', '1'];
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
const plain = execFileSync(reference, args, { ...options, input });
const observed = spawnSync(tracedReference, args, {
  ...options,
  input,
  env: { ...process.env, TALA_PILOT_TRACE_STAGE_ORDER: '1' },
});
assert.ifError(observed.error);
assert.equal(observed.status, 0, observed.stderr);
assert.equal(observed.stdout, plain, 'Tracing changed the Go layout');
const prefix = 'TALA_PILOT_STAGE_ORDER ';
const stages = observed.stderr
  .split('\n')
  .filter((line) => line.startsWith(prefix))
  .map((line) => line.slice(prefix.length));
assert.equal(stages.length, 37, 'Expected a complete pinned Go stage sequence');
const native = JSON.parse(execFileSync(rust, ['--source-stage-order'], options));
assert.deepEqual(native, stages);
console.log(`Matched all ${stages.length} source stage positions, including repeated stages.`);
