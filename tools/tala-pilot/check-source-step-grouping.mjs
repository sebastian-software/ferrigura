import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual, parseArgs } from 'node:util';

const { positionals, values } = parseArgs({
  allowPositionals: true,
  options: { 'write-fixtures': { type: 'string' } },
});
const [d2, native, receipt] = positionals.map((path) => resolve(path));
assert(d2 && native, 'Pass the pinned D2 checkout and native probe.');
const stage = 'd2layouts/d2talalayout';
const scratch = await mkdtemp(join(tmpdir(), 'tala-source-step-grouping-'));
const opts = { encoding: 'utf8', maxBuffer: 40_000_000, timeout: 120_000 };
const local = (path) => fileURLToPath(new URL(path, import.meta.url));
try {
  const pin = /^pin=([a-f0-9]{40})$/m.exec(
    await readFile(local('reference/build.sh'), 'utf8')
  )?.[1];
  assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { cwd: d2, ...opts }).trim(), pin);
  const adapter = join(d2, stage, 'adapter.go');
  const stockAdapter = await readFile(adapter, 'utf8');
  const returnBindings = 'return bindings, nil';
  assert.equal(stockAdapter.split(returnBindings).length, 2);
  const tracedAdapter = join(scratch, 'adapter.go');
  await writeFile(
    tracedAdapter,
    stockAdapter.replace(
      returnBindings,
      'if !loadExistingLayout && pilotStepTranslationRecorder != nil { pilotStepTranslationRecorder(g, talaGraph, bindings) }\n\t' +
        returnBindings
    ) + '\nvar pilotStepTranslationRecorder func(*d2graph.Graph, *layoutgraph.Graph, translation)\n'
  );
  const layout = join(d2, stage, 'layout.go');
  const stockLayout = await readFile(layout, 'utf8');
  const apply = 'return applySeedResult(workCtx, graph, best)';
  assert.equal(stockLayout.split(apply).length, 2);
  const tracedLayout = join(scratch, 'layout.go');
  await writeFile(
    tracedLayout,
    stockLayout.replace(
      apply,
      'if pilotStepCompletionRecorder != nil { pilotStepCompletionRecorder(graph, best) }\n\t' +
        apply
    ) + '\nvar pilotStepCompletionRecorder func(*d2graph.Graph, seedResult)\n'
  );
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [adapter]: tracedAdapter,
        [layout]: tracedLayout,
        [join(d2, stage, 'pilot_step_grouping_test.go')]: local(
          'trace-source-step-grouping-test.go.txt'
        ),
      },
    })
  );
  const named = [
    ...(await readFile(join(d2, stage, 'step_grouping_test.go'), 'utf8')).matchAll(
      /^func (Test\w+)\(/gm
    ),
  ].map((match) => match[1]);
  assert.equal(named.length, 15);
  const log = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      '-json',
      '-overlay',
      overlay,
      `./${stage}`,
      '-run',
      `^(${named.join('|')})$`,
    ],
    { ...opts, cwd: d2 }
  );
  const prefix = 'TALA_SOURCE_STEP_GROUPING ';
  // The observer emits generated IDs and float bits as strings.
  const captured = [];
  let output = '';
  let name;
  for (const line of log.split('\n').filter(Boolean)) {
    const { Test, Output } = JSON.parse(line);
    if (!Output) continue;
    if (output) {
      output += Output;
    } else if (Output.startsWith(prefix)) {
      name = Test;
      output = Output.slice(prefix.length);
    }
    if (output.endsWith('\n')) {
      captured.push({ name, ...JSON.parse(output) });
      output = '';
    }
  }
  assert.deepEqual(new Set(captured.map(({ name }) => name.split('/')[0])), new Set(named));
  if (receipt) await writeFile(receipt, JSON.stringify({ captured }));
  const actual = JSON.parse(
    execFileSync(native, ['--source-step-grouping'], {
      ...opts,
      input: JSON.stringify(captured.map(({ replay }) => replay)),
    })
  );
  if (receipt) await writeFile(receipt, JSON.stringify({ captured, actual }));
  const stages = [
    'translated',
    'prescaled',
    'grouped',
    'completionError',
    'consumed',
    'completion',
  ];
  const differences = captured.flatMap(({ name, expected }, index) => {
    const mismatch = stages.filter(
      (stage) => !isDeepStrictEqual(actual[index][stage], expected[stage])
    );
    return mismatch.length ? [`${index} ${name}: ${mismatch.join(', ')}`] : [];
  });
  const proof = stages.map(
    (stage) =>
      `${stage}=${captured.filter(({ expected }, index) => isDeepStrictEqual(actual[index][stage], expected[stage])).length}/${captured.length}`
  );
  console.log(proof.join(' '));
  assert.deepEqual(differences, []);
  if (values['write-fixtures']) {
    // These cases assert properties of the D2 SVG or animated export.
    const rendererTests = new Set([
      'TestNarrowStepWithInteriorIconRenders',
      'TestThemePaperPreservesOtherwiseTransparentWedge',
      'TestSubpixelStepOutlineStillShowsTransition',
    ]);
    const fixtures = captured.filter(({ name }) => !rendererTests.has(name.split('/')[0]));
    await writeFile(
      resolve(values['write-fixtures']),
      '[\n' + fixtures.map((fixture) => JSON.stringify(fixture)).join(',\n') + '\n]\n'
    );
  }
} finally {
  await rm(scratch, { force: true, recursive: true });
}
