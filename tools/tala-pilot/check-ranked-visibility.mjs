import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { measured, orientationFixtures } from './fixtures/selected-orientation.mjs';

const [reference, tracedReference, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(
  reference && tracedReference && rust,
  'Pass the pinned Go, ranked-visibility Go and Rust binaries.'
);
const prefix = 'TALA_PILOT_RANKED_VISIBILITY ';
const rigidWinners = JSON.parse(
  readFileSync(new URL('fixtures/rigid-winners.json', import.meta.url), 'utf8')
).slice(0, 2);
const compounds = orientationFixtures.filter(
  ({ members, trial }) => members.length && trial === 'distinct'
);
let proposals = 0;
let vertices = 0;

for (const fixture of [...rigidWinners, ...compounds]) {
  const options = {
    input: JSON.stringify(measured(fixture)),
    encoding: 'utf8',
    maxBuffer: 8_000_000,
    timeout: 30_000,
  };
  const original = execFileSync(reference, ['--default'], options);
  const traced = spawnSync(tracedReference, ['--default'], {
    ...options,
    env: { ...process.env, TALA_PILOT_TRACE_RANKED_VISIBILITY: '1' },
  });
  assert.ifError(traced.error);
  assert.equal(traced.status, 0, traced.stderr);
  assert.equal(traced.stdout, original, fixture.name);
  const captures = traced.stderr.split('\n').filter((line) => line.startsWith(prefix));
  assert(captures.length > 0, fixture.name);
  for (const capture of captures) {
    const { input, expected } = JSON.parse(capture.slice(prefix.length));
    const actual = JSON.parse(
      execFileSync(rust, ['--ranked-visibility'], { ...options, input: JSON.stringify(input) })
    );
    for (const { owners } of actual.vertices) owners.sort((a, b) => a.node - b.node);
    assert.deepEqual(actual, expected, fixture.name);
    proposals++;
    vertices += actual.vertices.length;
  }
}
console.log(
  `Matched ${vertices} ordered visibility vertices and port ownership in ${proposals} ranked Go scopes.`
);
