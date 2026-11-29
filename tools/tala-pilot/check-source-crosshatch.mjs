// Compare route postprocessing and its rollback against pinned Go.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    d2: { type: 'string' },
    rust: { type: 'string' },
    oracle: { type: 'string' },
    stage: { type: 'string', default: 'crosshatch' },
  },
});
assert(values.d2 && values.rust, 'Pass --d2 and --rust.');
const testNames = {
  balance: 'Balance',
  crosshatch: 'Crosshatch',
  simplify: 'Simplify',
  tunnel: 'Tunnel',
  swap: 'Swap',
  shortcut: 'Shortcut',
  'straight-fallback': 'StraightFallback',
  'cluster-branching': 'ClusterBranching',
  'reorder-duplicates': 'ReorderDuplicates',
  'trace-border': 'TraceBorder',
};
const name = testNames[values.stage];
assert(name, `Choose one of: ${Object.keys(testNames).join(', ')}.`);

const root = resolve(values.d2);
const reference = await readFile(new URL('reference/build.sh', import.meta.url), 'utf8');
const pin = /^pin=([a-f0-9]{40})$/m.exec(reference)?.[1];
const options = { encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
assert.equal(execFileSync('git', ['rev-parse', 'HEAD'], { ...options, cwd: root }).trim(), pin);
const temporary = await mkdtemp(join(tmpdir(), `tala-source-${values.stage}-`));
try {
  const routing = 'd2layouts/d2talalayout/internal/routing';
  const trace = join(temporary, 'crosshatch_test.go');
  const original = join(root, routing, 'route_stage_guard.go');
  const instrumented = join(temporary, 'route_stage_guard.go');
  const overlay = join(temporary, 'overlay.json');
  const source = await readFile(original, 'utf8');
  const entry = '\treturn runAtomicRouteStageWithGuard(g, extraEdges, guard, fn)';
  assert.equal(source.split(entry).length, 2);
  await writeFile(
    instrumented,
    source.replace(entry, `\tobservePilotSourceRouteGuard(ctx, guard)\n${entry}`)
  );
  await copyFile(new URL('trace-source-crosshatch-test.go.txt', import.meta.url), trace);
  const replace = {
    [original]: instrumented,
    [join(root, routing, 'pilot_crosshatch_test.go')]: trace,
  };
  if (values.stage !== 'crosshatch') {
    const stageTrace = join(temporary, `${values.stage}_test.go`);
    await copyFile(
      new URL(`trace-source-${values.stage}-test.go.txt`, import.meta.url),
      stageTrace
    );
    replace[join(root, routing, `pilot_${values.stage}_test.go`)] = stageTrace;
  }
  if (values.stage === 'straight-fallback' || values.stage === 'reorder-duplicates') {
    const coordinator = join(root, routing, 'coordinator.go');
    const coordinatorTrace = join(temporary, 'coordinator.go');
    const original = await readFile(coordinator, 'utf8');
    const entry = '\t\tguard.pollAlways = true';
    assert.equal(original.split(entry).length, 2);
    await writeFile(
      coordinatorTrace,
      original.replace(entry, `${entry}\n\t\tobservePilotSourceRouteGuard(ctx, guard)`)
    );
    replace[coordinator] = coordinatorTrace;
  }
  if (values.stage === 'balance') {
    for (const filename of [
      'edge_postprocess_test.go',
      'balance_order_test.go',
      'port_interior_balance_test.go',
    ]) {
      const existing = join(root, routing, filename);
      const traced = join(temporary, filename);
      const source = await readFile(existing, 'utf8');
      const calls =
        /^(\s*)(?:(?:if )?err := )BalanceEdgeSegments\((?:ctx|context\.Background\(\)), (g|graph)\)[^\n]*$/gm;
      const matches = [...source.matchAll(calls)];
      assert(matches.length > 0, `Go balance test anchors missing in ${filename}`);
      await writeFile(
        traced,
        source.replace(
          calls,
          (line, indent, graph) => `${indent}observeNamedSourceBalance(t, ${graph})\n${line}`
        )
      );
      replace[existing] = traced;
    }
  }
  const pattern =
    values.stage === 'balance'
      ? '^(TestPilotSourceBalance|TestBalance.*|TestClusterBalancing|TestPostRouteStagesRestoreExactRoutesOnLateCancellation|TestPostRouteStagesEnforceInjectedWorkLimits)$'
      : values.stage === 'shortcut'
        ? '^(TestPilotSourceShortcut|TestShortcut.*)$'
        : `^TestPilotSource${name}$`;
  await writeFile(overlay, JSON.stringify({ Replace: replace }));
  const go = spawnSync(
    'go',
    [
      'test',
      '-mod=readonly',
      '-count=1',
      `-overlay=${overlay}`,
      '-run',
      pattern,
      '-v',
      `./${routing}`,
    ],
    { ...options, cwd: root, env: { ...process.env, GOFLAGS: '', GOWORK: 'off' } }
  );
  if (go.error) throw go.error;
  const prefix = `TALA_SOURCE_${name.toUpperCase()} `;
  assert.equal(
    go.status,
    0,
    `${go.stderr}${go.stdout
      .split('\n')
      .filter((line) => !line.startsWith(prefix))
      .join('\n')}`
  );
  const cases = go.stdout
    .split('\n')
    .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
  assert(cases.length > 40, `No direct source ${name} comparisons found.`);
  if (values.stage === 'balance') {
    const fixture = new URL(
      '../../crates/ferrigura-tala/src/layout_graph/source_views/route_stage/proof/balance-order.json',
      import.meta.url
    );
    assert.deepEqual(
      cases.filter(({ name }) =>
        name.startsWith('TestBalanceEdgeSegmentsPreservesContainerRouteOrder/')
      ),
      JSON.parse(await readFile(fixture, 'utf8'))
    );
  }
  const stringify = (value) =>
    JSON.stringify(value, (_, raw) => (Object.is(raw, -0) ? JSON.rawJSON('-0.0') : raw));
  if (values.oracle) await writeFile(resolve(values.oracle), `${stringify(cases)}\n`);
  const rust = execFileSync(resolve(values.rust), [`--source-${values.stage}`], {
    ...options,
    input: stringify(cases.map(({ input }) => input)),
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  const actual = JSON.parse(rust);
  assert.equal(actual.length, cases.length);
  for (const [index, { name, expected, openInventory }] of cases.entries()) {
    if (openInventory) {
      // Go may encounter the foreign owner at any position in the map scan.
      assert(Math.abs(actual[index].used - expected.used) <= openInventory, name);
      expected.used = actual[index].used;
    }
    assert.deepEqual(actual[index], expected, name);
  }
  const geometry =
    values.stage === 'tunnel'
      ? 'range bits and visibility'
      : 'route bits and exact backing identity';
  console.log(
    `${cases.length} source ${name} comparisons matched pinned Go ${geometry}, work and polls.`
  );
} finally {
  await rm(temporary, { recursive: true, force: true });
}
