// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

function replace(source, original, replacement) {
  assert.equal(source.split(original).length, 2, original);
  return source.replace(original, replacement);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-sort-image-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: '^Test(ContainerOrderMatchesSortSlice|GeometryImageEqualMatchesMapFingerprint)$',
  sourceHooks: {
    'container_order_test.go'(source) {
      const marker = 'if !slices.Equal(legacy, current) {';
      return replace(source, marker, 'observeContainerOrder(trial, nodes, current)\n\t\t' + marker);
    },
    'geometry_image_test.go'(source) {
      source = replace(
        source,
        'ref := captureReferenceGeometry(g)',
        'ref := captureReferenceGeometry(g)\n\t\tvar nodeID EntityID\n\t\tmutation := -1'
      );
      source = replace(
        source,
        'switch rng.Intn(6) {',
        'nodeID = node.ID\n\t\t\tmutation = rng.Intn(6)\n\t\t\tswitch mutation {'
      );
      return replace(
        source,
        'if got := before.Equal(&after); got != want {',
        'got := before.Equal(&after)\n\t\tobserveGeometryImage(seed, got, want, nodeID, mutation, len(g.Nodes), len(ref.nodes))\n\t\tif got != want {'
      );
    },
  },
});
const rust = [
  'source_container_wrapping_order_matches_pinned_sort_slice',
  'source_geometry_image_matches_independent_map_fingerprint',
].flatMap((filter) =>
  execFileSync(resolve(nativeTests), [filter, '--nocapture', '--test-threads=1'], {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 4_000_000,
  }).split('\n')
);

function observations(lines) {
  const prefix = 'TALA_LAYOUTGRAPH_SORT_IMAGE ';
  const result = new Map();
  for (const line of lines) {
    const start = line.indexOf(prefix);
    if (start < 0) continue;
    const [name, observed] = JSON.parse(line.slice(start + prefix.length));
    assert(!result.has(name), name);
    result.set(name, observed);
  }
  return result;
}
const expected = observations(go);
const actual = observations(rust);
assert.equal(expected.size, 3400);
assert.equal(actual.size, expected.size);
let digest = 0xcbf29ce484222325n;
for (let trial = 0; trial < 3000; trial++) {
  const sorted = expected.get(`container order ${trial}`);
  for (const slot of sorted)
    digest = BigInt.asUintN(64, (digest ^ BigInt(slot + 1)) * 0x100000001b3n);
  digest = BigInt.asUintN(64, digest * 0x100000001b3n);
}
console.log(`Pinned Go container permutation digest ${digest.toString(16)}.`);
for (const [name, outcome] of expected) {
  assert.deepEqual(actual.get(name), outcome, name);
}
console.log(
  'Matched 3,000 container permutations and all 400 geometry image histories against pinned Go.'
);
