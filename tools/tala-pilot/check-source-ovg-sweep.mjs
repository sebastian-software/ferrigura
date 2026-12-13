// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests, mode] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');
const prefix = 'TALA_SOURCE_OVG_SWEEP ';
const records = (lines) =>
  lines
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));

function captureNamedSweep(source) {
  const begin = source.indexOf('func TestOVGConnectNodesCountedMatchesStepped(');
  const end = source.indexOf('\n// addEdgesNodes', begin);
  assert(begin >= 0 && end > begin);
  let named = source.slice(begin, end);
  function insert(marker, observation) {
    assert.equal(named.split(marker).length, 2, marker);
    named = named.replace(marker, marker + observation);
  }
  const attempts = '\t\tfor attempt := range 4 {';
  assert.equal(named.split(attempts).length, 2, attempts);
  named = named.replace(attempts, '\t\tvar ferriguraRuns []ferriguraSweepRun\n' + attempts);
  insert(
    '\t\t\tpair.compare(t, "connectNodes", steppedErr, countedErr)',
    '\n\t\t\tif ferriguraSweepTrial(trial) {\n\t\t\t\tferriguraRuns = append(ferriguraRuns, ferriguraSweepResult(counted, pair.counted, countedErr))\n\t\t\t}'
  );
  const finish = named.lastIndexOf('\n\t}');
  assert(finish > 0);
  named =
    named.slice(0, finish) +
    '\n\t\tif len(ferriguraRuns) > 0 {\n\t\t\tferriguraSweepEmit(t, ferriguraSweepFixtureFrom(graph, base, ferriguraSweepTrialName(trial)), ferriguraRuns)\n\t\t}' +
    named.slice(finish);
  return source.slice(0, begin) + named + source.slice(end);
}

function summarize(actual, expected) {
  const summary = {};
  for (const [field, value] of Object.entries(expected)) {
    const observed = actual[field];
    if (isDeepStrictEqual(observed, value)) continue;
    if (field === 'edges' || field === 'adjacency') {
      const index = value.findIndex((item, slot) => !isDeepStrictEqual(item, observed[slot]));
      summary[field] = {
        count: [observed.length, value.length],
        first: index < 0 ? null : [index, observed[index], value[index]],
      };
    } else if (field === 'horizontal' || field === 'vertical') {
      const key = Object.keys(value).find(
        (item) => !isDeepStrictEqual(value[item], observed[item])
      );
      summary[field] = {
        count: [Object.keys(observed).length, Object.keys(value).length],
        first: key === undefined ? null : [key, observed[key]?.slice(0, 8), value[key].slice(0, 8)],
      };
    } else {
      summary[field] = [observed, value];
    }
  }
  return summary;
}

const temp = mkdtempSync(join(tmpdir(), 'tala-source-ovg-sweep-'));
const observer = 'trace-source-ovg-sweep-test.go.txt';
const packageName = 'routing';
const examples = join(temp, 'cases.json');
const mismatches = [];
let compared = 0;
try {
  function compare(cases) {
    writeFileSync(examples, JSON.stringify(cases.map(({ input }) => input)));
    const output = execFileSync(
      resolve(nativeTests),
      ['source_ovg_connection_sweep_matches_pinned_go', '--nocapture', '--ignored'],
      {
        encoding: 'utf8',
        env: { ...process.env, TALA_SOURCE_OVG_SWEEP_INPUTS: examples },
        maxBuffer: 16_000_000,
      }
    );
    const actual = records(output.split('\n'));
    assert.equal(actual.length, cases.length);
    for (const [index, { name, expected }] of cases.entries()) {
      assert.equal(actual[index].length, expected.length, name);
      compared += expected.length;
      for (const [attempt, receipt] of expected.entries()) {
        const diff = summarize(actual[index][attempt], receipt);
        if (Object.keys(diff).length) mismatches.push({ name, attempt, diff });
      }
    }
  }

  const direct = records(
    await observeSourceTest(checkout, {
      observer,
      packageName,
      testPattern: '^TestFerriguraSourceOvgConnectionSweep$',
    })
  );
  assert.equal(direct.length, 6);
  compare(direct);
  if (mode !== 'direct') {
    let fixtures = 0;
    for (let from = 0; from < 120; from += 12) {
      process.env.FERRIGURA_OVG_SWEEP_FROM = String(from);
      process.env.FERRIGURA_OVG_SWEEP_TO = String(from + 12);
      const cases = records(
        await observeSourceTest(checkout, {
          observer,
          packageName,
          testPattern: '^TestOVGConnectNodesCountedMatchesStepped$',
          sourceHooks: { 'ovg_fastpath_test.go': captureNamedSweep },
        })
      );
      compare(cases);
      fixtures += cases.length;
    }
    assert.equal(fixtures, 120);
  }
} finally {
  rmSync(temp, { recursive: true, force: true });
}
for (const mismatch of mismatches.slice(0, 15)) console.error(JSON.stringify(mismatch));
assert.equal(
  mismatches.length,
  0,
  `${mismatches.length} / ${compared} connection sweeps differ from pinned Go.`
);
console.log(
  `Matched ${compared} source OVG connection sweeps, including order, exact distances and limits.`
);
