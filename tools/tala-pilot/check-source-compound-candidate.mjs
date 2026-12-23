// Replays the pinned Go rigid proposal before selected-route preservation.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [d2, measure, native] = process.argv.slice(2).map((path) => resolve(path));
assert(
  d2 && measure && native,
  'Pass the pinned D2 checkout, Ferrigura measure tool and native probe.'
);
const scratch = await mkdtemp(join(tmpdir(), 'tala-source-compound-candidate-'));
const opts = { encoding: 'utf8', maxBuffer: 12_000_000, timeout: 60_000 };
const fixtures = fileURLToPath(new URL('fixtures/', import.meta.url));
// Whether Go accepts the rigid proposal for each fixture as Ferrigura measures
// it. The rows cover accepted, retained and skipped proposals, and each has the
// same outcome on x86_64 and arm64: some proposals, such as seed 1 of
// compound-grouped-112, score within rounding of their incumbent.
const cases = [
  ['compound-grouped-010.mmd', 2, false],
  ['compound-grouped-112.mmd', 2, true],
  ['nested-clusters/with-ranked-outer-reroute.mmd', 2, true],
  ['nested-clusters/with-ranked-outer-reroute.mmd', 3, false],
  ['nested-clusters/with-rigid-two-nested-clusters.mmd', 2, false],
  ['nested-clusters/with-rigid-two-nested-clusters.mmd', 3, false],
  ['nested-clusters/with-rigid-two-nested-clusters.mmd', 1, false],
  ['connected-loop-clearance-clean.mmd', 3, false],
  ['observatory-services.mmd', 1, false],
];
try {
  execFileSync(
    process.execPath,
    [fileURLToPath(new URL('trace-overlay.mjs', import.meta.url)), d2, scratch, 'ordinary-seeds'],
    opts
  );
  const overlayFile = join(scratch, 'overlay.json');
  const overlay = JSON.parse(await readFile(overlayFile, 'utf8'));
  const adapter = overlay.Replace[join(d2, 'd2layouts/d2talalayout/layout.go')];
  const originalAdapter = await readFile(adapter, 'utf8');
  const propose =
    '\t\tif candidate == best.graph {\n\t\t\treturn best, nil\n\t\t}\n\t\treturn evaluateSeedResult(workCtx, input, candidate)';
  assert.equal(originalAdapter.split(propose).length, 2, 'Compound candidate source changed.');
  await writeFile(
    adapter,
    originalAdapter.replace(
      propose,
      `\t\tif candidate == best.graph {
      return best, nil
    }
    result, err := evaluateSeedResult(workCtx, input, candidate)
    if err == nil {
      observed := result
      observed.seed = best.seed
      traceProjectedWinner(workCtx, graph, observed, "COMPOUND_PROPOSAL")
    }
    return result, err`
    )
  );

  const engine = join(d2, 'd2layouts/d2talalayout/internal/engine/compound_candidate.go');
  const originalEngine = await readFile(engine, 'utf8');
  const placed =
    '\tworseAlignment := compoundCrossAxisDetours(candidate) > compoundCrossAxisDetours(graph)';
  assert.equal(originalEngine.split(placed).length, 2, 'Compound lane admission source changed.');
  const instrumentedEngine = join(scratch, 'compound_candidate.go');
  await writeFile(
    instrumentedEngine,
    originalEngine.replace('"context"', '"context"\n"encoding/json"\n"os"').replace(
      placed,
      `
    type row struct {
      ID layoutgraph.EntityID \`json:"id"\`
      Position any \`json:"position"\`
      Dimensions [2]float64 \`json:"dimensions"\`
      Rank *int \`json:"rank"\`
    }
    nodes:=make([]row,0,len(candidate.Nodes))
    for _,node:=range candidate.Nodes {
      record:=row{ID:node.ID,Position:node.TopLeft,Dimensions:[2]float64{node.Width,node.Height}}
      if node.Hierarchy!=nil {
        if rank,ok:=node.Hierarchy.Levels()[node]; ok { record.Rank=new(rank) }
      }
      nodes=append(nodes,record)
    }
    detours:=[2]int{compoundCrossAxisDetours(graph),compoundCrossAxisDetours(candidate)}
    packet,err:=json.Marshal(map[string]any{"detours":detours,"placed":nodes})
    if err!=nil { panic(err) }
    fmt.Fprintf(os.Stderr, "TALA_SOURCE_COMPOUND_PLACED %s\\n",packet)
    ${placed}
  `
    )
  );
  overlay.Replace[engine] = instrumentedEngine;
  await writeFile(overlayFile, JSON.stringify(overlay));
  const reference = join(scratch, 'reference');
  execFileSync(fileURLToPath(new URL('reference/build.sh', import.meta.url)), [d2, reference], {
    ...opts,
    env: { ...process.env, GOFLAGS: `-overlay=${overlayFile}` },
  });

  for (const [name, seed, accepted] of cases) {
    const measured = execFileSync(measure, ['measure', join(fixtures, name)], opts);
    const graph = JSON.parse(measured);
    const go = spawnSync(reference, ['--seed', String(seed)], {
      ...opts,
      input: measured,
      env: { ...process.env, TALA_PILOT_ORDINARY_SEEDS: '1' },
    });
    assert.ifError(go.error);
    assert.equal(go.status, 0, go.stderr);
    const selected = record(go.stderr, 'TALA_PILOT_ORDINARY_WINNER ');
    const before = record(go.stderr, 'TALA_SOURCE_COMPOUND_PLACED ');
    const proposal = record(go.stderr, 'TALA_PILOT_ORDINARY_COMPOUND_PROPOSAL ');
    const actual = JSON.parse(
      execFileSync(native, ['--source-compound-candidate'], {
        ...opts,
        input: JSON.stringify({ graph, seed }),
      })
    );
    const witness = `${name} seed ${seed}`;
    assert.deepEqual(actual.incumbentScore, score(selected), `${witness} incumbent score`);
    assert.deepEqual(actual.placed, before?.placed ?? null, `${witness} rigid placement and ranks`);
    assert.deepEqual(actual.detours, before?.detours ?? null, `${witness} cross-axis lane detours`);
    assert.deepEqual(actual.score, score(proposal), `${witness} candidate score`);
    assert.equal(
      Boolean(proposal && better(proposal.score, selected.score)),
      accepted,
      `${witness} final score ordering`
    );

    if (proposal) {
      const boxes = actual.candidate.nodes.map(({ x, y, width, height }) =>
        [x, y, width, height].map(bits)
      );
      const index = new Map(graph.edges.map(({ id }, index) => [id, index]));
      const edges = actual.candidate.edges.map((edge) => ({
        index: index.get(edge.id),
        points: edge.points.map(point),
        label: edge.label && point(edge.label),
        curve: edge.isCurve,
      }));
      assert.deepEqual(boxes, proposal.boxes, `${witness} normalized candidate boxes`);
      assert.deepEqual(edges, proposal.edges, `${witness} rerouted candidate edges and labels`);
    } else {
      assert.equal(actual.candidate, null, `${witness} candidate admission`);
    }
    console.log(
      `${witness} · ${proposal ? (accepted ? 'improves score' : 'retains incumbent') : 'skips proposal'}`
    );
  }
  console.log(
    `${cases.length} source compound proposals match pinned Go admission, geometry and scores.`
  );
} finally {
  await rm(scratch, { recursive: true, force: true });
}

function record(output, prefix) {
  const line = output.split('\n').find((line) => line.startsWith(prefix));
  return line ? JSON.parse(line.slice(prefix.length)) : null;
}
function bits(value) {
  const buffer = Buffer.allocUnsafe(8);
  buffer.writeDoubleBE(value);
  return buffer.toString('hex');
}
function point({ x, y }) {
  return [bits(x), bits(y)];
}
function score(result) {
  return result ? [result.score.penalty, result.score.area] : null;
}
function better(a, b) {
  const value = (raw) => Buffer.from(raw, 'hex').readDoubleBE();
  return (
    value(a.penalty) < value(b.penalty) ||
    (a.penalty === b.penalty && value(a.area) < value(b.area))
  );
}
