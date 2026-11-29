import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, native, capture] = process.argv.slice(2);
assert(d2 && native, 'Pass the pinned D2 checkout and native probe.');
const prefix = 'TALA_SOURCE_ROUTED_COMPOUND ';
const lines = await observeSourceTest(d2, {
  observer: 'trace-source-compound-routes-test.go.txt',
  packageName: 'engine',
  testPattern:
    '^(TestPilotSourceRoutedCompoundCandidate|TestPilotSourceCompoundAdmission|TestCompoundCandidate.*|TestCompoundAdmission.*)$',
});
const rows = lines
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(rows.length, 14);
const actual = JSON.parse(
  execFileSync(resolve(native), ['--source-routed-compound-candidate'], {
    input: JSON.stringify(rows.map((row) => row.input)),
    encoding: 'utf8',
    timeout: 90_000,
    maxBuffer: 16_000_000,
  })
);
assert.equal(actual.length, rows.length);
for (const [index, { name, expected }] of rows.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
if (capture) {
  await writeFile(
    resolve(capture),
    `[\n${rows.map((row) => JSON.stringify(row)).join(',\n')}\n]\n`
  );
} else {
  const pinned = new URL(
    '../../crates/ferrigura-tala/src/source_engine/compound_candidate/pinned-routed-compound.json',
    import.meta.url
  );
  assert.deepEqual(rows, JSON.parse(await readFile(pinned, 'utf8')));
}
console.log(`${rows.length} complete routed compound candidates and cancellations match Go.`);

const admissionPrefix = 'TALA_SOURCE_COMPOUND_ADMISSION ';
const admissions = lines
  .filter((line) => line.startsWith(admissionPrefix))
  .map((line) => JSON.parse(line.slice(admissionPrefix.length)));
assert.equal(admissions.length, 3);
const tested = JSON.parse(
  execFileSync(resolve(native), ['--source-compound-admission'], {
    input: JSON.stringify(admissions.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 90_000,
    maxBuffer: 16_000_000,
  })
);
assert.equal(tested.length, admissions.length);
for (const [index, { name, expected }] of admissions.entries()) {
  assert.deepEqual(tested[index], expected, name);
}
const admissionFixture = new URL(
  '../../crates/ferrigura-tala/src/source_engine/compound_candidate/pinned-admission.json',
  import.meta.url
);
assert.deepEqual(admissions, JSON.parse(await readFile(admissionFixture, 'utf8')));
console.log('Compound lane admission, wider-placement rejection, and cancellation match Go.');
