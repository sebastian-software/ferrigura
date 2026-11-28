import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [referenceArg, rustArg, ferriguraArg] = process.argv.slice(2);
assert(referenceArg && rustArg && ferriguraArg, 'Pass Go, Rust, and Ferrigura executables.');
const reference = resolve(referenceArg);
const rust = resolve(rustArg);
const ferrigura = resolve(ferriguraArg);
const fixtures = [
  await readFile(new URL('fixtures/framed-hub.measured.json', import.meta.url), 'utf8'),
  run(ferrigura, [
    'measure',
    fileURLToPath(new URL('fixtures/observatory-services.mmd', import.meta.url)),
  ]),
];
let comparisons = 0;

for (const input of fixtures) {
  const graph = JSON.parse(input);
  const defaultLayout = geometry(run(reference, ['--default'], input));
  for (const options of [{}, { seeds: [1, 2, 3], maxConcurrency: 1 }]) {
    assert.deepEqual(configured(graph, options), defaultLayout);
    comparisons++;
  }
  const singleSeeds = [1, 2, 3].map((seed) =>
    geometry(run(reference, ['--seed', String(seed)], input))
  );
  assert.notDeepEqual(singleSeeds[0], singleSeeds[2]);
  for (const [index, expected] of singleSeeds.entries()) {
    assert.deepEqual(configured(graph, { seeds: [index + 1], maxConcurrency: 1 }), expected);
    comparisons++;
  }
  assert.deepEqual(
    configured(graph, { graphSeeds: ['1', 1], seeds: [3], maxConcurrency: 3 }),
    singleSeeds[0]
  );
  comparisons++;
}

console.log(`${comparisons} configured native layouts match the pinned Go oracle.`);

function configured(graph, options) {
  return geometry(run(rust, ['--layout-configured'], JSON.stringify({ graph, ...options })));
}

function geometry(output) {
  const { nodes, edges } = JSON.parse(output);
  return {
    nodes,
    edges: edges.map(({ id, points, label }) => ({ id, points, label: label ?? null })),
  };
}

function run(executable, args, input) {
  return execFileSync(executable, args, {
    encoding: 'utf8',
    input,
    timeout: 60_000,
    maxBuffer: 8 * 1024 * 1024,
  });
}
