// Check native compound geometry against live stages in the pinned Go pipeline.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

import {
  disconnectedCompounds,
  mirroredCompound,
  mixedCompound,
  sourceFrame,
} from './fixtures/compound-packing.mjs';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && tracedReference && rust, 'Pass the pinned Go, traced Go and Rust binaries.');
const prefix = 'TALA_PILOT_PLACEMENT_BODIES ';
const seeds = [1, 2, 3];
let swapBodies = 0;
let scoreTerms = 0;
let movedBodies = 0;
let refinementBodies = 0;
let alignedBodies = 0;
let rescaledBodies = 0;
let packedBodies = 0;
let localMirrors = 0;
let verticalTurns = 0;

function compareScore(actual, expected, context) {
  const sameFloat = (got, want, term) => {
    assert(
      Math.abs(got - want) <= 16 * Number.EPSILON * Math.max(1, Math.abs(want)),
      `${context} ${term}: ${got} != ${want}`
    );
  };
  const { terms, total, ...costParameters } = actual;
  const { terms: goTerms, total: goTotal, ...goCostParameters } = expected;
  assert.deepEqual(costParameters, goCostParameters, `${context} objective inputs`);
  sameFloat(total, goTotal, 'total');
  assert.equal(terms.length, goTerms.length);
  for (const [i, { id, edge, symmetry }] of terms.entries()) {
    const goTerm = goTerms[i];
    assert.equal(id, goTerm.id, `${context} processing order`);
    sameFloat(edge, goTerm.edge, id);
    assert.equal(symmetry, goTerm.symmetry, `${context} ${id} symmetry`);
  }
  scoreTerms += terms.length;
}

const fixtures = await Promise.all(
  ['library-architecture', 'service-mesh'].map(async (name) => [
    name,
    await readFile(new URL(`captures/${name}.measured.json`, import.meta.url), 'utf8'),
  ])
);
fixtures.push(
  ['disconnected root compounds', JSON.stringify(disconnectedCompounds())],
  ['disconnected inner compounds', JSON.stringify(disconnectedCompounds(true))],
  ['cross-container anchored component', JSON.stringify(mixedCompound())],
  ['x mirror across a frame attachment', JSON.stringify(mirroredCompound('x')), 'true false'],
  ['y mirror across a frame attachment', JSON.stringify(mirroredCompound('y')), 'false true']
);
fixtures.push(
  ['source frame turning down', JSON.stringify(sourceFrame('TB')), null, true],
  ['source frame turning up', JSON.stringify(sourceFrame('BT')), null, true]
);
for (const [fixture, input, mirror, sourceTurn] of fixtures) {
  const options = { input, encoding: 'utf8', maxBuffer: 8_000_000, timeout: 30_000 };
  const traced = spawnSync(tracedReference, ['--default'], {
    ...options,
    env: {
      ...process.env,
      TALA_PILOT_TRACE_PLACEMENT_BODIES: '1',
      TALA_PILOT_TRACE_COMPOUND_BODIES: '1',
      TALA_PILOT_TRACE_COMPOUND_SCORES: '1',
      TALA_PILOT_TRACE_COMPOUND_DIRECTIONS: '1',
      TALA_PILOT_TRACE_SOURCE_TURN: '1',
    },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(traced.stdout, execFileSync(reference, ['--default'], options), fixture);
  if (mirror) {
    const observed = traced.stderr
      .split('\n')
      .filter((line) => line === `TALA_PILOT_COMPOUND_DIRECTIONS ${mirror}`);
    assert.equal(observed.length, seeds.length, fixture);
    localMirrors += observed.length;
  }
  if (sourceTurn) {
    const accepted = traced.stderr
      .split('\n')
      .filter((line) => line.startsWith('TALA_PILOT_SOURCE_TURN '));
    assert.equal(accepted.length, seeds.length, fixture);
    verticalTurns += accepted.length;
  }
  const records = traced.stderr
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  const graph = JSON.parse(input);
  for (const seed of seeds) {
    const context = `${fixture} seed ${seed}`;
    const capture = (index) => {
      const captured = records.filter((record) => record.index === index && record.seed === seed);
      assert.equal(captured.length, 1, `${context} Go stage ${index}`);
      return captured[0];
    };
    const [before, after] = [7, 8].map(capture);
    const native = JSON.parse(
      execFileSync(rust, ['--compound-refinement'], {
        ...options,
        input: JSON.stringify({ graph, seed }),
      })
    );
    assert.deepEqual(
      native.nodes.sort((a, b) => a.id.localeCompare(b.id)),
      after.nodes.toSorted((a, b) => a.id.localeCompare(b.id)),
      `${context} SwapStuff geometry`
    );
    swapBodies += native.nodes.length;
    movedBodies += after.nodes.filter(
      (node, i) => JSON.stringify(node) !== JSON.stringify(before.nodes[i])
    ).length;
    compareScore(native.before, before.scores, `${context} NodePlacement`);
    compareScore(native.after, after.scores, `${context} SwapStuff`);
    const expectedStages = [
      [9, 'transpose'],
      [10, 'alignAxes'],
      [11, 'gapNormalization'],
      [12, 'postGapAlignAxes'],
      [15, 'balanceSymmetry'],
      [16, 'equidistance'],
      [17, 'finalAlignAxes'],
      [18, 'binPack'],
      [20, 'rescale'],
    ];
    for (const [prior, inactive] of [
      [12, 13],
      [13, 14],
      [18, 19],
    ]) {
      assert.deepEqual(
        capture(prior).nodes,
        capture(inactive).nodes,
        `${context} inactive grouping stage ${inactive}`
      );
    }
    assert.deepEqual(
      native.stages.map(({ stage }) => stage),
      expectedStages.map(([, stage]) => stage)
    );
    for (const [index, stage] of expectedStages) {
      const { nodes } = native.stages.find((entry) => entry.stage === stage);
      assert.deepEqual(
        nodes.toSorted((a, b) => a.id.localeCompare(b.id)),
        capture(index).nodes.toSorted((a, b) => a.id.localeCompare(b.id)),
        `${context} ${stage} geometry`
      );
      refinementBodies += nodes.length;
    }
    const final = JSON.parse(
      execFileSync(rust, ['--compound-routing-bodies'], {
        ...options,
        input: JSON.stringify({ graph, seed }),
      })
    );
    assert.deepEqual(final, native.stages.at(-1).nodes, `${context} measured-to-routing output`);
    rescaledBodies += final.length;
    packedBodies += capture(18).nodes.filter(
      (node, i) => JSON.stringify(node) !== JSON.stringify(capture(17).nodes[i])
    ).length;
    alignedBodies += capture(10).nodes.filter(
      (node, i) => JSON.stringify(node) !== JSON.stringify(capture(9).nodes[i])
    ).length;
  }
}
assert(movedBodies > 0, 'The fixtures must move bodies during SwapStuff.');
console.log(
  `Matched ${scoreTerms} ordered compound objective terms and ${swapBodies} SwapStuff bodies (${movedBodies} moved or rewrapped) against pinned Go.`
);
assert(alignedBodies > 0, 'The fixtures must move bodies during AlignAxes.');
console.log(
  `Matched ${refinementBodies} compound refinement stage rectangles (${alignedBodies} moved or rewrapped during alignment).`
);
console.log(`Matched ${rescaledBodies} routing-ready bodies directly from measured input.`);
assert(packedBodies > 0, 'The fixtures must repack disconnected bodies.');
console.log(
  `BinPack moved or resized ${packedBodies} bodies across the root and interior witnesses.`
);
console.log(
  `Matched ${localMirrors} actual local direction mirrors across rooted frame attachments.`
);
console.log(`Matched ${verticalTurns} source-frame quarter turns before frame fitting.`);
