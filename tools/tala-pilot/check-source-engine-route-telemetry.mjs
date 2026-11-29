import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';

const [d2, tests] = process.argv.slice(2);
assert(d2 && tests, 'Pass the pinned D2 checkout and the native test executable.');
const go = execFileSync(
  'go',
  [
    'test',
    '-mod=readonly',
    '-count=1',
    '-v',
    '-run',
    '^TestRouteSearchCorpusTelemetry$',
    './d2layouts/d2talalayout/internal/engine',
  ],
  { cwd: resolve(d2), encoding: 'utf8', timeout: 120_000 }
);
assert.match(go, /--- PASS: TestRouteSearchCorpusTelemetry /);
const rust = execFileSync(
  resolve(tests),
  ['source_pipeline_original_corpus_routes_within_calibrated_work', '--nocapture'],
  { encoding: 'utf8', timeout: 180_000 }
);
assert.match(rust, /test result: ok\. 1 passed;/);

function readWork(output) {
  const values = /route search corpus: cases=(\d+) flavor samples=(\d+) peak=(\d+)/.exec(output);
  assert(values, 'Missing original route search telemetry');
  return values.slice(1).map(Number);
}

const reference = readWork(go);
assert.deepEqual(readWork(rust), reference);
const [cases, samples, peak] = reference;
console.log(`Matched ${cases} original layouts, ${samples} search samples, and ${peak} peak work.`);
