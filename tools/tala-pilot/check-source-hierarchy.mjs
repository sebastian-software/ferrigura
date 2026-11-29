// Compare source hierarchy operations with the pinned Go implementation.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({ options: { d2: { type: 'string' }, rust: { type: 'string' } } });
assert(values.d2 && values.rust, 'Pass --d2 and --rust.');
const root = resolve(values.d2);
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
assert(pin, 'The Go reference must declare a D2 pin.');
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);

const temp = await mkdtemp(join(tmpdir(), 'tala-source-hierarchy-'));
try {
  const observer = join(temp, 'trace_test.go');
  await copyFile(new URL('trace-source-hierarchy-test.go.txt', import.meta.url), observer);
  const packageName = 'd2layouts/d2talalayout/internal/hierarchy';
  const originalPlacement = join(root, packageName, 'placement.go');
  const observedPlacement = join(temp, 'placement.go');
  const placementCode = await readFile(originalPlacement, 'utf8');
  const hook = '\t\tif err := p.placeNodesInHierarchy(ctx, subgraph); err != nil {';
  assert.equal(placementCode.split(hook).length, 2, 'hierarchy placement observer hook');
  await writeFile(
    observedPlacement,
    placementCode.replace(hook, `\t\tpilotObserveRankedScope(g, subgraph)\n${hook}`)
  );
  const originalDiscovery = join(root, packageName, 'discovery.go');
  const observedDiscovery = join(temp, 'discovery.go');
  let discoveryCode = await readFile(originalDiscovery, 'utf8');
  for (const operation of [
    'MakeSimpleDAG',
    'FindCycleEdges',
    'ReverseEdges',
    'RemoveDuplicateEdges',
  ]) {
    const guard = `limits.NewWorkGuard(ctx, "${operation}", limits.MaxEngineWorkUnits)`;
    assert.equal(discoveryCode.split(guard).length, 2, `hierarchy DAG ${operation} observer hook`);
    discoveryCode = discoveryCode.replace(guard, `pilotHierarchyDAGGuard(ctx, "${operation}")`);
  }
  await writeFile(observedDiscovery, discoveryCode);
  const originalRank = join(root, packageName, 'rank.go');
  const observedRank = join(temp, 'rank.go');
  const rankCode = await readFile(originalRank, 'utf8');
  const rankGuard = 'limits.NewOptimizationWorkGuard(ctx, "RankDAG", workLimit)';
  assert.equal(rankCode.split(rankGuard).length, 2, 'hierarchy rank observer hook');
  await writeFile(
    observedRank,
    rankCode.replace(rankGuard, 'pilotHierarchyRankGuard(ctx, workLimit)')
  );
  const overlay = join(temp, 'overlay.json');
  await writeFile(
    overlay,
    JSON.stringify({
      Replace: {
        [join(root, packageName, 'pilot_source_hierarchy_test.go')]: observer,
        [originalPlacement]: observedPlacement,
        [originalDiscovery]: observedDiscovery,
        [originalRank]: observedRank,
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
      '^TestPilotSourceHierarchy(Candidates|Build|Assign|PlacementGraph|CrossingOrder|StageTopology|RankRows|Aligned|Inner|DAG|Rank|WorkflowExtent|NeutralDirection|DAGInventory)$',
      '-v',
      `./${packageName}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  const prefix = 'TALA_SOURCE_HIERARCHY_CANDIDATES ';
  const cases = observed
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert.equal(cases.length, 5);
  for (const { name, expected, input } of cases) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-hierarchy-candidates'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${cases.length} source hierarchy eligibility and membership cleanup comparisons matched Go.`
  );
  const dagPrefix = 'TALA_SOURCE_HIERARCHY_DAG ';
  const dags = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(dagPrefix) ? [JSON.parse(line.slice(dagPrefix.length))] : []
    );
  assert.equal(dags.length, 20);
  for (const { name, expected, input } of dags) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-hierarchy-dag'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${dags.length} hierarchy DAG normalizations, work limits, and cancellation points matched Go.`
  );

  const rankPrefix = 'TALA_SOURCE_HIERARCHY_RANK ';
  const ranks = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(rankPrefix) ? [JSON.parse(line.slice(rankPrefix.length))] : []
    );
  assert.equal(ranks.length, 60);
  for (const { name, expected, input } of ranks) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-hierarchy-rank'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${ranks.length} hierarchy simplex ranks, objective certificates, work limits and cancellations matched Go.`
  );

  const buildPrefix = 'TALA_SOURCE_HIERARCHY_BUILD ';
  const builds = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(buildPrefix) ? [JSON.parse(line.slice(buildPrefix.length))] : []
    );
  assert.equal(builds.length, 35);
  for (const { name, expected, input } of builds) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-hierarchy-build'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${builds.length} source hierarchy discoveries and normalized rank mappings matched Go.`
  );
  const assignPrefix = 'TALA_SOURCE_HIERARCHY_ASSIGN ';
  const assignments = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(assignPrefix) ? [JSON.parse(line.slice(assignPrefix.length))] : []
    );
  assert.equal(assignments.length, 9);
  for (const { name, expected, input } of assignments) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-hierarchy-assign'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${assignments.length} source hierarchy assignments and restored graph states matched Go.`
  );
  const placementPrefix = 'TALA_SOURCE_HIERARCHY_PLACEMENT_GRAPH ';
  const placements = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(placementPrefix) ? [JSON.parse(line.slice(placementPrefix.length))] : []
    );
  assert.equal(placements.length, 44);
  for (const { name, expected, input } of placements) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-hierarchy-placement-graph'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${placements.length} source hierarchy placement inventories and next random states matched Go.`
  );

  const innerPrefix = 'TALA_SOURCE_HIERARCHY_INNER ';
  const inner = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(innerPrefix) ? [JSON.parse(line.slice(innerPrefix.length))] : []
    );
  assert.equal(inner.length, 10);
  for (const { name, expected, input } of inner) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-hierarchy-placement-inner'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${inner.length} source hierarchy transactions matched Go geometry, work, and next RNG.`
  );

  const stagePrefix = 'TALA_SOURCE_HIERARCHY_STAGE ';
  const stages = observed
    .split('\n')
    .flatMap((line) =>
      line.startsWith(stagePrefix) ? [JSON.parse(line.slice(stagePrefix.length))] : []
    );
  assert.equal(stages.length, 3);
  for (const { name, expected, input } of stages) {
    const actual = JSON.parse(
      execFileSync(resolve(values.rust), ['--source-hierarchy-stage-topology'], {
        ...options,
        input: JSON.stringify(input),
      })
    );
    assert.deepEqual(actual, expected, name);
  }
  console.log(
    `${stages.length} recursive source hierarchy stage handoffs and final memberships matched Go.`
  );
} finally {
  await rm(temp, { recursive: true, force: true });
}
