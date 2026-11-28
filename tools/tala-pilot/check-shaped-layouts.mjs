// Verify the measured-shape goldens against the live reference and native entry point.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && rust, 'usage: node check-shaped-layouts.mjs <pinned Go reference> <Rust>');
const fixtures = JSON.parse(
  await readFile(
    new URL('../../crates/ferrigura-tala/src/flat/shaped-layouts.json', import.meta.url),
    'utf8'
  )
);

function layoutGeometry(layout) {
  const edges = layout.edges.map(({ id, points, label }) => ({ id, points, label: label ?? null }));
  return { nodes: layout.nodes, edges };
}

for (const { name, expected, input } of fixtures) {
  const options = { input: JSON.stringify(input), encoding: 'utf8', timeout: 30_000 };
  const go = JSON.parse(execFileSync(reference, ['--default'], options));
  const native = JSON.parse(execFileSync(rust, ['--layout'], options));
  assert.deepEqual(layoutGeometry(go), layoutGeometry(expected), `${name}, pinned reference`);
  assert.deepEqual(layoutGeometry(native), layoutGeometry(expected), `${name}, native layout`);
}
console.log(
  `Matched ${fixtures.length} shaped ordinary layouts through the public layout entry point.`
);
