// Build a Go overlay that traces a stage of the pinned reference.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';

const [sourceRoot, output, mode = 'normalization'] = process.argv.slice(2);
const modes = {
  normalization: ['internal/engine/pipeline.go', 'pipeline-overlay.go', traceNormalization],
  'ordinary-seeds': ['layout.go', 'ordinary-seeds-overlay.go', traceOrdinarySeeds],
  'first-edge-routing': [
    'internal/engine/pipeline.go',
    'first-edge-routing-overlay.go',
    traceFirstEdgeRouting,
  ],
  'ovg-seed': ['internal/routing/ovg.go', 'ovg-overlay.go', traceOvgSeed],
  'compound-ovg-seed': ['internal/routing/ovg.go', 'compound-ovg-overlay.go', traceCompoundOvgSeed],
  'sizeless-placement': [
    'internal/placement/node_placement.go',
    'sizeless-placement-overlay.go',
    traceSizelessPlacement,
  ],
  'compound-placement': [
    'internal/placement/node_placement.go',
    'compound-placement-overlay.go',
    traceCompoundPlacement,
  ],
  'layout-graph': ['seedgraph.go', 'seedgraph-overlay.go', traceLayoutGraph],
  'route-output': ['patch.go', 'patch-overlay.go', traceRouteOutput],
  'ranked-visibility': [
    'internal/routing/ovg_hierarchy.go',
    'ranked-visibility-overlay.go',
    traceRankedVisibility,
  ],
  'rigid-compound': [
    'internal/hierarchy/compound.go',
    'rigid-compound-overlay.go',
    traceRigidCompound,
  ],
  'selected-orientation': [
    'placement_axes.go',
    'selected-orientation-overlay.go',
    traceSelectedOrientation,
  ],
  'hierarchy-preprocess': [
    'internal/engine/pipeline.go',
    'hierarchy-preprocess-overlay.go',
    traceHierarchyPreprocess,
  ],
  'cluster-workspace': [
    'internal/engine/pipeline.go',
    'cluster-workspace-overlay.go',
    traceClusterWorkspace,
  ],
  'tree-placement': ['internal/trees/layout.go', 'tree-placement-overlay.go', traceTreePlacement],
  'tree-routing': ['internal/routing/ovg.go', 'tree-routing-overlay.go', traceTreeRouting],
  'placement-bodies': [
    'internal/engine/pipeline.go',
    'placement-bodies-overlay.go',
    tracePlacementBodies,
  ],
  'edge-label-placement': [
    'internal/labeling/placement.go',
    'edge-label-placement-overlay.go',
    traceEdgeLabelPlacement,
  ],
  'packing-bounds': [
    'internal/packing/bounds_test.go',
    'packing-bounds-overlay_test.go',
    tracePackingBounds,
  ],
};
assert(
  sourceRoot && output && (Object.hasOwn(modes, mode) || mode === 'candidate-score'),
  `usage: node trace-overlay.mjs <D2 checkout> <output directory> [${Object.keys(modes).join('|')}|candidate-score]`
);
const pin = 'b463ea5d47272f4da6e1e08012dbb15a6a4dbcde';
const root = resolve(sourceRoot);
const dest = resolve(output);
const actual = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8' }).trim();
assert.equal(actual, pin, 'D2 checkout must be at the pilot pin');

if (mode === 'candidate-score') {
  await traceCandidateScores(join(root, 'd2layouts/d2talalayout'));
  process.exit(0);
}

const [relativeSource, child, instrument] = modes[mode];
const source = join(root, 'd2layouts/d2talalayout', relativeSource);
const target = join(dest, child);
const original = await readFile(source, 'utf8');
const helpers = [await readFile(new URL(`trace-${mode}.go.txt`, import.meta.url), 'utf8')];
if (mode === 'compound-placement') {
  helpers.push(await readFile(new URL('trace-sizeless-placement.go.txt', import.meta.url), 'utf8'));
}
const instrumented = instrument(original);
await mkdir(dest, { recursive: true });
await writeFile(target, [instrumented, ...helpers].join('\n'));
execFileSync('gofmt', ['-w', target]);
const replace = { [source]: target };
if (mode === 'sizeless-placement' || mode === 'compound-placement') {
  const optimizer = join(root, 'd2layouts/d2talalayout/internal/placement/sized_optimizer.go');
  const tracedOptimizer = join(dest, 'sized-optimizer-overlay.go');
  await writeFile(tracedOptimizer, traceSizedOptimizer(await readFile(optimizer, 'utf8')));
  execFileSync('gofmt', ['-w', tracedOptimizer]);
  replace[optimizer] = tracedOptimizer;
}
if (mode === 'first-edge-routing') {
  const coordinator = join(root, 'd2layouts/d2talalayout/internal/routing/coordinator.go');
  const traced = join(dest, 'first-edge-routing-selection-overlay.go');
  const helpers = await readFile(
    new URL('trace-first-edge-routing-selection.go.txt', import.meta.url),
    'utf8'
  );
  await writeFile(
    traced,
    traceFirstEdgeSelection(await readFile(coordinator, 'utf8')) + '\n' + helpers
  );
  execFileSync('gofmt', ['-w', traced]);
  replace[coordinator] = traced;
}
if (mode === 'tree-routing') {
  const coordinator = join(root, 'd2layouts/d2talalayout/internal/routing/coordinator.go');
  const tracedCoordinator = join(dest, 'tree-routing-coordinator-overlay.go');
  const anchor = '\tovgNodes = append(ovgNodes, centers[edge.To])\n';
  await writeFile(
    tracedCoordinator,
    replaceOnce(
      await readFile(coordinator, 'utf8'),
      anchor,
      anchor + '\ttracePilotFixedTreeRoute(edge, ovgNodes)\n'
    )
  );
  execFileSync('gofmt', ['-w', tracedCoordinator]);
  replace[coordinator] = tracedCoordinator;
}
if (mode === 'ranked-visibility') {
  const full = join(root, 'd2layouts/d2talalayout/internal/routing/ovg.go');
  const traced = join(dest, 'ranked-full-visibility-overlay.go');
  const linked =
    '\tif err := ovg.connectPortsToCenter(guard); err != nil {\n\t\treturn nil, err\n\t}\n';
  await writeFile(
    traced,
    replaceOnce(
      await readFile(full, 'utf8'),
      linked,
      linked + '\ttracePilotRankedLinkedVisibility(g, ovg)\n'
    )
  );
  execFileSync('gofmt', ['-w', traced]);
  replace[full] = traced;
}
if (mode === 'rigid-compound') {
  const routes = join(root, 'd2layouts/d2talalayout/selected_routes.go');
  const traced = join(dest, 'selected-hierarchy-fan-overlay.go');
  const stage =
    '\t\tif err := routing.RefineHierarchyFanPorts(ctx, g); err != nil {\n\t\t\treturn err\n\t\t}\n';
  const imports = '\t"context"\n';
  const original = replaceOnce(
    await readFile(routes, 'utf8'),
    imports,
    imports + '\t"encoding/json"\n\t"fmt"\n\t"os"\n'
  );
  await writeFile(
    traced,
    replaceOnce(
      original,
      stage,
      '\t\tfanBefore := tracePilotFanBefore(g)\n' +
        stage +
        '\t\ttracePilotFanChanged(g, fanBefore)\n'
    ) +
      '\n' +
      (await readFile(new URL('trace-hierarchy-fan.go.txt', import.meta.url), 'utf8'))
  );
  execFileSync('gofmt', ['-w', traced]);
  replace[routes] = traced;
}
if (mode === 'placement-bodies') {
  const direct = join(root, 'd2layouts/d2talalayout/internal/placement/direct.go');
  const tracedDirect = join(dest, 'compound-direct-overlay.go');
  await writeFile(tracedDirect, tracePlacementDirections(await readFile(direct, 'utf8')));
  execFileSync('gofmt', ['-w', tracedDirect]);
  replace[direct] = tracedDirect;
  const orientation = join(
    root,
    'd2layouts/d2talalayout/internal/placement/container_orientation.go'
  );
  const tracedOrientation = join(dest, 'container-orientation-overlay.go');
  await writeFile(
    tracedOrientation,
    traceContainerOrientation(await readFile(orientation, 'utf8'))
  );
  execFileSync('gofmt', ['-w', tracedOrientation]);
  replace[orientation] = tracedOrientation;
}
await writeFile(join(dest, 'overlay.json'), JSON.stringify({ Replace: replace }));

function replaceOnce(source, match, replacement) {
  assert.equal(source.split(match).length, 2, `Go trace anchor changed: ${match.trim()}`);
  return source.replace(match, replacement);
}

function traceOrdinarySeeds(source) {
  const imports = '\t"context"\n';
  const attempt =
    '\t\t\tattempt.err = fmt.Errorf("TALA seed layout failed due to an internal invariant")\n\t\t}\n';
  const selected = '\tbest, err = considerPlacementAxes(workCtx, input, best)\n';
  source = replaceOnce(
    source,
    imports,
    imports + '\t"encoding/json"\n\t"math"\n\t"os"\n\t"github.com/d2lang/d2/d2target"\n'
  );
  source = replaceOnce(source, attempt, attempt + '\t\ttraceOrdinaryAttempt(attempt)\n');
  return replaceOnce(
    source,
    selected,
    '\ttraceOrdinaryWinner(workCtx, graph, best)\n\ttraceCompactTrial(workCtx, graph, input, best)\n' +
      selected
  );
}

function traceFirstEdgeRouting(source) {
  const imports = '\t"context"\n';
  const anchor = '\t\tif err := stage.run(p, ctx); err != nil {\n\t\t\treturn err\n\t\t}\n';
  const hook =
    '\t\ttraceRoute := stageIndex == 21 && stage.name == "EdgeRouting" && os.Getenv("TALA_PILOT_FIRST_EDGE_ROUTING") == "1"\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"math"\n\t"os"\n'),
    anchor,
    hook +
      '\t\tif traceRoute { traceFirstEdgeRouting("before", p) }\n' +
      anchor +
      '\t\tif traceRoute { traceFirstEdgeRouting("after", p) }\n' +
      '\t\tif stage.name == os.Getenv("TALA_PILOT_ROUTING_THROUGH") { traceFirstEdgeRouting(stage.name, p) }\n'
  );
}

function traceFirstEdgeSelection(source) {
  const imports = '\t"context"\n';
  const finalize = '\t\terr := finalizeSelectedRoutes(ctx, g, bestRoutes, nil, bestWork, true)\n';
  const fallback = '\tapplyRouteUpdates(fallback)\n';
  return replaceOnce(
    replaceOnce(
      replaceOnce(source, imports, imports + '\t"encoding/json"\n\t"os"\n'),
      finalize,
      finalize +
        '\t\tif err == nil { traceFirstEdgeSelection(g, bestWork.flavor, &leastDistance, bestRoutes) }\n'
    ),
    fallback,
    fallback + '\ttraceFirstEdgeSelection(g, "", nil, treeFallback)\n'
  );
}

function tracePackingBounds(source) {
  const test = 'func TestPackValueBoundsMatchGraphbounds(t *testing.T) {\n';
  const check = 'func checkPackBoundsParity(t *testing.T, nodes layoutgraph.Nodes, limit int64';
  const run = 'checkPackBoundsParity(t, nodes, limit';
  for (const [before, after] of [
    ['\t"math"\n', '\t"fmt"\n\t"math"\n\t"strings"\n'],
    [
      test,
      test +
        '\twitness := packBoundsWitness{digest: 0xcbf29ce484222325}\n\tdefer witness.print()\n',
    ],
    [check, check + ', witness *packBoundsWitness'],
    [run, run + ', &witness'],
  ]) {
    source = replaceOnce(source, before, after);
  }
  for (const [indent, bounds] of [
    ['\t\t\t', 'packNodeBoundingBox(node, all, got)'],
    ['\t', 'packBoundingBox(nodes, got)'],
    ['\t', 'packFixedBoundingBox(nodes, got)'],
  ]) {
    const line = `${bounds}\n`;
    source = replaceOnce(
      source,
      line,
      `${line}${indent}witness.record(t, got.Used(), gotErr, gotTL, gotBR)\n`
    );
  }
  return source;
}

function traceRankedVisibility(source) {
  const imports = '\t"cmp"\n';
  const build = '\tovg := newBuildOVG(nodes, guard)\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"encoding/json"\n\t"os"\n'),
    build,
    build + '\tdefer func() { tracePilotRankedVisibility(g, h, ovg, false) }()\n'
  );
}

function traceRigidCompound(source) {
  const placed =
    '\tif err := orderCompoundInterfaces(blocks, interfaces, proxy.Direction(nil).IsHorizontal(), guard); err != nil {\n';
  const moved = '\tcomplete = true\n\treturn true, nil\n';
  for (const [before, after] of [
    ['\t"math"\n', '\t"encoding/json"\n\t"fmt"\n\t"math"\n\t"os"\n'],
    [placed, '\ttracePilotRigidCompound("placed", g, proxy, blocks, interfaces)\n' + placed],
    [moved, '\ttracePilotRigidCompound("translated", g, proxy, blocks, interfaces)\n' + moved],
  ]) {
    source = replaceOnce(source, before, after);
  }
  return source;
}

function traceSelectedOrientation(source) {
  const noTrial = '\tif !incumbent.horizontalSource && len(lengths) == 0 && !distinct {\n';
  const sourceArea =
    '\t\tif incumbent.horizontalSource && (!trial.SourceEligible || candidate.score.area > incumbent.score.area) {\n';
  const flowArea =
    '\t\t\tif afterFlow.distinct <= beforeFlow.distinct || afterFlow.all < beforeFlow.all || candidate.score.area > incumbent.score.area {\n';
  const quality =
    '\t\t\tafter.RouteObstructions > before.RouteObstructions || after.InteriorCrossings > before.InteriorCrossings || after.Crossings > before.Crossings {\n';
  const accept = '\t\tcandidate.seed = incumbent.seed\n';
  for (const [before, after] of [
    ['\t"math"\n', '\t"fmt"\n\t"math"\n\t"os"\n'],
    [
      noTrial,
      '\ttracePilotOrientationSeed(incumbent.seed, incumbent.horizontalSource, distinct, len(lengths))\n' +
        noTrial +
        '\t\ttracePilotOrientationOutcome("none")\n',
    ],
    [sourceArea, sourceArea + '\t\t\ttracePilotOrientationOutcome("area")\n'],
    [flowArea, flowArea + '\t\t\t\ttracePilotOrientationOutcome("flow")\n'],
    [quality, quality + '\t\t\ttracePilotOrientationOutcome("quality")\n'],
    [accept, '\t\ttracePilotOrientationOutcome("accepted")\n' + accept],
  ]) {
    source = replaceOnce(source, before, after);
  }
  return source;
}

function traceTreeRouting(source) {
  const imports = '\t"math"\n';
  const build = '\t\t\tif _, err := guard.addPoint(ovg, treePath.SourceMidpoint); err != nil {\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"os"\n\t"strconv"\n'),
    build,
    '\t\t\ttracePilotTreePath(g, tree, treePath)\n' + build
  );
}

function traceNormalization(source) {
  const imports = '\t"math/rand"\n';
  const normalizer = '\tplacement.Normalize(p.graph)\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"bytes"\n\t"os"\n\t"os/exec"\n'),
    normalizer,
    '\ttracePilotNormalization("before", p.graph)\n' +
      '\tif err := runPilotNormalization(ctx, p.graph); err != nil { return err }\n' +
      '\ttracePilotNormalization("after", p.graph)\n'
  );
}

function traceCompoundPlacement(source) {
  const order =
    '\tchildrenOrder, err := PlaceChildrenOrder(ctx, g.Containers[root], edgeAbductions)\n' +
    '\tif err != nil {\n\t\treturn err\n\t}\n';
  const herds =
    '\tif err := proximity.AssignHerds(ctx, childrenGraph, root, prevEdgeAbductions); err != nil {\n' +
    '\t\treturn err\n\t}\n';
  const restore = '\n\tg.RestoreEdgeAbductions(edgeAbductions)\n';
  const withOrder = replaceOnce(
    traceSizelessPlacement(source),
    order,
    order +
      '\ttracePilotCompoundPlacement("order", randomSeed, root, childrenGraph, childrenOrder, edgeAbductions)\n'
  );
  const withProximity = replaceOnce(
    withOrder,
    herds,
    herds +
      '\ttracePilotCompoundPlacement("proximity", randomSeed, root, childrenGraph, nil, prevEdgeAbductions)\n'
  );
  return replaceOnce(
    withProximity,
    restore,
    '\n\ttracePilotCompoundPlacement("fitted", randomSeed, root, combined, nil, edgeAbductions)\n' +
      restore
  );
}

function tracePlacementBodies(source) {
  const imports = '\t"encoding/json"\n';
  const run = '\t\tif err := stage.run(p, ctx); err != nil {\n\t\t\treturn err\n\t\t}\n';
  return replaceOnce(
    replaceOnce(
      source,
      imports,
      imports +
        '\t"encoding/hex"\n\t"os"\n\t"strconv"\n\t"strings"\n\t"github.com/d2lang/d2/d2layouts/d2talalayout/internal/placementcost"\n'
    ),
    run,
    run + '\t\ttracePilotPlacementBodies(p, stage.name, stageIndex)\n'
  );
}

function traceCompoundOvgSeed(source) {
  const imports = '\t"math"\n';
  let instrumented = replaceOnce(source, imports, imports + '\t"encoding/json"\n\t"os"\n');
  const calls = [
    ['addNodesIntersections(g, guard)', 'seed'],
    ['addEdgesNodes(g, hierarchies, guard)', 'edge_points'],
    ['addCornerNodes(g, tl, br, guard)', 'boundary_points'],
    ['addTunnels(g, guard)', 'tunnels'],
    ['flagNodesNearPorts(guard)', 'links'],
  ];
  for (const [call, stage] of calls) {
    const anchor = `\tif err := ovg.${call}; err != nil {\n\t\treturn nil, err\n\t}\n`;
    instrumented = replaceOnce(
      instrumented,
      anchor,
      `${anchor}\ttracePilotCompoundOVGSeed(ovg, g, len(hierarchyOVGs) == 0, "${stage}")\n`
    );
  }
  return instrumented;
}

function traceClusterWorkspace(source) {
  const imports = '\t"encoding/json"\n';
  const run = '\t\tif err := stage.run(p, ctx); err != nil {\n\t\t\treturn err\n\t\t}\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"os"\n\t"github.com/d2lang/d2/lib/geo"\n'),
    run,
    run +
      '\t\ttracePilotClusterWorkspace(p, stage.name, stageIndex)\n' +
      '\t\ttracePilotPostRouting(p, stage.name, stageIndex)\n'
  );
}

function traceTreePlacement(source) {
  const imports = '\t"context"\n';
  const boundary =
    'return placeTreesWithWorkLimit(ctx, g, container, limits.MaxPlaceTreesWorkUnits)';
  const trial =
    '\t\t\tratio, err := normalizedAspectRatio(g, guard)\n\t\t\tif err != nil {\n\t\t\t\treturn bestOrientation, err\n\t\t\t}\n';
  const withTrials = replaceOnce(
    source,
    trial,
    trial + '\t\t\ttracePilotTreeTile(g, placementTree, orientation, distance, ratio)\n'
  );
  return replaceOnce(
    replaceOnce(
      withTrials,
      imports,
      imports + '\t"encoding/json"\n\t"fmt"\n\t"os"\n\t"github.com/d2lang/d2/lib/label"\n'
    ),
    boundary,
    'tracePilotTreePlacement("before", g, container)\n' +
      '\terr := placeTreesWithWorkLimit(ctx, g, container, limits.MaxPlaceTreesWorkUnits)\n' +
      '\tif err == nil { tracePilotTreePlacement("after", g, container) }\n\treturn err'
  );
}

function tracePlacementDirections(source) {
  const imports = '\t"cmp"\n';
  const mirror =
    '\tif !options.checkEdgeLength {\n\t\treturn mirrorAxes(ctx, graph, transforms.mirrorX, transforms.mirrorY)\n\t}';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"fmt"\n\t"os"\n'),
    mirror,
    '\tif !options.checkEdgeLength && os.Getenv("TALA_PILOT_TRACE_COMPOUND_DIRECTIONS") == "1" {\n' +
      '\t\tfor _, node := range nodes {\n' +
      '\t\t\tif node.IsContainer() {\n' +
      '\t\t\t\tfmt.Fprintf(os.Stderr, "TALA_PILOT_COMPOUND_DIRECTIONS %v %v\\n", transforms.mirrorX, transforms.mirrorY)\n' +
      '\t\t\t\tbreak\n' +
      '\t\t\t}\n\t\t}\n\t}\n' +
      mirror
  );
}

function traceContainerOrientation(source) {
  const imports = '\t"context"\n';
  const accepted = '\tif horizontal {\n\t\ttrial.SourceEligible = true\n\t}\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"fmt"\n\t"os"\n'),
    accepted,
    '\tif os.Getenv("TALA_PILOT_TRACE_SOURCE_TURN") == "1" {\n' +
      '\t\tfmt.Fprintf(os.Stderr, "TALA_PILOT_SOURCE_TURN %s %v\\n", root.DebugID(), horizontal)\n' +
      '\t}\n' +
      accepted
  );
}

function traceOvgSeed(source) {
  const imports = '\t"math"\n';
  let instrumented = replaceOnce(source, imports, imports + '\t"os"\n');
  for (const [call, stage] of [
    ['addNodesIntersections(g, guard)', 'SEED'],
    ['addEdgesNodes(g, hierarchies, guard)', 'EDGE_POINTS'],
    ['addCornerNodes(g, tl, br, guard)', 'BOUNDARY_POINTS'],
    ['addTunnels(g, guard)', 'TUNNELS'],
    ['flagNodesNearPorts(guard)', 'LINKS'],
  ]) {
    const boundary = `\tif err := ovg.${call}; err != nil {\n\t\treturn nil, err\n\t}\n`;
    instrumented = replaceOnce(
      instrumented,
      boundary,
      boundary + `\ttracePilotOVGSeed(ovg, g, len(hierarchyOVGs) == 0, "${stage}")\n`
    );
  }
  return instrumented;
}

function traceLayoutGraph(source) {
  const imports = '\t"fmt"\n';
  const graphReady = '\tinternal.MarkSharedInput()\n';
  return replaceOnce(
    replaceOnce(
      source,
      imports,
      imports +
        '\t"encoding/json"\n\t"os"\n' +
        '\t"github.com/d2lang/d2/d2layouts/d2talalayout/internal/placement"\n'
    ),
    graphReady,
    graphReady + '\ttracePilotLayoutGraph(ctx, graph, internal)\n'
  );
}

function traceRouteOutput(source) {
  const imports = '\t"fmt"\n';
  const append =
    '\t\tpatch.edges = append(patch.edges, edgePatch)\n\t\tpatch.finalEdges = append(patch.finalEdges, edge)\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"encoding/json"\n\t"os"\n'),
    append,
    '\t\ttracePilotRouteOutput(edge, resultEdge)\n' + append
  );
}

function traceEdgeLabelPlacement(source) {
  const imports = '\t"fmt"\n';
  const boundary = '\treturn best, guard.check()\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"encoding/json"\n\t"os"\n'),
    boundary,
    '\ttracePilotEdgeLabel(edge, g, ancestors, nonAncestors, placedFakeNodes, sharedSegmentFakeNodes, alternatives, best)\n' +
      boundary
  );
}

function traceSizelessPlacement(source) {
  const imports = '\t"math/rand"\n';
  const optimize =
    '\t\tif !idle {\n' +
    '\t\t\tif err := sizeless.optimize(ctx, temp); err != nil {\n' +
    '\t\t\t\treturn err\n\t\t\t}\n\t\t}\n';
  const transition =
    '\tif err := compaction(ctx, subgraph, compactionOptions{\n' +
    '\t\tedgeAbductions: edgeAbductions,\n\t\taxis:           horizontalAxis,';
  const withImports = replaceOnce(
    source,
    imports,
    imports +
      '\t"cmp"\n\t"encoding/hex"\n\t"encoding/json"\n\t"os"\n\t"strings"\n' +
      '\t"github.com/d2lang/d2/d2layouts/d2talalayout/internal/limits"\n' +
      '\t"github.com/d2lang/d2/d2layouts/d2talalayout/internal/placementcost"\n'
  );
  const initialized = '\tsubgraph.SyncNestedGeometry()\n\n\tnumIterations :=';
  const withInitialized = replaceOnce(
    withImports,
    initialized,
    '\tsubgraph.SyncNestedGeometry()\n' +
      '\tif os.Getenv("TALA_PILOT_TRACE_ORTHOGONAL_SCOPE") == "1" && len(seed) == 1 {\n' +
      '\t\ttracePilotSizelessPlacement("sourceInitialized", seed, subgraph, map[string]any{"byGraphDistance": initialized, "nextRandom": fmt.Sprint(rand.New(rand.NewSource(seed[0])).Int63())})\n' +
      '\t}\n\n\tnumIterations :='
  );
  const withFirstPass = replaceOnce(
    withInitialized,
    optimize,
    optimize + '\t\tif i == 0 { tracePilotSizelessPlacement("firstPass", seed, subgraph, nil) }\n'
  );
  const withFullPhase = replaceOnce(
    withFirstPass,
    transition,
    '\ttracePilotSizelessPlacement("fullPhase", seed, subgraph, nil)\n' + transition
  );
  const aligned =
    '\tif err := validateGridAlignment(subgraph); err != nil {\n' + '\t\treturn err\n\t}\n';
  const withTransition = replaceOnce(
    withFullPhase,
    aligned,
    aligned + '\ttracePilotSizelessPlacement("sizedTransition", seed, subgraph, nil)\n'
  );
  const validatePlaced = '\t\tif err := validatePlacedNodes(root, subgraph.Nodes); err != nil {\n';
  const withDirection = replaceOnce(
    withTransition,
    validatePlaced,
    '\t\ttracePilotSizelessPlacement("directedComponent", []int64{randomSeed}, subgraph, nil)\n' +
      validatePlaced
  );
  const combined =
    '\tif err := orientSourceInterior(ctx, combined, root, ancestorObstacles); err != nil {\n\t\treturn err\n\t}\n';
  const withCombined = replaceOnce(
    withDirection,
    combined,
    combined +
      '\ttracePilotSizelessPlacement("placedComponent", []int64{randomSeed}, combined, nil)\n'
  );
  const withSeed = replaceOnce(
    withCombined,
    '\tdefer sized.release()\n',
    '\tsized.pilotSeed = seed\n\tdefer sized.release()\n'
  );
  const sizedCompaction =
    '\t\tif (i % compactionIteration) == 0 {\n' +
    '\t\t\t// These stages only move nodes and set herd fences:';
  const withFirstSizedPass = replaceOnce(
    withSeed,
    sizedCompaction,
    '\t\tif i == firstSized { tracePilotSizelessPlacement("firstSizedPass", seed, subgraph, nil) }\n' +
      '\t\ttracePilotSizedIteration("pass", i, seed, subgraph)\n' +
      sizedCompaction
  );
  const joinIslands =
    '\t\t\tif err := grouping.JoinDistancedClusters(ctx, subgraph); err != nil {\n' +
    '\t\t\t\treturn err\n\t\t\t}\n';
  const withIslandJoin = replaceOnce(
    withFirstSizedPass,
    joinIslands,
    '\t\t\tif os.Getenv("TALA_PILOT_TRACE_SIZED_ISLAND_JOIN") == "1" { tracePilotSizedIteration("beforeIslandJoin", i, seed, subgraph) }\n' +
      joinIslands
  );
  const afterCompaction =
    '\t\t\tproximity.SyncHerdFences(subgraph)\n' + '\t\t\tsized.endExternalChanges()\n';
  const withFirstCompaction = replaceOnce(
    withIslandJoin,
    afterCompaction,
    afterCompaction +
      '\t\t\ttracePilotSizedIteration("compaction", i, seed, subgraph)\n' +
      '\t\t\tif i - firstSized < compactionIteration { tracePilotSizelessPlacement("firstSizedCompaction", seed, subgraph, nil) }\n'
  );
  const settlingPasses =
    '\tfor i := 0; i < 10 && !idle; i++ {\n' +
    '\t\tchanged, err := sized.optimize(ctx, 0.0)\n' +
    '\t\tif err != nil {\n\t\t\treturn err\n\t\t}\n' +
    '\t\tif !changed {\n\t\t\tbreak\n\t\t}\n\t}\n';
  const tracedSettling = settlingPasses.replace(
    '\t\tif !changed {',
    '\t\ttracePilotSizedIteration("settlingPass", i, seed, subgraph)\n\t\tif !changed {'
  );
  return replaceOnce(
    withFirstCompaction,
    settlingPasses,
    tracedSettling + '\ttracePilotSizelessPlacement("sizedPhase", seed, subgraph, nil)\n'
  );
}

function traceSizedOptimizer(source) {
  const fields = 'type sizedOptimizer struct {\n';
  const shuffled =
    '\t\tif err := limits.Shuffle(points, optim.randGenerator, guard); err != nil {\n' +
    '\t\t\treturn false, err\n\t\t}\n';
  const tracedCandidates = replaceOnce(
    replaceOnce(source, fields, fields + '\tpilotSeed []int64\n'),
    shuffled,
    shuffled +
      '\t\tif optim.pilotSeed != nil {\n' +
      '\t\t\ttracePilotFirstSizedCandidates(ctx, optim, node, medianPoint, d, points)\n' +
      '\t\t}\n'
  );
  const moved = '\t\toptim.recordMove(node, moved)\n';
  return replaceOnce(
    tracedCandidates,
    moved,
    moved +
      '\t\tif optim.pilotSeed != nil && err == nil {\n' +
      '\t\t\ttracePilotSizelessPlacement("firstSizedMove", optim.pilotSeed, optim.g, map[string]float64{"x": node.TopLeft.X, "y": node.TopLeft.Y})\n' +
      '\t\t\toptim.pilotSeed = nil\n' +
      '\t\t}\n'
  );
}

function traceHierarchyPreprocess(source) {
  const imports = '\t"math/rand"\n';
  const run = '\t\tif err := stage.run(p, ctx); err != nil {\n\t\t\treturn err\n\t\t}\n';
  return replaceOnce(
    replaceOnce(source, imports, imports + '\t"os"\n\t"slices"\n'),
    run,
    run + '\t\ttracePilotHierarchyPreprocess(stage.name, p)\n'
  );
}

async function traceCandidateScores(tala) {
  const source = join(tala, 'layout.go');
  const target = join(dest, 'candidate-score-overlay.go');
  const qualitySource = join(tala, 'internal/quality/scoring.go');
  const qualityTarget = join(dest, 'quality-overlay.go');
  const testsSource = join(tala, 'result_test.go');
  const testsTarget = join(dest, 'quality-tests-overlay.go');
  const original = await readFile(source, 'utf8');
  const quality = await readFile(qualitySource, 'utf8');
  const helper = await readFile(new URL('trace-candidate-score.go.txt', import.meta.url), 'utf8');
  const tests = await readFile(testsSource, 'utf8');
  const testsHelper = await readFile(
    new URL('trace-candidate-quality-tests.go.txt', import.meta.url),
    'utf8'
  );
  const instrumentation = replaceOnce(
    replaceOnce(
      replaceOnce(
        original,
        '\t"errors"\n',
        '\t"errors"\n\t"encoding/json"\n\t"os"\n' +
          '\t"github.com/d2lang/d2/d2layouts/d2talalayout/internal/labeling"\n' +
          '\t"github.com/d2lang/d2/d2layouts/d2talalayout/internal/layoutgraph"\n' +
          '\t"github.com/d2lang/d2/d2layouts/d2talalayout/internal/quality"\n' +
          '\t"github.com/d2lang/d2/lib/geo"\n' +
          '\t"github.com/d2lang/d2/lib/label"\n'
      ),
      '\tattempt.result, attempt.err = evaluateSeedResult(ctx, input, laidOut)\n',
      '\tattempt.result, attempt.err = evaluateSeedResult(ctx, input, laidOut)\n' +
        '\ttracePilotSeedCandidate(ctx, index, seed, attempt.result, attempt.err)\n'
    ),
    '\n\treturn best, nil\n}\n',
    '\n\ttracePilotSeedChoice(best.seed)\n\treturn best, nil\n}\n'
  );
  await mkdir(dest, { recursive: true });
  await writeFile(target, instrumentation + '\n' + helper);
  await writeFile(
    qualityTarget,
    quality +
      '\nfunc PilotEvaluationWork(ctx context.Context, graph *layoutgraph.Graph) (int64, error) {\n' +
      '\t_, _, work, err := evaluateWithAreaLimit(ctx, graph, maxEvaluationWorkUnits)\n' +
      '\treturn work, err\n}\n'
  );
  await writeFile(
    testsTarget,
    replaceOnce(
      tests,
      '\t"errors"\n',
      '\t"errors"\n\t"fmt"\n\t"os"\n\t"path/filepath"\n' +
        '\t"github.com/d2lang/d2/d2layouts/d2talalayout/internal/quality"\n'
    ) +
      '\n' +
      testsHelper
  );
  execFileSync('gofmt', ['-w', target, qualityTarget, testsTarget]);
  await writeFile(
    join(dest, 'overlay.json'),
    JSON.stringify({
      Replace: {
        [source]: target,
        [qualitySource]: qualityTarget,
        [testsSource]: testsTarget,
      },
    })
  );
}
