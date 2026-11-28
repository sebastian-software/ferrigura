// Compare all route flavors and the selected paths for positioned compounds.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { measured } from './fixtures/selected-orientation.mjs';

const [reference, traced, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && traced && rust, 'Pass the Go, traced Go and native Rust executables.');
const rawPrefix = 'TALA_PILOT_RAW_ROUTES ';
const selectedPrefix = 'TALA_PILOT_SELECTED_ROUTES ';
let passCount = 0;
let pathCount = 0;
const fixtures = await Promise.all(
  ['library-architecture', 'native-boundary', 'service-mesh'].map(async (name) => ({
    name,
    input: await readFile(new URL(`captures/${name}.measured.json`, import.meta.url), 'utf8'),
    grouped: false,
  }))
);
const groups = JSON.parse(
  await readFile(new URL('fixtures/compound-clusters.json', import.meta.url), 'utf8')
);
for (const fixture of groups) {
  fixtures.push({ name: fixture.name, input: JSON.stringify(measured(fixture)), grouped: true });
}
for (const name of ['with-separated-cluster-lanes', 'with-clustered-straight-candidate']) {
  const input = await readFile(
    new URL(`fixtures/nested-clusters/${name}.measured.json`, import.meta.url),
    'utf8'
  );
  fixtures.push({ name, input, grouped: true });
}
for (const { name: fixture, input, grouped } of fixtures) {
  const options = { input, encoding: 'utf8', timeout: 60_000, maxBuffer: 64_000_000 };
  const graph = JSON.parse(input);
  const translated = grouped ? JSON.parse(execFileSync(rust, ['--translate'], options)) : null;
  const routingOrder = grouped
    ? JSON.parse(execFileSync(rust, ['--compound-routing-order'], options))
    : null;
  for (const seed of [1, 2, 3]) {
    const flags = ['--seed', String(seed)];
    const trace = spawnSync(traced, flags, {
      ...options,
      env: {
        ...process.env,
        TALA_PILOT_TRACE_RAW_ROUTES: '1',
        TALA_PILOT_TRACE_GROUPED_RAW_ROUTES: grouped ? '1' : '0',
      },
    });
    assert.ifError(trace.error);
    assert.equal(trace.status, 0, trace.stderr);
    assert.equal(trace.stdout, execFileSync(reference, flags, options));
    const passes = routingPasses(trace.stderr);
    assert(passes.length > 0, `${fixture} seed ${seed} did not capture any compound routes`);
    for (const [index, { flavors, selected }] of passes.entries()) {
      const positioned = flavors[0]?.input;
      const label = `${fixture} seed ${seed} pass ${index + 1}`;
      assert.equal(flavors.length, 3, label);
      assert(positioned?.frames, label);
      assert.equal(Boolean(positioned.clusters?.length), grouped, label);
      for (const entry of flavors) assert.deepEqual(entry.input, positioned, label);
      const observed = JSON.parse(
        execFileSync(rust, ['--raw-route-flavors'], {
          ...options,
          input: JSON.stringify(positioned),
        })
      );
      assert.equal(
        new Set(observed.flavors.map(({ flavor }) => flavor)).size,
        flavors.length,
        label
      );
      const expected = observed.flavors.map(({ flavor }) => {
        const capture = flavors.find((entry) => entry.flavor === flavor);
        assert(capture, `${label} is missing ${flavor}`);
        return { flavor, cost: capture.cost, routes: capture.routes };
      });
      assert.deepEqual(observed.flavors, expected, `${label} raw paths and costs`);
      assert.deepEqual(observed.selected, selected, `${label} selected materialized paths`);
      if (grouped) {
        const slots = new Map(translated.nodes.map(({ id }, index) => [String(id), index]));
        const canonical = positioned.nodeIds.map((id) => slots.get(id));
        assert(canonical.every(Number.isInteger), label);
        assert.equal(routingOrder.subgraphs.length, 1, label);
        assert.deepEqual(canonical, routingOrder.subgraphs[0].nodes, label);
        const routes = JSON.parse(
          execFileSync(rust, ['--compound-route-positioned'], {
            ...options,
            input: JSON.stringify({
              graph,
              nodes: positioned.nodes.map((body, index) => ({
                ...body,
                id: graph.nodes[translated.nodes[canonical[index]].inputIndex].id,
              })),
              clusters: positioned.clusters.map((cluster) => ({
                ...cluster,
                members: cluster.members.map((index) => canonical[index]),
              })),
            }),
          })
        );
        assert.deepEqual(
          selected.routes.map(({ edge, points }) => ({
            edge,
            points: routes[routingOrder.subgraphs[0].edges[edge]].points.map(({ x, y }) => [x, y]),
          })),
          selected.routes,
          `${label} authored pipeline paths`
        );
      }
      passCount++;
      pathCount += expected.reduce((total, { routes }) => total + routes.length, 0);
    }
  }
}
console.log(
  `Matched ${pathCount} raw paths and ${passCount} selected materializations on nested rectangles.`
);

function routingPasses(output) {
  const passes = [];
  let flavors = [];
  for (const line of output.split('\n')) {
    if (line.startsWith(rawPrefix)) {
      const capture = JSON.parse(line.slice(rawPrefix.length));
      if (capture.input.frames) flavors.push(capture);
    }
    if (line.startsWith(selectedPrefix) && flavors.length > 0) {
      passes.push({ flavors, selected: JSON.parse(line.slice(selectedPrefix.length)) });
      flavors = [];
    }
  }
  assert.equal(flavors.length, 0, 'An unfinished raw compound routing pass was recorded');
  return passes;
}
