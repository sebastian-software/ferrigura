// Checks without Go that every Rust checkpoint recorded from a measured graph
// still embeds that graph: the current capture, or a file in recorded-inputs/.
// A renderer change that re-records captures/ fails here until the checkpoints
// are recorded again from the new measurement with the pinned Go reference.
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';

const crate = new URL('../../crates/ferrigura-tala/src/', import.meta.url);
const pilot = new URL('./', import.meta.url);
const json = async (url) => JSON.parse(await readFile(url, 'utf8'));
const capture = (name) => new URL(`captures/${name}.measured.json`, pilot);
const recorded = (name) => new URL(`recorded-inputs/${name}.measured.json`, pilot);

const layoutGraph = 'node tools/tala-pilot/check-layout-graph.mjs --write';
const hierarchy = 'node tools/tala-pilot/check-hierarchy-preprocess.mjs --write';
const byName = (name) => (stages) => stages.find((stage) => stage.name === name)?.input;
const checkpoints = [
  {
    file: 'layout_graph/fixtures.json',
    write: layoutGraph,
    inputs: [
      [byName('library-architecture'), capture('library-architecture')],
      [byName('workshop-edges'), capture('workshop-edges')],
    ],
  },
  {
    file: 'layout_graph/hierarchy_preprocess/library.json',
    write: hierarchy,
    inputs: [[({ input }) => input, capture('library-architecture')]],
  },
  {
    file: 'layout_graph/tree_preprocess/fixtures.json',
    write: hierarchy,
    inputs: [
      [byName('library-architecture'), capture('library-architecture')],
      [byName('publishing-flow'), capture('publishing-flow')],
      [byName('workshop-edges'), capture('workshop-edges')],
    ],
  },
  {
    file: 'balance/observatory.json',
    write: 'nothing: it is recorded from recorded-inputs/, which does not change',
    inputs: [[({ graph }) => graph, recorded('observatory-services')]],
  },
];

let compared = 0;
for (const { file, write, inputs } of checkpoints) {
  const stored = await json(new URL(file, crate));
  for (const [select, source] of inputs) {
    const input = select(stored);
    assert(input, `${file} has no input for ${source.pathname.split('/').pop()}.`);
    assert.deepEqual(
      input,
      await json(source),
      `${file} was recorded from a different graph than ${source.pathname
        .split('/')
        .slice(-2)
        .join('/')}. Record it again with ${write}.`
    );
    compared += 1;
  }
}

// Every recorded input is read by a check and has its reason in the README.
const readme = await readFile(new URL('recorded-inputs/README.md', pilot), 'utf8');
const checks = await Promise.all(
  (await readdir(pilot))
    .filter((name) => name.startsWith('check-') && name.endsWith('.mjs'))
    .map((name) => readFile(new URL(name, pilot), 'utf8'))
);
const files = (await readdir(new URL('recorded-inputs/', pilot))).filter((name) =>
  name.endsWith('.measured.json')
);
for (const name of files) {
  assert(readme.includes(`\`${name}\``), `recorded-inputs/README.md does not list ${name}.`);
  assert(
    checks.some((source) => source.includes(`recorded-inputs/${name}`)),
    `No check reads recorded-inputs/${name}.`
  );
}

console.log(
  `${compared} checkpoint inputs match their measured graphs; ${files.length} recorded inputs are in use.`
);
