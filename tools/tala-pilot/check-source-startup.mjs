// Compare actual early layout stages and both PRNG streams with the pinned Go engine.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const observed = await observeSourceTest(checkout, {
  observer: 'trace-source-startup-test.go.txt',
  packageName: 'engine',
  testPattern: '^TestPilotSourceStartup$',
});
const prefix = 'TALA_SOURCE_STARTUP ';
const captures = observed
  .filter((line) => line.startsWith(prefix))
  .map((line) => JSON.parse(line.slice(prefix.length)));
assert.equal(captures.length, 296);
for (const { name, expected, input } of captures) {
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-startup'], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      timeout: 20_000,
    })
  );
  assert.deepEqual(actual, expected, name);
}
console.log(
  `Matched ${captures.length} end-of-stage source checkpoints and both Go random streams.`
);
