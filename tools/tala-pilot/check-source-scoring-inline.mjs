// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned Go checkout and the Rust test executable.');

function replace(source, original, replacement) {
  assert.equal(source.split(original).length, 2, original);
  return source.replace(original, replacement);
}

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-scoring-inline-test.go.txt',
  packageName: 'placementcost',
  testPattern: '^TestEvaluateNodeEdgeLengthMatchesReference$',
  sourceHooks: {
    'edge_length_inline_test.go'(source) {
      const test = 'func TestEvaluateNodeEdgeLengthMatchesReference(t *testing.T) {';
      const nextTest = '\n// appendScoringAncestry';
      const [prefix, tests] = source.split(test);
      assert(tests, test);
      let [body, rest] = tests.split(nextTest);
      assert(rest, nextTest);
      body = replace(
        body,
        'for trial := 0; trial < 60; trial++ {',
        'for trial := 0; trial < 60; trial++ {\n\t\tsourceInlineTrial, sourceInlineIndex = trial, 0'
      );
      body = replace(
        body,
        'for _, options := range []EdgeLengthOptions{',
        'for profile, options := range []EdgeLengthOptions{'
      );
      body = replace(
        body,
        'for _, n := range g.Nodes {',
        'sourceInlineProfile = profile\n\t\t\tfor _, n := range g.Nodes {'
      );
      body = replace(
        body,
        '// Cancellation is observed at the same polling point.',
        '// Cancellation is observed at the same polling point.\n\tvar canceled []int'
      );
      body = replace(
        body,
        '_, gotErr := evaluateNodeWith(ctx, n, options, evaluateNodeEdgeLength)',
        '_, gotErr := evaluateNodeWith(ctx, n, options, evaluateNodeEdgeLength)\n\t\tcanceled = append(canceled, ctx.checks)'
      );
      const end = '\n\t}\n}\n';
      assert(body.endsWith(end));
      body =
        body.slice(0, -end.length) +
        '\n\t}\n\tobserveSourceInlineScore(n, got, gotPolls, canceled)\n}\n';
      return prefix + test + body + nextTest + rest;
    },
    'test_helpers_test.go'(source) {
      source = replace(
        source,
        'type cancelAfterErrChecks struct {',
        'type cancelAfterErrChecks struct {\n\tchecks int'
      );
      return replace(
        source,
        'func (ctx *cancelAfterErrChecks) Err() error {',
        'func (ctx *cancelAfterErrChecks) Err() error {\n\tctx.checks++'
      );
    },
  },
});

const rust = execFileSync(
  resolve(nativeTests),
  [
    'source_node_edge_length_inline_matches_original_runtime_cases',
    '--nocapture',
    '--test-threads=1',
  ],
  {
    encoding: 'utf8',
    timeout: 60_000,
    maxBuffer: 8_000_000,
    env: { ...process.env, TALA_TRACE_SCORING_INLINE: '1' },
  }
).split('\n');

function observations(lines) {
  const prefix = 'TALA_SOURCE_SCORING_INLINE ';
  return lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
}

const expected = observations(go);
const actual = observations(rust);
assert.equal(expected.length, 9078);
assert.equal(actual.length, expected.length);
for (let index = 0; index < expected.length; index++) {
  assert.deepEqual(actual[index], expected[index], `inline score ${index}`);
}
let fingerprint = 0xcbf2_9ce4_8422_2325n;
for (const row of expected) {
  for (const byte of Buffer.from(`${JSON.stringify(row)}\n`)) {
    fingerprint = BigInt.asUintN(64, (fingerprint ^ BigInt(byte)) * 0x0100_0000_01b3n);
  }
}
console.log(
  `Matched ${expected.length} source reference scores and cancellation points against pinned Go (${fingerprint.toString(16).padStart(16, '0')}).`
);
