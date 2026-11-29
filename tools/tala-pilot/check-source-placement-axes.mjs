// Compare source orientation and free-side port sizing on independently run pipelines.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { isDeepStrictEqual, parseArgs } from 'node:util';

import { measured, orientationFixtures } from './fixtures/selected-orientation.mjs';

const {
  values: { d2, rust, oracle },
} = parseArgs({
  options: {
    d2: { type: 'string' },
    rust: { type: 'string' },
    oracle: { type: 'string' },
  },
});
assert(d2 && rust, 'Pass --d2 and --rust.');
const root = resolve(d2);
const read = (path) => readFile(new URL(path, import.meta.url), 'utf8');
const options = { encoding: 'utf8', timeout: 120_000, maxBuffer: 24_000_000 };
const pin = /^pin=([a-f0-9]{40})$/m.exec(await read('./reference/build.sh'))?.[1];
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);

const fixtures = orientationFixtures.map((fixture) => ({
  name: fixture.name,
  graph: measured(fixture),
  seed: fixture.seed,
}));
for (const name of [
  'native-parallel',
  'observatory-services',
  'service-mesh',
  'publishing-flow',
  'library-architecture',
  'native-boundary',
  'native-loop',
  'workshop-edges',
]) {
  const graph = JSON.parse(await read(`./captures/${name}.measured.json`));
  for (const seed of [1, 2, 3]) fixtures.push({ name: `${name}-${seed}`, graph, seed });
}

const node = (id, width, height) => [id, width, height];
const parallel = (source, target, count) => Array.from({ length: count }, () => [source, target]);
for (const direction of ['TD', 'LR']) {
  for (const [dimension, width, height, requested] of [
    ['height', 70, 200, [null, 200]],
    ['width', 200, 70, [200, null]],
  ]) {
    fixtures.push({
      name: `authored-${dimension}-${direction}`,
      seed: 1,
      graph: measured({
        direction,
        peers: [node('queue', width, height), node('worker', width, height)],
        members: [],
        edges: parallel('queue', 'worker', 4),
      }),
      requestedSize: [requested, requested],
    });
  }
}
for (const seed of [1, 2, 3]) {
  fixtures.push({
    name: `authored-unchanged-peer-${seed}`,
    seed,
    graph: measured({
      direction: 'LR',
      members: [],
      peers: [
        node('P', 57, 180),
        node('Q', 81, 50),
        node('A', 42, 49),
        node('D', 44, 49),
        node('C', 43, 49),
        node('E', 45, 49),
        node('B', 42, 49),
      ],
      edges: [...parallel('P', 'Q', 9), ['Q', 'A'], ['D', 'D'], ['C', 'A'], ['E', 'B']],
    }),
    requestedSize: [[null, 180], [null, 50], ...Array.from({ length: 5 }, () => [null, null])],
  });
}

const scratch = await mkdtemp(join(tmpdir(), 'ferrigura-source-placement-axes-'));
try {
  const input = join(scratch, 'input.json');
  await writeFile(input, JSON.stringify(fixtures));
  const bridge = await read('./reference/main.go');
  const declarations = bridge.slice(
    bridge.indexOf('type graphInput'),
    bridge.indexOf('type point')
  );
  const methods = bridge.slice(
    bridge.indexOf('func direction('),
    bridge.indexOf('func pilotOptions(')
  );
  const testName = (id) => `axes${id[0].toUpperCase()}${id.slice(1)}`;
  const sharedAdapter = (declarations + methods)
    .replace(
      /\b(graphInput|nodeInput|edgeInput|textInput|measuredDimensions|makeGraph)\b/g,
      testName
    )
    .replace(/\b(direction|shape)(?=\()/g, testName);
  const testPath = join(scratch, 'placement_axes_test.go');
  await writeFile(
    testPath,
    (await read('./trace-source-placement-axes-test.go.txt')) + '\n' + sharedAdapter
  );
  const packagePath = join(root, 'd2layouts/d2talalayout');
  const sourcePath = join(packagePath, 'placement_axes.go');
  const tracedPath = join(scratch, 'placement_axes.go');
  const stock = await readFile(sourcePath, 'utf8');
  const plan = 'if !incumbent.horizontalSource && len(lengths) == 0 && !distinct {';
  const trial = '// Turning a source is optional.';
  assert.equal(stock.split(plan).length, 2);
  assert.equal(stock.split(trial).length, 2);
  await writeFile(
    tracedPath,
    stock
      .replace(
        plan,
        `if incumbent.horizontalSource || len(lengths) != 0 || distinct { axesWitnessRecordPlan(incumbent.horizontalSource, distinct, lengths) }\n\t${plan}`
      )
      .replace(trial, `axesWitnessRecordTrial(candidate)\n\t\t${trial}`)
  );
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [sourcePath]: tracedPath,
        [join(packagePath, 'pilot_placement_axes_test.go')]: testPath,
      },
    })
  );
  const log = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^(TestPilotSourcePlacementAxes|TestHorizontalSourceOrientationConsidersWholeDrawing|TestAuthoredDimensionRelievesOnlyCrowdedParallelPorts|TestPortSizingKeepsDistinctArrivalsAtUnchangedPeer)$',
      '-v',
      './d2layouts/d2talalayout',
    ],
    {
      ...options,
      cwd: root,
      env: { ...process.env, GOFLAGS: '', GOWORK: 'off', TALA_PILOT_AXES_INPUT: input },
    }
  );
  const prefix = 'TALA_SOURCE_PLACEMENT_AXES ';
  const expected = log
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(expected.length, fixtures.length);
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-placement-axes'], {
      ...options,
      input: JSON.stringify(fixtures),
    })
  );
  assert.equal(actual.length, fixtures.length);
  if (oracle) await writeFile(oracle, JSON.stringify({ fixtures, expected, actual }));
  const mismatches = fixtures.flatMap(({ name }, index) => {
    const differences = Object.keys(expected[index]).filter(
      (key) => !isDeepStrictEqual(actual[index][key], expected[index][key])
    );
    return differences.length ? [`${name}: ${differences.join(', ')}`] : [];
  });
  assert.deepEqual(mismatches, []);
  console.log(
    `${fixtures.length} measured axes trials and selected layouts match pinned Go (${expected.filter(({ accepted }) => accepted).length} accepted).`
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}
