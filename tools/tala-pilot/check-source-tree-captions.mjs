import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';

const [d2, native, receipt] = process.argv.slice(2).map((path) => resolve(path));
assert(d2 && native, 'Pass the pinned D2 checkout and native probe.');
const stage = 'd2layouts/d2talalayout';
const scratch = await mkdtemp(join(tmpdir(), 'tala-source-tree-captions-'));
const opts = { encoding: 'utf8', maxBuffer: 30_000_000, timeout: 90_000 };
const local = (path) => fileURLToPath(new URL(path, import.meta.url));
try {
  const pin = /^pin=([a-f0-9]{40})$/m.exec(
    await readFile(local('reference/build.sh'), 'utf8')
  )?.[1];
  assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { cwd: d2, ...opts }).trim(), pin);
  const sourcePath = join(d2, stage, 'layout.go');
  const stock = await readFile(sourcePath, 'utf8');
  const guard =
    'if refineRoutes && hasCompetingTreeCaptions(best.graph) && supportsTreeCaptionComparison(graph) {';
  const tile = 'clearPackedTreeTile(graph, best.graph)';
  const next = 'best, err = considerHandoffs(workCtx, graph, input, best)';
  for (const landmark of [guard, tile, next]) assert.equal(stock.split(landmark).length, 2);
  const record = (index) =>
    `if pilotTreeCaptionRecorder != nil { pilotTreeCaptionRecorder(graph, best.graph, refineRoutes, ${index}) }`;
  const observed = join(scratch, 'layout.go');
  await writeFile(
    observed,
    stock
      .replace(
        '"github.com/d2lang/d2/d2graph"',
        '"github.com/d2lang/d2/d2graph"\n"github.com/d2lang/d2/d2layouts/d2talalayout/internal/layoutgraph"'
      )
      .replace(guard, `${record(0)}\n\t\t${guard}`)
      .replace(tile, `${record(1)}\n\t\t\t${tile}`)
      .replace(next, `${record(2)}\n\t\t${next}`) +
      '\nvar pilotTreeCaptionRecorder func(*d2graph.Graph, *layoutgraph.Graph, bool, int)\n'
  );
  const overlay = join(scratch, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [sourcePath]: observed,
        [join(d2, stage, 'pilot_tree_captions_test.go')]: local(
          'trace-source-tree-captions-test.go.txt'
        ),
      },
    })
  );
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
      '^(TestTreeFaceSeparatesWideCaptionsWithoutMovingChildren|TestPackedTileClearsTreeEndpointCaptions|TestTreePortSearchPreservesClearEndpointCaptions|TestTreePortSearchPreservesStraightenedBranches)$',
    ],
    { ...opts, cwd: d2 }
  );
  const prefix = 'TALA_SOURCE_TREE_CAPTIONS ';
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
    // go test -json splits long lines into several output events.
    if (output.endsWith('\n')) {
      captured.push({ name, ...JSON.parse(output) });
      output = '';
    }
  }
  assert.equal(captured.length, 12);
  if (receipt) await writeFile(receipt, JSON.stringify({ captured }));
  const measured = JSON.parse(
    await readFile(local('captures/native-parallel.measured.json'), 'utf8')
  );
  const inputs = captured.map(({ replay }) => ({ kind: 'replay', input: replay }));
  inputs.push({ kind: 'measured', input: measured });
  const actual = JSON.parse(
    execFileSync(native, ['--source-tree-captions'], {
      ...opts,
      input: JSON.stringify(inputs),
    })
  );
  if (receipt) await writeFile(receipt, JSON.stringify({ captured, actual }));
  const measuredGate = actual.at(-1);
  assert.equal(measuredGate.supports, true);
  assert.equal(measuredGate.competing, false);
  assert.deepEqual(measuredGate.entry, measuredGate.tile);
  let face = 0;
  let tileCount = 0;
  for (const [i, { name, expected }] of captured.entries()) {
    assert.deepEqual(actual[i], expected, `${name} (observation ${i + 1})`);
    face += Number(!isDeepStrictEqual(expected.entry, expected.face));
    tileCount += Number(!isDeepStrictEqual(expected.face, expected.tile));
  }
  assert.equal(face, 1, 'A pinned named graph must accept the endpoint reroute.');
  assert.equal(tileCount, 2, 'Both pinned tile witnesses must move.');
  console.log(
    `${captured.length} stock D2 Layout calls match the native branch (one face reroute and two tile moves).`
  );
} finally {
  await rm(scratch, { force: true, recursive: true });
}
