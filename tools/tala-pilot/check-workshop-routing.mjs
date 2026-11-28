// Compare Workshop component visibility and routing with the pinned Go build.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'usage: node check-workshop-routing.mjs <Go> <Go with raw and OVG overlays> <Rust>'
);

const input = await readFile(
  new URL('./captures/workshop-edges.measured.json', import.meta.url),
  'utf8'
);
const options = { encoding: 'utf8', maxBuffer: 8_000_000, timeout: 30_000 };
const exactTrace = (seed) => {
  const args = ['--seed', String(seed)];
  const baseline = execFileSync(reference, args, { ...options, input });
  const trace = spawnSync(tracedReference, args, {
    ...options,
    input,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_OVG_SEED: '1',
      TALA_PILOT_TRACE_RAW_ROUTES: '1',
    },
  });
  assert.ifError(trace.error);
  assert.equal(trace.status, 0, trace.stderr);
  assert.equal(trace.stdout, baseline, 'Workshop tracing changed Go output');
  return (prefix) =>
    trace.stderr
      .split('\n')
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)));
};

function normalizeLinks(graph) {
  const centers = new Map(graph.centersByNode.map((vertex, owner) => [vertex, owner]));
  const ordered = Array.from(graph.vertices.keys()).sort((a, b) => {
    const first = graph.vertices[a].point;
    const second = graph.vertices[b].point;
    return (
      first.x - second.x || first.y - second.y || (centers.get(a) ?? -1) - (centers.get(b) ?? -1)
    );
  });
  const remap = new Map(ordered.map((original, index) => [original, index]));
  const mapIndex = (index) => remap.get(index);
  return {
    vertices: ordered.map((original) => graph.vertices[original]),
    centersByNode: graph.centersByNode.map(mapIndex),
    portsByNode: graph.portsByNode.map((ports) => ports.map(mapIndex)),
    links: graph.links.map((link) => link.map(mapIndex)),
    tunnelLinkCount: graph.tunnelLinkCount,
    nearPortOwners: ordered.map((original) => graph.nearPortOwners[original]),
  };
}

const order = ['ShortestToLongest', 'LongestToShortest', 'Default'];
for (const seed of [1, 2, 3]) {
  const records = exactTrace(seed);
  const routing = records('TALA_PILOT_RAW_ROUTES ');
  const selected = records('TALA_PILOT_SELECTED_ROUTES ');
  const linked = records('TALA_PILOT_OVG_LINKS ');
  assert.equal(routing.length, 6);
  assert.equal(selected.length, 2);
  assert.equal(linked.length, 2);
  for (const edgeCount of [1, 3]) {
    const description = `Workshop seed ${seed}, ${edgeCount} edges`;
    const graph = linked.find(({ edges }) => edges.length === edgeCount);
    const captures = routing.filter(({ input }) => input.edges.length === edgeCount);
    const selectedCapture = selected.find(({ routes }) => routes.length === edgeCount);
    assert(graph && selectedCapture, description);
    assert.equal(graph.nearby, 3, description);
    assert.equal(captures.length, 3, description);
    const [{ input }] = captures;
    for (const capture of captures) {
      assert.deepEqual(capture.input, input, description);
    }
    assert.deepEqual(graph.nodes, [...input.nearby, ...input.nodes], description);
    const nativeVisibility = JSON.parse(
      execFileSync(rust, ['--ovg-links'], { ...options, input: JSON.stringify(graph) })
    );
    assert.deepEqual(normalizeLinks(nativeVisibility), normalizeLinks(graph.expected), description);
    const expectedFlavors = order.map((name) => {
      const { flavor, cost, routes } = captures.find((capture) => capture.flavor === name);
      return { flavor, cost, routes };
    });
    const native = JSON.parse(
      execFileSync(rust, ['--raw-route-flavors'], { ...options, input: JSON.stringify(input) })
    );
    assert.deepEqual(native.flavors, expectedFlavors, description);
    assert.deepEqual(native.selected, selectedCapture, description);
  }
}
console.log('Matched six Workshop OVGs, all 36 raw routes and costs, and all 12 selected paths.');
