// Compare the live Go sizeless placement stage, saved geometry, and the Rust implementation.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { isDeepStrictEqual } from 'node:util';

const [reference, tracedReference, rust, bodyReference] = process.argv
  .slice(2)
  .map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'usage: node check-sizeless-placement.mjs <Go> <traced Go> <Rust> [body-traced Go]'
);

// The stored stages were recorded from this input, which does not follow
// renderer changes to the Observatory capture.
const input = await readFile(
  new URL('recorded-inputs/observatory-services.measured.json', import.meta.url),
  'utf8'
);
const measuredGraph = JSON.parse(input);
const { edgeLabels, obstacleOrder, entityOrder, seeds } = await readFixture(
  'sizeless/observatory.json'
);
const initialization = await readFixture('initialize/fixtures.json');
const { graph } = initialization.find(({ name }) => name === 'Cyclic observatory services');
assert.equal(edgeLabels.length, graph.edges.length);
for (const [index, edge] of graph.edges.entries()) {
  assert.equal(edge.id, edgeLabels[index].id);
  Object.assign(edge, edgeLabels[index]);
}
const options = { input, encoding: 'utf8', maxBuffer: 8_000_000, timeout: 30_000 };
const baseline = execFileSync(reference, ['--default'], options);
const trace = spawnSync(tracedReference, ['--default'], {
  ...options,
  env: {
    ...process.env,
    TALA_PILOT_TRACE_SIZELESS: '1',
    TALA_PILOT_TRACE_SIZED_ITERATIONS: '1',
  },
});
assert.ifError(trace.error);
assert.equal(trace.status, 0, trace.stderr);
assert.equal(trace.stdout, baseline, 'Tracing changed the final pinned Go layout');

const captures = traceEntries(trace.stderr, 'TALA_PILOT_SIZELESS ');
const iterations = traceEntries(trace.stderr, 'TALA_PILOT_SIZED_ITERATION ');
const bodyStages = bodyReference ? collectBodyStages() : [];
assert.equal(captures.length, seeds.length * 11, 'Expected all stages for each default seed');

for (const {
  seed,
  firstPass,
  fullPhase,
  sizedTransition,
  firstSizedCandidates,
  firstSizedEdgeCosts,
  firstSizedMove,
  firstSizedPass,
  firstSizedCompaction,
  sizedPhase,
  directedComponent,
  placedComponent,
  routingBodies,
} of seeds) {
  const stages = [
    ['firstPass', '--sizeless-first-pass', firstPass],
    ['fullPhase', '--sizeless-phase', fullPhase],
    ['sizedTransition', '--sized-transition', sizedTransition],
    ['firstSizedCandidates', '--first-sized-candidates', firstSizedCandidates],
    ['firstSizedEdgeCosts', '--first-sized-edge-costs', firstSizedEdgeCosts],
    ['firstSizedMove', '--first-sized-move', firstSizedMove],
    ['firstSizedPass', '--first-sized-pass', firstSizedPass],
    ['firstSizedCompaction', '--first-sized-compaction', firstSizedCompaction],
    ['sizedPhase', '--sized-phase', sizedPhase],
    ['directedComponent', '--direct-flat-component', directedComponent],
    ['placedComponent', '--place-flat-component', placedComponent],
  ];
  const request = JSON.stringify({ graph, seed, obstacleOrder, entityOrder });
  for (const [stage, command, expected] of stages) {
    const capture = captures.find((item) => item.seed === seed && item.stage === stage);
    assert(capture, `Missing Go trace for ${stage}, seed ${seed}`);
    assert.deepEqual(capture.graph, graph, `${stage}, seed ${seed}: placement input changed`);
    assert.deepEqual(
      capture.obstacleOrder,
      obstacleOrder,
      `${stage}, seed ${seed}: Go obstruction order changed`
    );
    assert.deepEqual(
      capture.entityOrder,
      entityOrder,
      `${stage}, seed ${seed}: Go numeric entity order changed`
    );
    const compare = stage === 'firstSizedEdgeCosts' ? assertScoresEqual : assert.deepEqual;
    compare(capture.expected, expected, `${stage}, seed ${seed}: saved Go geometry changed`);
    const run = execFileSync(rust, [command], {
      ...options,
      input: request,
    });
    compare(JSON.parse(run), capture.expected, `${stage}, seed ${seed}: native geometry differs`);
  }

  for (const [command, expected] of [
    ['--measured-sized-transition', sizedTransition],
    ['--measured-first-sized-pass', firstSizedPass],
    ['--measured-sized-phase', sizedPhase],
    ['--measured-flat-placement', placedComponent],
    ['--measured-flat-refinement', routingBodies],
  ]) {
    const run = execFileSync(rust, [command], {
      ...options,
      input: JSON.stringify({ graph: measuredGraph, seed }),
    });
    assert.deepEqual(
      JSON.parse(run),
      expected,
      `${command}: measured input differs for seed ${seed}`
    );
  }

  const expected = iterations.filter((entry) => entry.seed === seed).map((entry) => entry.value);
  assert(expected.length > 0, `Missing Go sized-optimizer snapshots for seed ${seed}`);
  const actual = execFileSync(rust, ['--sized-phase-snapshots'], { ...options, input: request });
  assert.deepEqual(
    JSON.parse(actual),
    expected,
    `Sized-optimizer coordinates differ for seed ${seed}`
  );
  if (bodyReference) {
    checkBodyStages(seed, request, placedComponent, { routingBodies });
  }
}
console.log(
  `Matched ${captures.length} seeded placement stages and ${iterations.length} sized-optimizer snapshots with pinned Go. The measured input matches ${seeds.length * 5} times.`
);

const islandInput = await readFile(
  new URL('placement-islands.measured.json', import.meta.url),
  'utf8'
);
checkIslandJoins(islandInput);
const entityOrderInput = await readFile(
  new URL('placement-entity-order.measured.json', import.meta.url),
  'utf8'
);
checkEntityOrder(entityOrderInput);
const workshopInput = await readFile(
  new URL('captures/workshop-edges.measured.json', import.meta.url),
  'utf8'
);
checkSeparateComponents(workshopInput);
const multipleLoopsInput = await readFile(
  new URL('placement-multiple-loops.measured.json', import.meta.url),
  'utf8'
);
checkMultipleLoops(multipleLoopsInput);
if (bodyReference) {
  const loopInput = await readFile(
    new URL('placement-loop-refinement.measured.json', import.meta.url),
    'utf8'
  );
  checkLoopRefinement(loopInput);
  const binPackInput = await readFile(
    new URL('placement-binpack.measured.json', import.meta.url),
    'utf8'
  );
  checkBinPack(binPackInput);
}

function traceEntries(output, prefix) {
  return output
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
}

if (bodyReference) {
  console.log(`Matched ${seeds.length * 10} post-placement body refinements with pinned Go.`);
}

function checkIslandJoins(measured) {
  const graphOptions = { ...options, input: measured };
  const plain = execFileSync(reference, ['--default'], graphOptions);
  const run = spawnSync(tracedReference, ['--default'], {
    ...graphOptions,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_SIZELESS: '1',
      TALA_PILOT_TRACE_SIZED_ITERATIONS: '1',
      TALA_PILOT_TRACE_SIZED_ISLAND_JOIN: '1',
    },
  });
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, plain, 'Island tracing changed the final pinned Go layout');

  const prepared = traceEntries(run.stderr, 'TALA_PILOT_SIZELESS ').filter(
    ({ stage }) => stage === 'firstSizedCompaction'
  );
  assert.deepEqual(
    prepared.map(({ seed }) => seed).sort(),
    [1, 2, 3],
    'Expected one prepared placement component per seed'
  );

  const history = traceEntries(run.stderr, 'TALA_PILOT_SIZED_ITERATION ');
  let movingJoins = 0;
  let compared = 0;
  for (const { seed, graph, obstacleOrder, entityOrder } of prepared) {
    const seedHistory = history.filter((entry) => entry.seed === seed).map((entry) => entry.value);
    const before = seedHistory.filter(({ step }) => step === 'beforeIslandJoin');
    const finished = seedHistory.filter(({ step }) => step === 'compaction');
    assert(before.length > 0);
    assert.equal(before.length, finished.length);
    for (const [index, capture] of before.entries()) {
      assert.equal(capture.iteration, finished[index].iteration);
      if (JSON.stringify(capture.positions) !== JSON.stringify(finished[index].positions)) {
        movingJoins++;
      }
    }
    const expected = seedHistory.filter(({ step }) => step !== 'beforeIslandJoin');
    const actual = execFileSync(rust, ['--sized-phase-snapshots'], {
      ...options,
      input: JSON.stringify({ graph, seed, obstacleOrder, entityOrder }),
    });
    assert.deepEqual(JSON.parse(actual), expected, `Island fixture, seed ${seed}`);
    compared += expected.length;
  }
  assert(movingJoins > 0, 'The pinned fixture must exercise actual island movement');
  console.log(`Matched ${compared} island fixture snapshots with ${movingJoins} moving joins.`);
}

function checkEntityOrder(measured) {
  const graphOptions = { ...options, input: measured };
  const plain = execFileSync(reference, ['--default'], graphOptions);
  const run = spawnSync(tracedReference, ['--default'], {
    ...graphOptions,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_SIZELESS: '1',
    },
  });
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, plain, 'Entity order tracing changed the final pinned Go layout');
  const captures = traceEntries(run.stderr, 'TALA_PILOT_SIZELESS ').filter(
    ({ stage }) => stage === 'fullPhase'
  );
  assert.equal(captures.length, 3, 'Expected three sizeless results');
  let orderMatters = false;
  for (const { graph, seed, obstacleOrder, entityOrder, expected } of captures) {
    const native = (order) =>
      JSON.parse(
        execFileSync(rust, ['--sizeless-phase'], {
          ...options,
          input: JSON.stringify({ graph, seed, entityOrder: order }),
        })
      );
    assert.notDeepEqual(entityOrder, obstacleOrder);
    assert.deepEqual(native(entityOrder), expected, `Entity order fixture, seed ${seed}`);
    orderMatters ||= !isDeepStrictEqual(native(obstacleOrder), expected);
  }
  assert(orderMatters, 'The pinned fixture must distinguish numeric entity and authored order');
  console.log('Matched all three sizeless runs on the numeric entity-order fixture.');
}

function checkSeparateComponents(measured) {
  const graphOptions = { ...options, input: measured };
  const plain = execFileSync(reference, ['--default'], graphOptions);
  const run = spawnSync(tracedReference, ['--default'], {
    ...graphOptions,
    env: { ...process.env, TALA_PILOT_TRACE_SIZELESS: '1' },
  });
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, plain, 'Component tracing changed the final pinned Go layout');

  const captures = traceEntries(run.stderr, 'TALA_PILOT_SIZELESS ');
  const packed = captures.filter(({ stage }) => stage === 'placedComponent');
  assert.deepEqual(packed.map(({ seed }) => seed).sort(), [1, 2, 3]);
  const workshopStages = bodyReference ? collectBodyStages(graphOptions, plain) : [];
  const stages = new Map([
    ['firstPass', '--sizeless-first-pass'],
    ['fullPhase', '--sizeless-phase'],
    ['sizedTransition', '--sized-transition'],
    ['firstSizedCandidates', '--first-sized-candidates'],
    ['firstSizedEdgeCosts', '--first-sized-edge-costs'],
    ['firstSizedMove', '--first-sized-move'],
    ['firstSizedPass', '--first-sized-pass'],
    ['firstSizedCompaction', '--first-sized-compaction'],
    ['sizedPhase', '--sized-phase'],
    ['directedComponent', '--direct-flat-component'],
  ]);
  for (const { graph, seed, expected, obstacleOrder, entityOrder } of packed) {
    const components = [];
    for (const capture of captures.filter((entry) => entry.seed === seed)) {
      const command = stages.get(capture.stage);
      if (!command) continue;
      const actual = JSON.parse(
        execFileSync(rust, [command], {
          ...options,
          input: JSON.stringify(capture),
        })
      );
      const compare =
        capture.stage === 'firstSizedEdgeCosts' ? assertScoresEqual : assert.deepEqual;
      compare(actual, capture.expected, `Workshop ${capture.stage}, seed ${seed}`);
      if (capture.stage === 'directedComponent') {
        components.push(actual);
      }
    }
    assert.deepEqual(
      components.map((component) => component.length),
      [2, 2, 1]
    );
    const packedOutput = execFileSync(rust, ['--combine-flat-components'], {
      ...options,
      input: JSON.stringify({ graph, components }),
    });
    const bodies = JSON.parse(packedOutput).flat();
    assert.deepEqual(bodies, expected, `Workshop component packing, seed ${seed}`);
    if (bodyReference) {
      const request = JSON.stringify({ graph, seed, obstacleOrder, entityOrder, bodies });
      checkBodyStages(seed, request, bodies, {
        order: obstacleOrder,
        stagesBySeed: workshopStages,
      });
      const routing = workshopStages.find(
        (stage) => stage.seed === seed && stage.stage === 'Rescale'
      );
      assert(routing, `Missing Workshop routing bodies for seed ${seed}`);
      const fromMeasurements = execFileSync(rust, ['--measured-split-flat-refinement'], {
        ...options,
        input: JSON.stringify({ graph: JSON.parse(measured), seed }),
      });
      assert.deepEqual(
        JSON.parse(fromMeasurements),
        routing.nodes,
        `Measured Workshop, seed ${seed}`
      );
    }
  }
  console.log(
    'Matched Workshop placement and packing of three rigid components for each default seed.'
  );
}

function checkMultipleLoops(measured) {
  const graphOptions = { ...options, input: measured };
  const plain = execFileSync(reference, ['--default'], graphOptions);
  const run = spawnSync(tracedReference, ['--default'], {
    ...graphOptions,
    env: { ...process.env, TALA_PILOT_TRACE_SIZELESS: '1' },
  });
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, plain, 'Multiple-loop tracing changed the final pinned Go layout');
  const captures = traceEntries(run.stderr, 'TALA_PILOT_SIZELESS ');
  const stages = new Map([
    ['sizedTransition', '--sized-transition'],
    ['firstSizedCandidates', '--first-sized-candidates'],
    ['firstSizedPass', '--first-sized-pass'],
    ['sizedPhase', '--sized-phase'],
    ['placedComponent', '--place-flat-component'],
  ]);
  for (const [stage, command] of stages) {
    const entries = captures.filter((entry) => entry.stage === stage);
    assert.deepEqual(entries.map(({ seed }) => seed).sort(), [1, 2, 3]);
    for (const entry of entries) {
      const loops = entry.graph.edges.filter((edge) => edge.source === edge.target);
      assert.equal(loops.length, 6);
      assert.equal(new Set(loops.map((edge) => edge.source)).size, 1);
      assert.deepEqual(
        JSON.parse(execFileSync(rust, [command], { ...options, input: JSON.stringify(entry) })),
        entry.expected,
        `Multiple loops, ${stage}, seed ${entry.seed}`
      );
    }
  }
  console.log('Matched placement with six loops on the same host for each default seed.');
}

function checkLoopRefinement(measured) {
  const graphOptions = { ...options, input: measured };
  const plain = execFileSync(reference, ['--default'], graphOptions);
  const run = spawnSync(tracedReference, ['--default'], {
    ...graphOptions,
    env: { ...process.env, TALA_PILOT_TRACE_SIZELESS: '1' },
  });
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, plain, 'Loop refinement tracing changed the final pinned Go layout');
  const captures = traceEntries(run.stderr, 'TALA_PILOT_SIZELESS ').filter(
    ({ stage }) => stage === 'placedComponent'
  );
  assert.deepEqual(captures.map(({ seed }) => seed).sort(), [1, 2, 3]);
  const allBodies = collectBodyStages(graphOptions, plain, {
    TALA_PILOT_TRACE_DEJITTER_ROUTES: '1',
  });
  for (const { graph, seed, obstacleOrder, entityOrder, expected } of captures) {
    const request = JSON.stringify({ graph, seed, obstacleOrder, entityOrder });
    checkBodyStages(seed, request, expected, {
      order: obstacleOrder,
      stagesBySeed: allBodies,
      afterRouting: false,
    });
  }
  for (const target of [15, 16]) {
    assert(
      captures.some(({ seed }) => {
        const byStage = allBodies.filter((entry) => entry.seed === seed);
        const from = byStage.find(({ index }) => index === target - 1);
        const to = byStage.find(({ index }) => index === target);
        return !isDeepStrictEqual(from?.nodes, to?.nodes);
      }),
      `Loop refinement fixture must move at stage ${target}`
    );
  }
  checkDejitter(JSON.parse(measured), allBodies);
  console.log('Matched all three defaults for loop-aware symmetry and equidistance.');
}

function capturedLayout({ nodes, routes }, edges) {
  const byIndex = new Map(routes.map(({ index, points }) => [index, points]));
  assert.equal(byIndex.size, edges.length);
  return {
    nodes,
    edges: edges.map(({ id }, index) => {
      const points = byIndex.get(index);
      assert(points, `Missing Go route for edge ${id}`);
      return { id, points, label: null };
    }),
  };
}

function checkDejitter(source, bodyCaptures) {
  const bodyById = new Map(source.nodes.map((node) => [node.id, node]));
  const labeledLoops = source.edges.filter(
    ({ source, target, label }) => source === target && label
  );
  let movedLoop = false;
  for (const seed of [1, 2, 3]) {
    const capture = (stage) => bodyCaptures.find((row) => row.seed === seed && row.index === stage);
    const before = capturedLayout(capture(22), source.edges);
    const expected = capturedLayout(capture(23), source.edges);
    const graph = { ...source, nodes: before.nodes.map(({ id }) => bodyById.get(id)) };
    const obstacleOrder = before.nodes.map((_, index) => index);
    const [moved, actual] = JSON.parse(
      execFileSync(rust, ['--dejitter-flat-routes'], {
        ...options,
        input: JSON.stringify({ graph, obstacleOrder, layout: before }),
      })
    );
    assert.deepEqual(actual, expected, `Loop-aware dejitter, seed ${seed}`);
    assert.equal(moved, !isDeepStrictEqual(before, expected));

    movedLoop ||= labeledLoops.some(
      ({ source, id }) =>
        !isDeepStrictEqual(
          before.nodes.find((node) => node.id === source),
          expected.nodes.find((node) => node.id === source)
        ) &&
        !isDeepStrictEqual(
          before.edges.find((edge) => edge.id === id),
          expected.edges.find((edge) => edge.id === id)
        )
    );
  }
  assert(movedLoop, 'The fixture must move a loop host and its labeled loop');
  console.log(
    'Matched three loop-aware Dejitter stages, including movement of a labeled loop host.'
  );
}

function checkBinPack(measured) {
  const graphOptions = { ...options, input: measured };
  const plain = execFileSync(reference, ['--default'], graphOptions);
  const captures = collectBodyStages(graphOptions, plain, {
    TALA_PILOT_TRACE_PACKED_ROUTES: '1',
  });
  const source = JSON.parse(measured);
  const byId = new Map(source.nodes.map((body) => [body.id, body]));
  let routedMoves = 0;
  for (const seed of [1, 2, 3]) {
    const stages = new Map(
      captures.filter((entry) => entry.seed === seed).map((entry) => [entry.index, entry])
    );
    const before = stages.get(17);
    const expected = stages.get(18);
    assert(before && expected);
    assert.notDeepEqual(
      before.nodes,
      expected.nodes,
      `The fixture must exercise BinPack, seed ${seed}`
    );
    const graph = { ...source, nodes: before.nodes.map(({ id }) => byId.get(id)) };
    const obstacleOrder = before.nodes.map((_, index) => index);
    const actual = execFileSync(rust, ['--pack-flat-bodies'], {
      ...options,
      input: JSON.stringify({ graph, seed, obstacleOrder, bodies: before.nodes }),
    });
    assert.deepEqual(JSON.parse(actual), expected.nodes, `Pre-routing repacking, seed ${seed}`);

    const unpacked = stages.get(31);
    const packed = stages.get(32);
    assert(unpacked && packed);
    if (!isDeepStrictEqual(unpacked.nodes, packed.nodes)) routedMoves++;
    const routedGraph = { ...source, nodes: unpacked.nodes.map(({ id }) => byId.get(id)) };
    const routedOrder = unpacked.nodes.map((_, index) => index);
    const rendered = execFileSync(rust, ['--pack-flat-routes'], {
      ...options,
      input: JSON.stringify({
        graph: routedGraph,
        obstacleOrder: routedOrder,
        layout: capturedLayout(unpacked, source.edges),
      }),
    });
    assert.deepEqual(
      JSON.parse(rendered),
      capturedLayout(packed, source.edges),
      `Routed repacking, seed ${seed}`
    );
  }
  assert(routedMoves > 0, 'The fixture must translate both bodies and placed routes');
  console.log(`Matched all six BinPack stages, including ${routedMoves} post-routing move.`);
}

function collectBodyStages(traceOptions = options, original = baseline, extraEnvironment = {}) {
  const run = spawnSync(bodyReference, ['--default'], {
    ...traceOptions,
    env: { ...process.env, TALA_PILOT_TRACE_PLACEMENT_BODIES: '1', ...extraEnvironment },
  });
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, original, 'Body tracing changed the final pinned Go layout');
  return traceEntries(run.stderr, 'TALA_PILOT_PLACEMENT_BODIES ');
}

function checkBodyStages(
  seed,
  request,
  placed,
  { routingBodies, order = obstacleOrder, stagesBySeed = bodyStages, afterRouting = true }
) {
  const history = new Map(
    stagesBySeed.filter((entry) => entry.seed === seed).map(({ index, nodes }) => [index, nodes])
  );
  const byAuthoredOrder = (nodes) => order.map((index) => nodes[index]);
  assert.deepEqual(history.get(7), byAuthoredOrder(placed), `NodePlacement, seed ${seed}`);
  const stationaryStages = [13, 14, 19];
  if (afterRouting) stationaryStages.push(21, 22, 23, 24);
  for (const index of stationaryStages) {
    assert(history.has(index), `Missing Go stage ${index}, seed ${seed}`);
    assert.deepEqual(
      history.get(index),
      history.get(index - 1),
      `Go body coordinates changed at stage ${index}, seed ${seed}`
    );
  }
  const stages = new Map([
    [8, 'swapStuff'],
    [9, 'transpose'],
    [10, 'alignAxes'],
    [11, 'gapNormalization'],
    [12, 'postGapAlignAxes'],
    [15, 'balanceSymmetry'],
    [16, 'equidistance'],
    [17, 'finalAlignAxes'],
    [18, 'binPack'],
    [20, 'rescale'],
  ]);
  const actual = JSON.parse(
    execFileSync(rust, ['--flat-refinement-snapshots'], { ...options, input: request })
  ).map(({ stage, nodes }) => ({ stage, nodes: byAuthoredOrder(nodes) }));
  const expected = [...stages].map(([index, stage]) => ({ stage, nodes: history.get(index) }));
  assert.deepEqual(actual, expected, `Post-placement coordinates differ for seed ${seed}`);
  if (routingBodies) {
    assert.deepEqual(
      history.get(20),
      byAuthoredOrder(routingBodies),
      `Routing bodies, seed ${seed}`
    );
  }
}

async function readFixture(path) {
  const source = new URL('../../crates/ferrigura-tala/src/', import.meta.url);
  return JSON.parse(await readFile(new URL(path, source), 'utf8'));
}

function assertScoresEqual(actual, expected, message) {
  const { turnCost: actualTurn, edgeCosts: actualCosts, ...actualExact } = actual;
  const { turnCost: expectedTurn, edgeCosts: expectedCosts, ...expectedExact } = expected;
  assert.deepEqual(actualExact, expectedExact, message);
  assertNumericScore(actualTurn, expectedTurn, message);
  assert.equal(actualCosts.length, expectedCosts.length, message);
  for (const [index, cost] of actualCosts.entries()) {
    assertNumericScore(cost, expectedCosts[index], `${message}, candidate ${index}`);
  }
}

function assertNumericScore(actual, expected, message) {
  if (actual === null || expected === null) {
    assert.equal(actual, expected, message);
    return;
  }
  // Allow only floating-point rounding differences, well below Go's 0.0001 score threshold.
  const tolerance = 4 * Number.EPSILON * Math.max(Math.abs(actual), Math.abs(expected), 1);
  assert(Math.abs(actual - expected) <= tolerance, `${message}: ${actual} vs ${expected}`);
}
