// Compare both complete positional attempts of the selected-seed source turn.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { resolve } from 'node:path';

import { sourceFrame } from './fixtures/compound-packing.mjs';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'Pass the pinned Go, placement-bodies Go and Rust binaries.'
);
const prefix = 'TALA_PILOT_PLACEMENT_BODIES ';
let matched = 0;

for (const direction of ['LR', 'RL']) {
  const graph = sourceFrame(direction);
  const options = {
    input: JSON.stringify(graph),
    encoding: 'utf8',
    maxBuffer: 8_000_000,
    timeout: 30_000,
  };
  for (const seed of [1, 2, 3]) {
    const label = `${direction} source frame seed ${seed}`;
    const flags = ['--seed', String(seed)];
    const traced = spawnSync(tracedReference, flags, {
      ...options,
      env: {
        ...process.env,
        TALA_PILOT_TRACE_PLACEMENT_BODIES: '1',
        TALA_PILOT_TRACE_COMPOUND_BODIES: '1',
        TALA_PILOT_TRACE_SOURCE_TURN: '1',
      },
    });
    assert.ifError(traced.error);
    assert.equal(traced.status, 0, traced.stderr);
    assert.equal(traced.stdout, execFileSync(reference, flags, options), label);
    const lines = traced.stderr.split('\n');
    const attempts = lines
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)))
      .filter(({ index }) => index === 20);
    assert.equal(attempts.length, 2, label);
    assert.equal(
      lines.filter((line) => line.startsWith('TALA_PILOT_SOURCE_TURN ')).length,
      1,
      label
    );
    assert.notDeepEqual(attempts[0].nodes, attempts[1].nodes, label);
    for (const [index, { nodes }] of attempts.entries()) {
      const turnHorizontalSources = index === 1;
      const native = JSON.parse(
        execFileSync(rust, ['--compound-source-trial'], {
          ...options,
          input: JSON.stringify({ graph, seed, turnHorizontalSources }),
        })
      );
      const byId = (bodies) => Object.fromEntries(bodies.map((body) => [body.id, body]));
      assert.equal(native.eligible, true, label);
      assert.deepEqual(
        byId(native.nodes),
        byId(nodes),
        `${label} horizontal turn ${turnHorizontalSources}`
      );
      matched++;
    }
  }
}

console.log(
  `Matched ${matched} ordinary and optional source-oriented placements against pinned Go.`
);
