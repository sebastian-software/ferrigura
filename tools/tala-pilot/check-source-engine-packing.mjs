import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, rust] = process.argv.slice(2);
assert(d2 && rust, 'Pass the pinned D2 checkout and the Rust test executable.');

function insertObservation(source, marker, call) {
  assert.equal(source.split(marker).length, 2);
  return source.replace(marker, marker + '\n' + call);
}

const output = await observeSourceTest(d2, {
  packageName: 'engine',
  observer: 'trace-source-engine-packing-test.go.txt',
  testPattern:
    '^Test(BinPackPreservesSquareContainerAspectRatioWithRoutedEdges|AutolayoutKeepsContainerRouteOnFinalShapeBorder|BinPackKeepsChildrenInsideAsymmetricContainer)$',
  sourceHooks: {
    'binpack_aspect_ratio_test.go': (source) =>
      insertObservation(
        source,
        'graph := createRandomGraph(context.Background(), config)',
        '\tobserveFerriguraBinPack(t, "routed-circle", graph)'
      ),
    'binpack_correctness_test.go': (source) => {
      const observed = insertObservation(
        source,
        'edge := graph.Connect(container, external)',
        '\tobserveFerriguraBinPack(t, "oval-route", graph)'
      );
      return insertObservation(
        observed,
        'graph := createRandomGraph(ctx, tt.config)',
        '\t\t\tobserveFerriguraBinPack(t, tt.name, graph)'
      );
    },
  },
});
const prefix = 'FERRIGURA_BINPACK_GRAPH ';
const fixtures = new Map(
  output
    .filter((line) => line.startsWith(prefix))
    .map((line) => {
      const [name, encoded] = line.slice(prefix.length).split(' ');
      return [name, Buffer.from(encoded, 'base64')];
    })
);
assert.deepEqual([...fixtures.keys()].sort(), ['diamond', 'oval-route', 'routed-circle', 'step']);
const root = new URL(
  '../../crates/ferrigura-tala/src/source_engine/incoming_graph_tests/packing/',
  import.meta.url
);
for (const [name, wire] of fixtures) {
  assert.deepEqual(await readFile(new URL(name + '.json', root)), wire, name);
}
const assertions = execFileSync(resolve(rust), ['source_engine::incoming_graph_tests::packing::'], {
  encoding: 'utf8',
  timeout: 60_000,
});
assert.match(assertions, /3 passed; 0 failed; 0 ignored/);
console.log('Matched four original Go pipeline fixtures and three native packing invariants.');
