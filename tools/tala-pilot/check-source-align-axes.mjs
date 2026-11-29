import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and the native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-align-axes-test.go.txt',
  packageName: 'placement',
  testPattern: '^TestPilotSourceAlignAxes$',
});
const prefix = 'TALA_SOURCE_ALIGN_AXES ';
const cases = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(cases.length, 71);
const actual = JSON.parse(
  execFileSync(resolve(rust), ['--source-align-axes'], {
    input: JSON.stringify(cases.map(({ input }) => input)),
    encoding: 'utf8',
    timeout: 20_000,
    maxBuffer: 8_000_000,
  })
);
assert.equal(actual.length, cases.length);
for (const [index, { name, expected }] of cases.entries()) {
  assert.deepEqual(actual[index], expected, name);
}
const bits = (value) => {
  const bytes = Buffer.alloc(8);
  bytes.writeDoubleBE(value);
  return bytes.toString('hex');
};
const moved = ({ input, expected }) =>
  input.graph.nodes.some(
    ({ topLeft }, node) =>
      topLeft && topLeft.some((value, axis) => bits(value) !== expected.body[node][0][axis])
  );
assert(cases.some((entry) => entry.expected.status === 'ok' && moved(entry)));
assert(
  cases.some((entry) => entry.expected.status === 'cancelled' && moved(entry)),
  'The cancellation matrix must include a pass with an earlier accepted move.'
);
const statuses = cases.reduce((counts, { expected }) => {
  counts[expected.status] = (counts[expected.status] ?? 0) + 1;
  return counts;
}, {});
console.log(
  `Matched ${cases.length} source AlignAxes outcomes (${statuses.ok} complete, ${statuses.cancelled} canceled, ${statuses.limit} limited) through native scored trials, exact bounds, work, cancellation, and rollback.`
);
