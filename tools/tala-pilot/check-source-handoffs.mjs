import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [d2, measure, native] = process.argv.slice(2).map((path) => resolve(path));
assert(
  d2 && measure && native,
  'Pass the pinned D2 checkout, Ferrigura measure tool, and native probe.'
);
const stage = 'd2layouts/d2talalayout';
const scratch = await mkdtemp(join(tmpdir(), 'tala-source-handoffs-'));
const input = join(scratch, 'measured.json');
const overlay = join(scratch, 'overlay.json');
const opts = { encoding: 'utf8', maxBuffer: 20_000_000, timeout: 85_000 };
const reference = (path) => fileURLToPath(new URL(path, import.meta.url));
try {
  // Go places paired panels with handoffs only when no subgraph has a direction
  // of its own, but Ferrigura's adapter gives every subgraph its nearest
  // ancestor's direction. The recorded input is the fixture's measurement with
  // the subgraph directions left unset, and it must not differ from the
  // current measurement in anything else.
  const raw = await readFile(
    reference('recorded-inputs/handoff-paired-panels.measured.json'),
    'utf8'
  );
  const current = JSON.parse(
    execFileSync(measure, ['measure', reference('fixtures/handoff-paired-panels.mmd')], opts)
  );
  const recorded = JSON.parse(raw);
  assert(
    current.nodes.some(({ isGroup, direction }) => isGroup && direction !== null),
    'Measured subgraphs no longer take a direction.'
  );
  assert.deepEqual(
    {
      ...current,
      nodes: current.nodes.map((node) => (node.isGroup ? { ...node, direction: null } : node)),
    },
    recorded,
    'Recorded handoff input differs from the current measurement beyond subgraph directions.'
  );
  await writeFile(input, raw);
  const pinned = /^pin=([a-f0-9]{40})$/m.exec(
    await readFile(reference('reference/build.sh'), 'utf8')
  )?.[1];
  assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { cwd: d2, ...opts }).trim(), pinned);
  const goSourcePath = join(d2, stage, 'handoffs.go');
  const goSource = await readFile(goSourcePath, 'utf8');
  const signature = 'input seedInput, incumbent seedResult) (seedResult, error) {';
  assert.equal(goSource.split(signature).length, 2, 'Go handoff function changed.');
  const instrumented = join(scratch, 'handoffs.go');
  await writeFile(
    instrumented,
    goSource.replace(
      signature,
      'input seedInput, incumbent seedResult) (pilotSelected seedResult, pilotError error) {\n\tdefer func() { if pilotHandoffCapture != nil { pilotHandoffCapture(incumbent, pilotSelected) } }()'
    ) + '\nvar pilotHandoffCapture func(seedResult, seedResult)\n'
  );
  const bridge = await readFile(reference('reference/main.go'), 'utf8');
  const declarations = bridge.slice(
    bridge.indexOf('type graphInput'),
    bridge.indexOf('type point')
  );
  const methods = bridge
    .slice(bridge.indexOf('func direction('), bridge.indexOf('func pilotOptions('))
    .replace(/\bshape(?=\()/g, 'pilotMeasuredHandoffShape')
    .replace(/\bdirection(?=\()/g, 'pilotMeasuredHandoffDirection');
  const testPath = join(scratch, 'handoff_test.go');
  await writeFile(
    testPath,
    (await readFile(reference('trace-source-handoff-test.go.txt'), 'utf8')) +
      '\n' +
      declarations +
      methods
  );
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [goSourcePath]: instrumented,
        [join(d2, stage, 'trace_source_handoff_test.go')]: testPath,
      },
    })
  );
  const output = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      '-v',
      '-overlay',
      overlay,
      `./${stage}`,
      '-run',
      '^(TestPilotSourceHandoff|TestHandoffs?[^/]*)$',
    ],
    { ...opts, cwd: d2, env: { ...process.env, TALA_PILOT_HANDOFF_MEASURED: input } }
  );
  const receipts = output
    .split('\n')
    .filter((line) => line.startsWith('TALA_SOURCE_HANDOFF '))
    .map((line) => JSON.parse(line.slice('TALA_SOURCE_HANDOFF '.length)));
  assert.equal(receipts.length, 33, 'Missing named D2 or measured-default observations.');
  const rejected = receipts.find(({ name }) => name === 'already-optimal-routes');
  assert.equal(
    rejected.expected.supported,
    true,
    'Equal-length proposal did not reach quality arbitration.'
  );
  assert.equal(
    rejected.expected.accepted,
    false,
    'Handoffs must strictly shorten normalized routes.'
  );
  const measured = receipts.find(({ name }) => name === 'ferrigura-measured-default');
  assert.equal(
    measured.expected.accepted,
    true,
    'Measured fixture did not exercise an accepted real layout.'
  );
  const actual = JSON.parse(
    execFileSync(native, ['--source-handoffs'], {
      ...opts,
      input: JSON.stringify([...receipts.map(({ replay }) => replay), JSON.parse(raw)]),
    })
  );
  for (const [i, { name, expected }] of receipts.entries()) {
    assert.deepEqual(actual[i], expected, name);
  }
  assert.deepEqual(
    actual.at(-1),
    measured.expected,
    'native default measured pipeline through Handoff'
  );
  console.log(
    `${receipts.length} pinned D2 handoff observations and native measured default match.`
  );
} finally {
  await rm(scratch, { force: true, recursive: true });
}
