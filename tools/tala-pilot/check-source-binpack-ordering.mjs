import assert from 'node:assert/strict';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout] = process.argv.slice(2);
const prefix = 'FERRIGURA_PACK_ORDERING ';
const results = (
  await observeSourceTest(checkout, {
    observer: 'trace-source-binpack-ordering-test.go.txt',
    packageName: 'packing',
    testPattern: '^TestFerriguraSourceBinPackOrdering$',
  })
)
  .filter((line) => line.startsWith(prefix))
  .map((line) => line.slice(prefix.length));
assert.equal(results.length, 1500);
console.log(results.join('\n'));
