// Compare all route flavors and the selected paths for positioned compounds.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, traced, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && traced && rust, 'Pass the Go, traced Go and native Rust executables.');
const rawPrefix = 'TALA_PILOT_RAW_ROUTES ';
const selectedPrefix = 'TALA_PILOT_SELECTED_ROUTES ';
let passCount = 0;
let pathCount = 0;
for (const fixture of ['library-architecture', 'native-boundary', 'service-mesh']) {
  const input = await readFile(
    new URL(`captures/${fixture}.measured.json`, import.meta.url),
    'utf8'
  );
  const options = { input, encoding: 'utf8', timeout: 60_000, maxBuffer: 64_000_000 };
  for (const seed of [1, 2, 3]) {
    const flags = ['--seed', String(seed)];
    const trace = spawnSync(traced, flags, {
      ...options,
      env: { ...process.env, TALA_PILOT_TRACE_RAW_ROUTES: '1' },
    });
    assert.ifError(trace.error);
    assert.equal(trace.status, 0, trace.stderr);
    assert.equal(trace.stdout, execFileSync(reference, flags, options));
    const passes = routingPasses(trace.stderr);
    assert(passes.length > 0, `${fixture} seed ${seed} did not capture any compound routes`);
    for (const [index, { flavors, selected }] of passes.entries()) {
      const positioned = flavors[0]?.input;
      const label = `${fixture} seed ${seed} pass ${index + 1}`;
      assert.equal(flavors.length, 3, label);
      assert(positioned?.frames, label);
      for (const entry of flavors) assert.deepEqual(entry.input, positioned, label);
      const observed = JSON.parse(
        execFileSync(rust, ['--raw-route-flavors'], {
          ...options,
          input: JSON.stringify(positioned),
        })
      );
      assert.equal(
        new Set(observed.flavors.map(({ flavor }) => flavor)).size,
        flavors.length,
        label
      );
      const expected = observed.flavors.map(({ flavor }) => {
        const capture = flavors.find((entry) => entry.flavor === flavor);
        assert(capture, `${label} is missing ${flavor}`);
        return { flavor, cost: capture.cost, routes: capture.routes };
      });
      assert.deepEqual(observed.flavors, expected, `${label} raw paths and costs`);
      assert.deepEqual(observed.selected, selected, `${label} selected materialized paths`);
      passCount++;
      pathCount += expected.reduce((total, { routes }) => total + routes.length, 0);
    }
  }
}
console.log(
  `Matched ${pathCount} raw paths and ${passCount} selected materializations on nested rectangles.`
);

function routingPasses(output) {
  const passes = [];
  let flavors = [];
  for (const line of output.split('\n')) {
    if (line.startsWith(rawPrefix)) {
      const capture = JSON.parse(line.slice(rawPrefix.length));
      if (capture.input.frames) flavors.push(capture);
    }
    if (line.startsWith(selectedPrefix) && flavors.length > 0) {
      passes.push({ flavors, selected: JSON.parse(line.slice(selectedPrefix.length)) });
      flavors = [];
    }
  }
  assert.equal(flavors.length, 0, 'An unfinished raw compound routing pass was recorded');
  return passes;
}
