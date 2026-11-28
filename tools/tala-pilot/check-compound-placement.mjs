// Replay the live Go child placement order and proximity for authored compound scopes.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && tracedReference && rust, 'Pass the pinned Go, traced Go and Rust binaries.');

const prefix = 'TALA_PILOT_COMPOUND_PLACEMENT ';
const seeds = [1, 2, 3];
let compared = 0;
let nearCount = 0;
let herdCount = 0;
let fittedCount = 0;
let solverCount = 0;
let leafCount = 0;
let leafBodyCount = 0;
let positionedBodyCount = 0;
let frameSearchCount = 0;
let frameCostCount = 0;
let sizedFrameCount = 0;
let fittedScopeCount = 0;
let completePlacementBodyCount = 0;
for (const fixture of ['library-architecture', 'service-mesh']) {
  const input = await readFile(
    new URL(`captures/${fixture}.measured.json`, import.meta.url),
    'utf8'
  );
  const options = { input, encoding: 'utf8', maxBuffer: 8_000_000, timeout: 30_000 };
  const traced = spawnSync(tracedReference, ['--default'], {
    ...options,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_COMPOUND_PLACEMENT: '1',
      TALA_PILOT_TRACE_SIZELESS: '1',
      TALA_PILOT_TRACE_SIZELESS_NEARS: '1',
      TALA_PILOT_TRACE_SIZELESS_FRAMES: '1',
    },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(
    traced.stdout,
    execFileSync(reference, ['--default'], options),
    `${fixture}: the observer changed the final Go result`
  );
  const records = traced.stderr
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  const solverPrefix = 'TALA_PILOT_SIZELESS ';
  const solver = traced.stderr
    .split('\n')
    .filter((line) => line.startsWith(solverPrefix))
    .map((line) => JSON.parse(line.slice(solverPrefix.length)));
  for (const seed of seeds) {
    for (const [stage, command] of [
      ['firstPass', '--compound-sizeless-first-pass'],
      ['fullPhase', '--compound-sizeless-phase'],
      ['sizedTransition', '--compound-sized-transition'],
      ['firstSizedPass', '--compound-sized-first-pass'],
      ['sizedPhase', '--compound-sized-phase'],
    ]) {
      const scopes = solver.filter(
        (scope) =>
          scope.seed === seed &&
          scope.stage === stage &&
          scope.frames.every((frame) => !frame) &&
          (scope.nears.some((nears) => nears.length) || scope.herds.some(Boolean))
      );
      assert.equal(scopes.length, fixture === 'service-mesh' ? 4 : 2);
      for (const scope of scopes) {
        const actual = JSON.parse(
          execFileSync(rust, [command], { ...options, input: JSON.stringify(scope) })
        );
        assert.deepEqual(
          actual,
          scope.expected,
          `${fixture} ${stage}, seed ${seed}, ${scope.graph.nodes[0].id}`
        );
      }
      solverCount += scopes.length;
    }
  }
  for (const seed of seeds) {
    const frames = solver.filter(
      (scope) =>
        scope.seed === seed && scope.stage === 'firstSizedCandidates' && scope.frames.every(Boolean)
    );
    assert.equal(frames.length, fixture === 'service-mesh' ? 1 : 2);
    for (const scope of frames) {
      const { abductions, descendants, ...expected } = scope.expected;
      assert(abductions.length > 0);
      const frameOptions = {
        ...options,
        input: JSON.stringify({ ...scope, abductions, descendants }),
      };
      const actual = JSON.parse(execFileSync(rust, ['--compound-frame-candidates'], frameOptions));
      assert.deepEqual(actual, expected, `${fixture} first sized frame search, seed ${seed}`);
      const matching = (stage) => {
        const record = solver.find(
          (entry) =>
            entry.seed === seed &&
            entry.stage === stage &&
            entry.frameIds.length === scope.frameIds.length &&
            entry.frameIds.every((id, index) => id === scope.frameIds[index])
        );
        assert(record, `${fixture} missing frame stage ${stage} for seed ${seed}`);
        return record.expected;
      };
      const scores = JSON.parse(execFileSync(rust, ['--compound-frame-costs'], frameOptions));
      const goScores = matching('firstSizedEdgeCosts');
      assert.equal(scores.node, goScores.node);
      assert.equal(scores.turnCost, goScores.turnCost);
      assert.deepEqual(scores.symmetry, goScores.symmetry);
      assert.equal(scores.edgeCosts.length, goScores.edgeCosts.length);
      for (const [index, value] of scores.edgeCosts.entries()) {
        const want = goScores.edgeCosts[index];
        if (want === null) {
          assert.equal(value, null);
        } else {
          assert(
            value !== null &&
              Math.abs(value - want) <= 16 * Number.EPSILON * Math.max(1, Math.abs(want)),
            `${fixture} frame candidate cost ${index}, seed ${seed}. Expected ${want}, got ${value}`
          );
          frameCostCount++;
        }
      }
      for (const [stage, command] of [
        ['firstSizedPass', '--compound-frame-first-pass'],
        ['sizedPhase', '--compound-frame-sized-phase'],
      ]) {
        const bodies = JSON.parse(execFileSync(rust, [command], frameOptions));
        assert.deepEqual(bodies, matching(stage), `${fixture} frame ${stage}, seed ${seed}`);
        sizedFrameCount++;
      }
      frameSearchCount++;
    }
  }
  const actual = JSON.parse(execFileSync(rust, ['--compound-placement'], options));
  for (const seed of seeds) {
    const selected = records.filter((record) => record.seed === seed);
    const placed = selected.filter(({ stage, container }) => stage === 'fitted' && container);
    const expectedComplete = selected
      .filter(({ stage }) => stage === 'fitted')
      .map(({ container, nodes }) => ({
        container: container
          ? { id: container.id, width: container.width, height: container.height }
          : null,
        nodes: nodes.map(({ id, position, width, height }) => ({ id, position, width, height })),
      }));
    const completePlacement = JSON.parse(
      execFileSync(rust, ['--compound-node-placement'], {
        ...options,
        input: JSON.stringify({ graph: JSON.parse(input), seed }),
      })
    );
    const canonicalBodies = (stages) =>
      stages.map(({ container, nodes }) => ({
        container,
        nodes: nodes.toSorted((first, second) => first.id - second.id),
      }));
    assert.equal(expectedComplete.length, 5);
    assert.deepEqual(
      canonicalBodies(completePlacement),
      canonicalBodies(expectedComplete),
      `${fixture} complete native NodePlacement, seed ${seed}`
    );
    fittedScopeCount += completePlacement.length;
    completePlacementBodyCount += completePlacement.reduce(
      (count, { nodes }) => count + nodes.length,
      0
    );
    const expectedLeaves = placed
      .filter(({ nodes }) => nodes.every(({ container }) => !container))
      .map(({ container: { id, width, height }, nodes }) => ({
        id,
        width,
        height,
        nodes: nodes.map(({ id, position, width, height }) => ({ id, position, width, height })),
      }));
    const leaves = JSON.parse(
      execFileSync(rust, ['--compound-leaf-layout'], {
        ...options,
        input: JSON.stringify({ graph: JSON.parse(input), seed }),
      })
    );
    assert.equal(expectedLeaves.length, fixture === 'service-mesh' ? 4 : 3);
    assert.deepEqual(
      leaves,
      expectedLeaves,
      `${fixture} native leaf boxes and frames, seed ${seed}`
    );
    leafCount += leaves.length;
    leafBodyCount += leaves.reduce((count, { nodes }) => count + nodes.length, 0);
    const packedRoot = selected.find(({ stage, container }) => stage === 'fitted' && !container);
    assert(packedRoot, `${fixture} must place the complete root`);
    const positionedById = new Map(
      packedRoot.nodes.map(({ id, position, width, height }) => [
        id,
        { id, position, width, height },
      ])
    );
    const positionedLeaves = JSON.parse(
      execFileSync(rust, ['--compound-leaf-layout'], {
        ...options,
        input: JSON.stringify({
          graph: JSON.parse(input),
          seed,
          frames: expectedLeaves.map(({ id }) => positionedById.get(id)),
        }),
      })
    );
    assert.deepEqual(
      positionedLeaves,
      expectedLeaves.map((frame) => ({
        ...frame,
        nodes: frame.nodes.map(({ id }) => positionedById.get(id)),
      })),
      `${fixture} native leaf children at their placed frame origins, seed ${seed}`
    );
    positionedBodyCount += positionedLeaves.reduce((count, { nodes }) => count + nodes.length, 0);
    const expectedFitted = placed.map(({ container: { id, width, height } }) => ({
      id,
      width,
      height,
    }));
    const fitted = JSON.parse(
      execFileSync(rust, ['--compound-fitted-bounds'], {
        ...options,
        input: JSON.stringify({
          graph: JSON.parse(input),
          placed: placed.map(({ container, nodes }) => ({ id: container.id, nodes })),
        }),
      })
    );
    assert.deepEqual(fitted, expectedFitted, `${fixture} fitted frames, seed ${seed}`);
    fittedCount += fitted.length;
    const expected = selected
      .filter(({ stage }) => stage !== 'fitted')
      .map(({ stage, container, nodes, edges, abductions, childOrder }) => {
        assert(nodes.every(({ clusterVessel }) => !clusterVessel));
        return stage === 'order'
          ? {
              stage,
              container: container?.id ?? null,
              nodes: nodes.map(({ id }) => id),
              edges,
              abductions,
              childOrder,
            }
          : {
              stage,
              container: container?.id ?? null,
              nears: nodes.map(({ id, nears, herd }) => ({ id, nears, ...(herd ? { herd } : {}) })),
            };
      });
    assert.equal(expected.length, 10);
    const withoutHerds = expected.map((stage) =>
      stage.nears ? { ...stage, nears: stage.nears.map(({ id, nears }) => ({ id, nears })) } : stage
    );
    assert.deepEqual(actual, withoutHerds, `${fixture} scoped order and nears, seed ${seed}`);
    const withHerds = JSON.parse(
      execFileSync(rust, ['--compound-herds'], {
        ...options,
        input: JSON.stringify({ graph: JSON.parse(input), fitted }),
      })
    );
    assert.deepEqual(withHerds, expected, `${fixture} herd sides, seed ${seed}`);
    herdCount += withHerds.flatMap((scope) => scope.nears ?? []).filter(({ herd }) => herd).length;
    compared += actual.length;
    nearCount += actual.reduce(
      (total, stage) =>
        total + (stage.nears ?? []).reduce((subtotal, node) => subtotal + node.nears.length, 0),
      0
    );
  }
}
assert(herdCount > 0, 'The fixtures must constrain child sides.');
assert(nearCount > 0, 'The fixtures must create real proximity hints.');
console.log(
  `Matched ${compared} compound scope checkpoints with ${nearCount} proximity references and ${herdCount} herd sides, and ${fittedCount} fitted frames against pinned Go.`
);
console.log(
  `Matched ${solverCount} seeded local placement checkpoints with active proximity scoring.`
);
console.log(
  `Matched ${leafCount} fitted leaf frames and ${leafBodyCount} placed children directly from measured input.`
);
console.log(
  `Matched ${positionedBodyCount} placed children after synchronizing their frame origins.`
);
console.log(
  `Matched ${frameSearchCount} seeded candidate searches for enclosing frames with rebound endpoints.`
);
console.log(
  `Matched ${frameCostCount} frame candidate costs and ${sizedFrameCount} complete-pass and annealing frame checkpoints.`
);
console.log(
  `Matched complete NodePlacement for ${fittedScopeCount} compound scopes with ${completePlacementBodyCount} body rectangles directly from measured input.`
);

// The selected move stays on its initial point while this rebound edge is
// active. A further transpose would move the external authored endpoint.
const reboundInput = await readFile(
  new URL('fixtures/compound-abducted-transpose.measured.json', import.meta.url),
  'utf8'
);
const reboundOptions = {
  input: reboundInput,
  encoding: 'utf8',
  maxBuffer: 8_000_000,
  timeout: 30_000,
};
const reboundTrace = spawnSync(tracedReference, ['--seed', '2'], {
  ...reboundOptions,
  env: {
    ...process.env,
    TALA_PILOT_TRACE_COMPOUND_PLACEMENT: '1',
    TALA_PILOT_TRACE_SIZELESS: '1',
    TALA_PILOT_TRACE_SIZELESS_NEARS: '1',
    TALA_PILOT_TRACE_SIZELESS_FRAMES: '1',
  },
});
assert.ifError(reboundTrace.error);
assert.equal(reboundTrace.status, 0, reboundTrace.stderr);
assert.equal(
  reboundTrace.stdout,
  execFileSync(reference, ['--seed', '2'], reboundOptions)
);
const mixedRoot = reboundTrace.stderr
  .split('\n')
  .filter((line) => line.startsWith('TALA_PILOT_SIZELESS '))
  .map((line) => JSON.parse(line.slice('TALA_PILOT_SIZELESS '.length)))
  .filter(
    ({ graph, frames }) =>
      graph.nodes[0].id === 'Workspace' && frames.length === 2 && frames[0] && !frames[1]
  );
const firstMixed = mixedRoot.find(({ stage }) => stage === 'firstSizedCandidates');
const sizedMixed = mixedRoot.find(({ stage }) => stage === 'sizedPhase');
assert(firstMixed && sizedMixed, 'Missing the mixed root scoped sized stages.');
const { abductions, descendants } = firstMixed.expected;
assert.equal(abductions.length, 1);
assert(abductions[0].originalFrom);
const mixedActual = JSON.parse(
  execFileSync(rust, ['--compound-frame-sized-phase'], {
    ...reboundOptions,
    input: JSON.stringify({ ...sizedMixed, abductions, descendants }),
  })
);
assert.deepEqual(mixedActual, sizedMixed.expected, 'Rebound frame endpoint transpose');
const selectedMixed = JSON.parse(
  execFileSync(rust, ['--compound-layout-selected'], {
    ...reboundOptions,
    input: JSON.stringify({ graph: JSON.parse(reboundInput), seed: 2 }),
  })
);
const referenceMixed = JSON.parse(reboundTrace.stdout);
assert.deepEqual(selectedMixed.layout.nodes, referenceMixed.nodes);
const comparableRoutes = (edges) =>
  edges.map(({ id, points, label }) => ({ id, points, label: label ?? null }));
assert.deepEqual(
  comparableRoutes(selectedMixed.layout.edges),
  comparableRoutes(referenceMixed.edges)
);
console.log('Matched the abducted frame pair’s complete sized stage and selected route geometry.');
