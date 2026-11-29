import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, rust] = process.argv.slice(2);
assert(checkout && rust, 'Pass the pinned D2 checkout and native probe.');
const { output, cases } = await getCases();
assert.equal(cases.length, 2200);
assert.match(output, /--- PASS: TestFindClosestUnoccupiedMatchesLegacy /);
assert.match(output, /--- PASS: TestScanTableMatchesOverlapScan /);
assert.match(output, /--- PASS: TestFillPlacementPointsLargeNodesMatchesLegacy /);

let searches = 0;
let overlaps = 0;
let fills = 0;
for (let offset = 0; offset < cases.length; offset += 60) {
  const rows = cases.slice(offset, offset + 60);
  const actual = JSON.parse(
    execFileSync(resolve(rust), ['--source-optimizer-unoccupied'], {
      input: JSON.stringify(rows.map(({ input }) => input)),
      encoding: 'utf8',
      timeout: 60_000,
      maxBuffer: 2_000_000,
    })
  );
  for (const [index, { input, trial, expected }] of rows.entries()) {
    assert.deepEqual(actual[index], expected, `${input.kind} trial ${trial}`);
    if (input.kind === 'nearest') searches += expected.length;
    else if (input.kind === 'fill') fills += expected.length;
    else overlaps += 2 * expected.length;
  }
}
assert.equal(searches, 2706);
assert.equal(overlaps, 48000);
assert.equal(fills, 816);
console.log(
  `Matched ${searches} nearest searches, ${overlaps} overlap scans, and ${fills} candidate fills with ordered point bits and exact work.`
);

async function getCases() {
  const lines = await observeSourceTest(checkout, {
    observer: 'trace-source-unoccupied-test.go.txt',
    packageName: 'placement',
    testPattern:
      '^(TestFindClosestUnoccupiedMatchesLegacy|TestScanTableMatchesOverlapScan|TestPilotSourceClosestUnoccupied|TestPilotSourceOptimizerScan|TestFillPlacementPointsLargeNodesMatchesLegacy|TestPilotSourceFillPlacementPoints)$',
  });
  const prefix = 'TALA_SOURCE_UNOCCUPIED ';
  return {
    output: lines.join('\n'),
    cases: lines
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length))),
  };
}
