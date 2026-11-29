// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
delete process.env.SKIP_GRAPH_DIFF_TESTS;
const original = await observeSourceTest(checkout, {
  observer: 'trace-source-engine-ovg-goldens-test.go.txt',
  packageName: 'engine',
  testPattern: '^TestBuildOVGFromGraph$',
  sourceHooks: {
    'ovg_routing_integration_test.go': (source) => {
      const dependency = '\n\t"github.com/d2lang/util-go/diff"';
      const compare = 'diff.TestdataJSON(goldenBase, snapshot.ovg)';
      for (const anchor of [dependency, compare]) assert.equal(source.split(anchor).length, 2);
      return source
        .replace(dependency, '')
        .replace(compare, 'observeOriginalOVGSnapshot(goldenBase, snapshot.ovg)');
    },
  },
});
const root = join(resolve(checkout), 'd2layouts/d2talalayout/internal/testdata/ovg');
const replay = new URL(
  '../../crates/ferrigura-tala/src/source_engine/pipeline_graph_proof/tests/ovg/',
  import.meta.url
);
const coordinate = new DataView(new ArrayBuffer(8));
function fingerprint(points) {
  let digest = 0xcbf29ce484222325n;
  for (const { x, y } of points) {
    for (const scalar of [x, y]) {
      coordinate.setFloat64(0, scalar);
      digest = BigInt.asUintN(64, (digest ^ coordinate.getBigUint64(0)) * 0x100000001b3n);
    }
  }
  return digest.toString(16).padStart(16, '0');
}

const checked = [];
const receipts = [];
const decoded = new Map();
for (const entry of (await readdir(root, { withFileTypes: true }))
  .filter((entry) => entry.isDirectory())
  .sort((a, b) => a.name.localeCompare(b.name))) {
  const name = entry.name;
  const input = await readFile(join(root, name, 'graph.input.json'));
  assert.deepEqual(await readFile(new URL(`${name}.input.json`, replay)), input);
  const goldens = (await readdir(join(root, name)))
    .filter((file) => /^ovg_\d+\.exp\.json$/.test(file))
    .sort();
  const visibility = [];
  const graphs = [];
  for (const file of goldens) {
    checked.push(`${name}/${file.replace('.exp.json', '')}`);
    const { nodes, edges } = JSON.parse(await readFile(join(root, name, file), 'utf8'));
    graphs.push({ nodes, edges });
    visibility.push({
      nodes: nodes.length,
      edges: edges.length,
      pointBits: fingerprint(nodes),
      edgeBits: fingerprint(edges.flatMap(({ from, to }) => [from, to])),
    });
  }
  decoded.set(name, graphs);
  receipts.push({ name, visibility });
}

const prefix = 'TALA_SOURCE_ENGINE_OVG ';
assert.deepEqual(
  original
    .filter((line) => line.startsWith(prefix))
    .map((line) => line.slice(prefix.length))
    .sort(),
  checked.sort()
);
assert.deepEqual(JSON.parse(await readFile(new URL('snapshots.json', replay), 'utf8')), receipts);
const temp = await mkdtemp(join(tmpdir(), 'tala-engine-ovg-'));
try {
  const native = execFileSync(
    resolve(nativeTests),
    ['source_pipeline_original_ovg_snapshots_match_all_goldens', '--nocapture'],
    {
      encoding: 'utf8',
      env: { ...process.env, TALA_ENGINE_OVG_DUMP: temp },
      timeout: 180_000,
    }
  );
  assert.match(native, /test result: ok\. 1 passed;/);
  for (const [name, graphs] of decoded) {
    assert.deepEqual(JSON.parse(await readFile(join(temp, `${name}.json`), 'utf8')), graphs, name);
  }
} finally {
  await rm(temp, { recursive: true, force: true });
}
console.log(`Matched all ${checked.length} original Go and native engine visibility snapshots.`);
