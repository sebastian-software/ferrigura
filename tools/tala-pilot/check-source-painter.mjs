// Compare raw cubic commands and complete Ferrigura SVGs from pinned Go geometry.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, native, painter] = process.argv.slice(2);
assert(
  checkout && native && painter,
  'Pass pinned D2, the native probe, and the Ferrigura example.'
);
const options = { encoding: 'utf8', timeout: 20_000, maxBuffer: 8_000_000 };
const run = (binary, args, input) => execFileSync(resolve(binary), args, { ...options, input });
const readPackets = (lines, name) =>
  lines
    .filter((line) => line.startsWith(`${name} `))
    .map((line) => JSON.parse(line.slice(name.length + 1)));
const commands = readPackets(
  await observeSourceTest(checkout, {
    observer: 'trace-source-painter-test.go.txt',
    testPattern: '^TestPilotSourcePainterCommands$',
  }),
  'TALA_SOURCE_PAINTER'
);
assert.equal(commands.length, 4);

const scratch = await mkdtemp(join(tmpdir(), 'tala-source-painter-'));
try {
  const diagram = join(scratch, 'diagram.mmd');
  const capture = join(scratch, 'layout.json');
  const paint = async (command, layout) => {
    await writeFile(capture, JSON.stringify(layout));
    return run(painter, [command, diagram, capture]);
  };
  for (const { name, targetArrow, route, commands: expected } of commands) {
    await writeFile(diagram, `flowchart LR\n  A[Alpha] ${targetArrow ? '-->' : '---'} B[Beta]\n`);
    const measured = JSON.parse(run(painter, ['measure', diagram]));
    const nodes = measured.nodes.map(({ id, width, height }, index) => ({
      id,
      x: index === 0 ? 100 - width : 320,
      y: 45 - height / 2,
      width,
      height,
      caption: null,
      iconPosition: null,
      fontSize: null,
    }));
    const edges = measured.edges.map(({ id }) => ({
      id,
      points: route,
      label: null,
      caption: null,
      isCurve: true,
    }));
    const svg = await paint('paint-source', { nodes, edges });
    const tag = /<path\b[^>]* data-edge="true"[^>]*>/u.exec(svg)?.[0];
    const rendered = / d="([^"]+)"/u.exec(tag)?.[1];
    assert(rendered, name);
    const actual = [...rendered.matchAll(/([MC])([^MC]+)/gu)].map(([, command, values]) => [
      command,
      values
        .trim()
        .split(/[\s,]+/u)
        .map(Number),
    ]);
    assert.deepEqual(actual, expected, name);
    assert.equal(tag.includes('marker-end='), targetArrow, name);
  }

  await writeFile(
    diagram,
    `flowchart LR
  a[Alpha] -->|label 0| b[Beta]
  b -->|label 1| c[Gamma]
  c -->|label 2| a
`
  );
  const measuredSource = run(painter, ['measure', diagram]);
  const measured = JSON.parse(measuredSource);
  const measuredPath = join(scratch, 'measured.json');
  await writeFile(measuredPath, measuredSource);
  process.env.TALA_SOURCE_PAINTER_MEASURED = measuredPath;
  const seeds = readPackets(
    await observeSourceTest(checkout, {
      observer: 'trace-source-projection-test.go.txt',
      testPattern: '^TestPilotSourcePainterSeeded$',
    }),
    'TALA_SOURCE_PROJECTION'
  );
  assert.equal(seeds.length, 3);
  const nativeSeeds = JSON.parse(
    run(native, ['--source-projection'], `[${seeds.map(({ input }) => input).join(',')}]`)
  );
  const withMeasuredIDs = ({ nodes, edges }) => ({
    nodes,
    edges: edges.map((edge, index) => ({ ...edge, id: measured.edges[index].id })),
  });
  for (const [index, { name, expected }] of seeds.entries()) {
    const native = nativeSeeds[index];
    assert.equal(native.status, 'ok', name);
    const goSvg = await paint('paint-source', withMeasuredIDs(expected.layout));
    const nativeSvg = await paint('paint-source', withMeasuredIDs(native.layout));
    assert.equal(nativeSvg, goSvg, name);
    assert.equal(goSvg, await paint('paint', withMeasuredIDs(expected.layout)), name);
  }

  const invalid = withMeasuredIDs(seeds[0].expected.layout);
  invalid.edges[0].isCurve = true;
  invalid.edges[0].points = [
    { x: 100, y: 100 },
    { x: 200, y: 120 },
    { x: 300, y: 100 },
  ];
  await writeFile(capture, JSON.stringify(invalid));
  const malformed = spawnSync(resolve(painter), ['paint-source', diagram, capture], options);
  assert.notEqual(malformed.status, 0);
  assert.match(malformed.stderr, /invalid cubic controls/u);
  assert.equal(malformed.stdout, '');
  console.log(
    `Matched ${commands.length} Go cubic command streams and ${seeds.length} complete seeded Ferrigura SVGs.`
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
