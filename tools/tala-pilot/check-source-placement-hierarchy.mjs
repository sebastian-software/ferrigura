// Compare native child view identity and visitation against the pinned source recursion.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [source, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(source && rust, 'usage: node check-source-placement-hierarchy.mjs <D2 checkout> <Rust>');
const pin = 'b463ea5d47272f4da6e1e08012dbb15a6a4dbcde';
assert.equal(
  execFileSync('git', ['rev-parse', 'HEAD'], { cwd: source, encoding: 'utf8' }).trim(),
  pin
);

const group = (id, parentId = null) => ({ ...node(id, parentId), isGroup: true });
function node(id, parentId = null) {
  return {
    id,
    parentId,
    isGroup: false,
    shape: 'rectangle',
    width: 100,
    height: 60,
    label: '',
    labelWidth: 0,
    labelHeight: 0,
  };
}
const hierarchy = [
  group('West'),
  node('Independent'),
  node('West A', 'West'),
  group('East'),
  group('Inner', 'West'),
  node('Inner A', 'Inner'),
  node('East A', 'East'),
  node('Inner B', 'Inner'),
];
const edgePairs = [
  ['East', 'Independent'],
  ['Independent', 'West A'],
  ['West A', 'East'],
  ['Inner B', 'East A'],
  ['West', 'Inner A'],
  ['Inner A', 'West A'],
];
const inputs = [
  [hierarchy, [], null],
  [hierarchy, [], 'West'],
  [[node('Singleton')], [], null],
  [[], [], null],
  [hierarchy, edgePairs, null],
  [hierarchy, edgePairs, 'West'],
  [
    [group('Panel'), node('First', 'Panel'), node('Second', 'Panel'), node('External')],
    [
      ['First', 'External'],
      ['External', 'Second'],
    ],
    null,
  ],
  [
    [
      group('Panel'),
      node('First', 'Panel'),
      node('Second', 'Panel'),
      group('External'),
      node('Cousin', 'External'),
    ],
    [
      ['First', 'Cousin'],
      ['Cousin', 'Second'],
    ],
    null,
  ],
  [
    [
      group('Mixed'),
      { ...node('Nearby A', 'Mixed'), width: 20, height: 20 },
      { ...node('Nearby B', 'Mixed'), width: 91, height: 60 },
      { ...node('Alone', 'Mixed'), width: 7, height: 9 },
      node('Outside'),
    ],
    [
      ['Nearby A', 'Outside'],
      ['Outside', 'Nearby B'],
    ],
    null,
  ],
  [
    [group('Left'), node('Leaf', 'Left'), group('Right'), node('Peer', 'Right')],
    [],
    null,
    { Left: { x: 125, y: 10 } },
  ],
  [
    [group('Left'), node('Leaf', 'Left'), group('Right'), node('Peer', 'Right')],
    [],
    null,
    { Left: { x: 125.25, y: 10 }, Right: { x: 400.5, y: 140 } },
  ],
].map(([nodes, pairs, cancelOnScope, fixed]) => ({
  graph: {
    nodes,
    edges: pairs.map(([source, target], index) => ({
      id: String(index),
      source,
      target,
      sourceArrow: false,
      targetArrow: true,
      label: '',
      labelWidth: 0,
      labelHeight: 0,
    })),
  },
  cancelOnScope,
  fixed,
}));

const scratch = mkdtempSync(join(tmpdir(), 'tala-placement-hierarchy-'));
const goPackage = join(source, 'd2layouts/d2talalayout/internal/placement');
try {
  const original = join(goPackage, 'node_placement.go');
  const observed = join(scratch, 'node_placement.go');
  const test = join(scratch, 'source_placement_hierarchy_test.go');
  let text = readFileSync(original, 'utf8');
  const hook = (anchor, insert) => {
    assert.equal(text.split(anchor).length, 2, 'source observer anchor');
    text = text.replace(anchor, insert + anchor);
  };
  hook(
    '\t\tnode := g.Nodes[0]\n',
    '\t\ttraceSourcePlacement(ctx, g, root, "singleNode", nil, nil, nil)\n'
  );
  hook(
    '\tif len(childrenGraph.Nodes) == 0 {\n',
    '\ttraceSourcePlacement(ctx, g, root, "children", childrenGraph, nil, nil)\n'
  );
  hook(
    '\tchildrenOrder, err := PlaceChildrenOrder(ctx, g.Containers[root], edgeAbductions)\n',
    '\ttraceSourcePlacement(ctx, g, root, "abducted", childrenGraph, nil, edgeAbductions)\n'
  );
  hook(
    '\tfor _, child := range childrenOrder {\n',
    '\ttraceSourcePlacement(ctx, g, root, "order", childrenGraph, childrenOrder, nil)\n'
  );
  hook(
    '\tif err := proximity.AssignNears(ctx, childrenGraph, root, prevEdgeAbductions); err != nil {\n',
    '\ttraceSourcePlacement(ctx, g, root, "beforeAssignNears", childrenGraph, nil, nil)\n'
  );
  hook(
    '\tif err := proximity.AssignHerds(ctx, childrenGraph, root, prevEdgeAbductions); err != nil {\n',
    '\ttraceSourcePlacement(ctx, g, root, "afterAssignNears", childrenGraph, nil, nil)\n'
  );
  hook(
    '\trestoreNears, err := layoutgraph.Nodes(childrenGraph.Nodes).DetachPlacementNears(ctx)\n',
    '\ttraceSourcePlacement(ctx, g, root, "afterAssignHerds", childrenGraph, nil, nil)\n'
  );
  hook(
    '\tsubgraphs, splitOwnership, err := childrenGraph.SplitSubgraphsTracked(ctx, layoutgraph.SplitOptions{\n',
    '\ttraceSourcePlacement(ctx, g, root, "nearsDetached", childrenGraph, nil, nil)\n'
  );
  hook(
    '\tsplitCommitted := false\n',
    '\ttraceSourcePlacement(ctx, g, root, "split", childrenGraph, nil, nil, subgraphs...)\n'
  );
  hook(
    '\t\tif subgraph.Nodes[0].Hierarchy == nil {\n',
    '\t\ttraceSourcePlacementWithObstacles(ctx, g, root, "beforeLocal", subgraph, edgeAbductions, ancestorObstacles)\n'
  );
  hook(
    '\t\tdirectErr := direct(ctx, subgraph, subgraph.Nodes, root, directOptions{})\n',
    '\t\ttraceSourcePlacement(ctx, g, root, "beforeDirect", subgraph, nil, edgeAbductions)\n'
  );
  hook(
    '\tcombined, err := packing.CombineSubgraphs(ctx, g, subgraphs, ancestorObstacles)\n',
    '\ttraceSourcePlacementWithObstacles(ctx, g, root, "beforePack", childrenGraph, nil, ancestorObstacles, subgraphs...)\n'
  );
  const overlay = join(scratch, 'overlay.json');
  const inputFile = join(scratch, 'inputs.json');
  writeFileSync(observed, text);
  writeFileSync(
    test,
    readFileSync(new URL('trace-source-placement-hierarchy.go.txt', import.meta.url))
  );
  writeFileSync(inputFile, JSON.stringify(inputs));
  writeFileSync(
    overlay,
    JSON.stringify({
      Replace: {
        [original]: observed,
        [join(goPackage, 'source_placement_hierarchy_test.go')]: test,
      },
    })
  );
  const go = execFileSync(
    'go',
    [
      'test',
      '-vet=off',
      '-overlay',
      overlay,
      './d2layouts/d2talalayout/internal/placement',
      '-run',
      '^TestSourcePlacementHierarchyTrace$',
      '-count=1',
      '-v',
    ],
    {
      cwd: source,
      env: { ...process.env, TALA_SOURCE_PLACEMENT_HIERARCHY_PROBE: inputFile },
      encoding: 'utf8',
      timeout: 60_000,
    }
  );
  const prefix = 'TALA_SOURCE_PLACEMENT_HIERARCHY ';
  const traces = go
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(traces.length, inputs.length);
  for (const [index, input] of inputs.entries()) {
    const native = execFileSync(rust, ['--source-placement-child-views'], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      timeout: 20_000,
    });
    assert.deepEqual(JSON.parse(native), traces[index], `source input ${index}`);
  }
  assert.equal(traces[1].error, 'PlaceChildrenOrder: context canceled');
  assert.equal(traces[5].error, 'PlaceChildrenOrder: context canceled');
  assert.ok(traces[5].checkpoints.some(({ abductions }) => abductions.length > 0));
  const nearRows = traces[6].checkpoints.find(({ nearRows }) => nearRows.length > 0)?.nearRows;
  assert.equal(
    nearRows?.length,
    2,
    'The nested scope must use inherited abductions to find both nears.'
  );
  assert.deepEqual(nearRows[0], nearRows[1].toReversed());
  const herdRows = traces[7].checkpoints.find(({ herdRows }) => herdRows.length > 0)?.herdRows;
  assert.deepEqual(
    herdRows?.map((row) => row.slice(1)),
    [
      ['top', 0, 0],
      ['top', 0, 0],
    ]
  );
  const mixed = traces[8].checkpoints;
  const localSplit = mixed.find(
    ({ phase, root, components }) => phase === 'split' && root !== null && components.length === 2
  );
  assert.ok(localSplit, 'The nested witness must split into two components.');
  const locals = mixed.filter(
    ({ phase, root }) => phase === 'beforeLocal' && root === localSplit.root
  );
  assert.deepEqual(
    locals.map(({ cellSize, nodes }) => [cellSize, nodes.length]),
    [
      [30, 2],
      [10, 1],
    ]
  );
  const pack = mixed.find(({ phase, root }) => phase === 'beforePack' && root === localSplit.root);
  assert.equal(pack.nearRows.length, 2);
  const singletonObstacle = traces[9].checkpoints.find(
    ({ ancestorObstacles }) => ancestorObstacles.length === 1
  );
  assert.deepEqual(singletonObstacle?.ancestorObstacles[0], {
    x: 125,
    y: 10,
    width: 100,
    height: 60,
  });
  const translated = traces[10].checkpoints
    .map(({ ancestorObstacles }) => ancestorObstacles)
    .filter((obstacles) => obstacles.length === 2);
  assert.ok(translated.some((obstacles) => obstacles.some(({ x, y }) => x === -60 && y === -60)));
  const checkpoints = traces.reduce((total, trace) => total + trace.checkpoints.length, 0);
  console.log(
    `Matched ${checkpoints} source hierarchy, edge abduction, proximity, local splits, ownership, and packing-handoff checkpoints.`
  );
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
