// Replay each default seed of the shaped Ferrigura fixtures against pinned Go.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [reference, ferrigura, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && ferrigura && rust, 'Pass the Go, Ferrigura, and native Rust executables.');

let candidates = 0;
let routes = 0;
for (const fixture of ['shaped-boundary', 'shaped-inventory', 'shaped-workflow']) {
  const source = fileURLToPath(new URL(`fixtures/${fixture}.mmd`, import.meta.url));
  const options = { encoding: 'utf8', timeout: 60_000 };
  const input = execFileSync(ferrigura, ['measure', source], options);
  const graph = JSON.parse(input);
  assert(
    graph.nodes.some(({ isGroup }) => isGroup),
    `${fixture} must exercise a frame`
  );
  assert(
    graph.nodes.some(({ parentId, shape }) => parentId && shape === 'diamond'),
    `${fixture} must use fixed diamond ports inside a frame`
  );

  for (const seed of [1, 2, 3]) {
    const expected = JSON.parse(
      execFileSync(reference, ['--seed', String(seed)], { ...options, input })
    );
    const { layout, seed: nativeSeed } = JSON.parse(
      execFileSync(rust, ['--compound-layout'], {
        ...options,
        input: JSON.stringify({ graph, seed }),
      })
    );
    assert.equal(nativeSeed, seed);
    assert.deepEqual(geometry(layout), geometry(expected), `${fixture}, seed ${seed}`);
    candidates++;
    routes += layout.edges.length;
  }
}
console.log(
  `Matched ${candidates} shaped compound seed results (${routes} routes) against pinned Go.`
);

function geometry({ nodes, edges }) {
  return {
    nodes: nodes.toSorted((left, right) => left.id.localeCompare(right.id)),
    edges: edges
      .map(({ id, points, label }) => ({ id, points, label: label ?? null }))
      .sort((left, right) => left.id.localeCompare(right.id)),
  };
}
