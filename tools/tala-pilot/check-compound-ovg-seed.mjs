// Compare the first visibility graph stages for positioned nested rectangles.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const [reference, traced, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(reference && traced && rust, 'Pass the Go, traced Go and native Rust executables.');
let compared = 0;
for (const fixture of ['library-architecture', 'native-boundary', 'service-mesh']) {
  const input = await readFile(
    new URL(`captures/${fixture}.measured.json`, import.meta.url),
    'utf8'
  );
  const options = { input, encoding: 'utf8', timeout: 60_000, maxBuffer: 16_000_000 };
  for (const seed of [1, 2, 3]) {
    const flags = ['--seed', String(seed)];
    const trace = spawnSync(traced, flags, {
      ...options,
      env: { ...process.env, TALA_PILOT_TRACE_COMPOUND_OVG: '1' },
    });
    assert.ifError(trace.error);
    assert.equal(trace.status, 0, trace.stderr);
    assert.equal(trace.stdout, execFileSync(reference, flags, options));
    const prefix = 'TALA_PILOT_COMPOUND_OVG ';
    const boundaries = trace.stderr
      .split('\n')
      .flatMap((line) => (line.startsWith(prefix) ? [JSON.parse(line.slice(prefix.length))] : []));
    assert(boundaries.length >= 3 && boundaries.length % 3 === 0, `${fixture} seed ${seed}`);
    for (const [stage, { expected, ...positioned }] of boundaries.entries()) {
      assert.equal(positioned.stage, ['seed', 'edge_points', 'boundary_points'][stage % 3]);
      const native = execFileSync(rust, ['--compound-ovg-seed'], {
        ...options,
        input: JSON.stringify(positioned),
      });
      const observed = JSON.parse(native);
      if (positioned.stage === 'boundary_points') {
        const coordinates = ({ point: a }, { point: b }) => a.x - b.x || a.y - b.y;
        observed.vertices.sort(coordinates);
        expected.vertices.sort(coordinates);
      }
      assert.deepEqual(observed, expected, `${fixture} seed ${seed} stage ${positioned.stage}`);
      compared++;
    }
  }
}
console.log(
  `Matched ${compared} nested port, intersection, edge-fill and outer-boundary visibility captures.`
);
