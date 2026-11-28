// Compare the final native geometry with the unchanged, pinned D2 engine.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { isDeepStrictEqual } from 'node:util';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'Pass the pinned Go, selected-orientation Go and Rust binaries.'
);

const fixtures = JSON.parse(
  readFileSync(
    new URL(
      '../../crates/ferrigura-tala/src/placement_axes/selected-orientation.json',
      import.meta.url
    ),
    'utf8'
  )
);
for (const fixture of fixtures) {
  const graph = measured(fixture);
  const options = {
    input: JSON.stringify(graph),
    encoding: 'utf8',
    maxBuffer: 8_000_000,
    timeout: 30_000,
  };
  const original = execFileSync(reference, ['--default'], options);
  const traced = spawnSync(tracedReference, ['--default'], {
    ...options,
    env: { ...process.env, TALA_PILOT_TRACE_SELECTED_ORIENTATION: '1' },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(traced.stdout, original, fixture.name);
  const lines = traced.stderr
    .split('\n')
    .filter((line) => line.startsWith('TALA_PILOT_ORIENTATION_'));
  assert.deepEqual(
    lines,
    [
      `TALA_PILOT_ORIENTATION_SEED ${fixture.seed} ${fixture.trial === 'source'} ${fixture.trial === 'distinct'} 0`,
      `TALA_PILOT_ORIENTATION_OUTCOME ${fixture.outcome}`,
    ],
    fixture.name
  );

  const expected = geometry(JSON.parse(original));
  const actual = JSON.parse(execFileSync(rust, ['--layout'], options));
  assert.deepEqual(geometry(actual), expected, fixture.name);
  const mode = fixture.members.length ? 'compound' : 'flat';
  const selected = JSON.parse(execFileSync(rust, [`--${mode}-layout-default`], options));
  assert.equal(selected.seed, fixture.seed, fixture.name);
  assert.deepEqual(geometry(selected.layout), expected, fixture.name);
  const ordinary = JSON.parse(
    execFileSync(rust, [`--${mode}-layout`], {
      ...options,
      input: JSON.stringify({ graph, seed: fixture.seed }),
    })
  );
  if (fixture.outcome === 'accepted') {
    assert.notDeepEqual(geometry(ordinary.layout), expected, fixture.name);
  } else if (fixture.refinedEdge) {
    const before = geometry(ordinary.layout);
    assert.deepEqual(before.nodes, expected.nodes, fixture.name);
    const changed = expected.edges.filter(
      (edge, index) => !isDeepStrictEqual(edge, before.edges[index])
    );
    assert.deepEqual(
      changed.map(({ id }) => id),
      [fixture.refinedEdge],
      fixture.name
    );
  } else {
    assert.deepEqual(geometry(ordinary.layout), expected, fixture.name);
  }
}
console.log(
  `Matched final native geometry for ${fixtures.length} selected-orientation acceptance and rejection witnesses.`
);

function measured({ direction, frameDirection, members, peers, edges }) {
  const node = (id, width, height, parentId = null, isGroup = false, direction = null) => ({
    id,
    width,
    height,
    parentId,
    isGroup,
    direction,
    shape: 'rect',
    label: '',
    labelWidth: 0,
    labelHeight: 0,
  });
  return {
    direction,
    nodes: [
      ...(members.length ? [node('frame', 0, 0, null, true, frameDirection)] : []),
      ...members.map(([id, width, height]) => node(id, width, height, 'frame')),
      ...peers.map(([id, width, height]) => node(id, width, height)),
    ],
    edges: edges.map(([source, target], index) => ({
      id: `e${index}`,
      source,
      target,
      sourceArrow: false,
      targetArrow: true,
      label: '',
      labelWidth: 0,
      labelHeight: 0,
    })),
  };
}

function geometry({ nodes, edges }) {
  return {
    nodes,
    edges: edges.map(({ id, points, label }) => ({ id, points, label: label ?? null })),
  };
}
