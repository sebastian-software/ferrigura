// Compare native visibility, compaction candidates and transitions with pinned Go.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile, writeFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [checkout, rust, capture] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const d2 = resolve(checkout);
const tool = dirname(fileURLToPath(import.meta.url));
const packageName = 'd2layouts/d2talalayout/internal/placement';
const revision = /^pin=([a-f0-9]{40})$/m.exec(
  await readFile(join(tool, 'reference/build.sh'), 'utf8')
)?.[1];
assert.equal(
  execFileSync('git', ['rev-parse', 'HEAD'], { cwd: d2, encoding: 'utf8' }).trim(),
  revision
);
const work = await mkdtemp(join(tmpdir(), 'tala-source-transition-compaction-'));
try {
  const compilation = join(d2, packageName, 'compaction.go');
  const original = await readFile(compilation, 'utf8');
  const start = original.indexOf('func shiftSubgraphs(');
  const end = original.indexOf('func snapshotCoversSubgraphMoves(', start);
  assert(start > 0 && end > start, 'source shift observer boundaries');
  const shift = original.slice(start, end);
  assert.equal(shift.split('placementcost.NodesEdgeLength(').length, 3);
  assert.equal(shift.split('placementcost.NodesSymmetry(').length, 2);
  const observedCompaction = join(work, 'compaction.go');
  await writeFile(
    observedCompaction,
    original.slice(0, start) +
      shift
        .replaceAll('placementcost.NodesEdgeLength(', 'pilotCompactionLength(')
        .replace('placementcost.NodesSymmetry(', 'pilotCompactionSymmetry(') +
      original.slice(end)
  );
  const movesPath = join(d2, packageName, 'moves.go');
  let moves = await readFile(movesPath, 'utf8');
  for (const [original, observer] of [
    ['NodeEdgeLength', 'pilotCompactionNodeLength'],
    ['ColumnCrossingCost', 'pilotCompactionColumnCrossing'],
    ['NodeSymmetry', 'pilotCompactionNodeSymmetry'],
  ]) {
    const needle = `placementcost.${original}(`;
    assert.equal(moves.split(needle).length, 2, `source movement score hook ${original}`);
    moves = moves.replace(needle, `${observer}(`);
  }
  const observedMoves = join(work, 'moves.go');
  await writeFile(observedMoves, moves);
  const overlay = join(work, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [compilation]: observedCompaction,
        [movesPath]: observedMoves,
        [join(d2, packageName, 'pilot_source_transition_compaction_test.go')]: join(
          tool,
          'trace-source-transition-compaction-test.go.txt'
        ),
      },
    })
  );
  const observed = execFileSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      '^TestPilotSourceTransitionCompaction$',
      '-v',
      `./${packageName}`,
    ],
    {
      cwd: d2,
      encoding: 'utf8',
      maxBuffer: 24 * 1024 * 1024,
      env: { ...process.env, GOFLAGS: '', GOWORK: 'off' },
    }
  );
  const prefix = 'TALA_SOURCE_TRANSITION_COMPACTION ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 100, 'source emitted every compaction case');
  for (const { name, input, expected } of cases) {
    try {
      const actual = JSON.parse(
        execFileSync(resolve(rust), ['--source-transition-compaction'], {
          input: JSON.stringify(input),
          encoding: 'utf8',
          timeout: 20_000,
        })
      );
      assert.deepEqual(actual, expected);
    } catch (error) {
      throw new Error(name, { cause: error });
    }
  }
  if (capture) {
    await writeFile(capture, `[\n${cases.map((entry) => JSON.stringify(entry)).join(',\n')}\n]\n`);
  }
  console.log(`Matched ${cases.length} pinned source compaction cases.`);
} finally {
  await rm(work, { recursive: true, force: true });
}
