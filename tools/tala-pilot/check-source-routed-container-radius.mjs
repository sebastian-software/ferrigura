import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = await observeSourceTest(d2, {
  observer: 'trace-source-routed-container-radius-test.go.txt',
  packageName: 'packing',
  testPattern: '^TestRoutedContainerDefaultEdgeBorderRadiusMatchesRenderer$',
  sourceHooks: {
    'routed_container_test.go': (source) => {
      const check =
        'func TestRoutedContainerDefaultEdgeBorderRadiusMatchesRenderer(t *testing.T) {';
      assert.equal(source.split(check).length, 2);
      return source.replace(check, check + '\n\temitFerriguraRoutedContainerRadius()');
    },
  },
});
const rust = execFileSync(
  resolve(tests),
  ['routed_container_uses_the_original_renderer_default_border_radius', '--nocapture'],
  { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 }
).split('\n');
const receipts = (lines) =>
  lines.filter((line) => line.startsWith('FERRIGURA_ROUTED_CONTAINER_RADIUS '));
const expected = receipts(go);
assert.equal(expected.length, 1);
assert.deepEqual(receipts(rust), expected);
console.log('The native routed-container default matches the pinned D2 renderer exactly.');
