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
    const stages = ['seed', 'edge_points', 'boundary_points', 'tunnels', 'links'];
    assert(
      boundaries.length >= stages.length && boundaries.length % stages.length === 0,
      `${fixture} seed ${seed}`
    );
    for (const [stage, { expected, ...positioned }] of boundaries.entries()) {
      assert.equal(positioned.stage, stages[stage % stages.length]);
      const request = { ...positioned };
      let mode = '--compound-ovg-seed';
      if (positioned.stage === 'links' || positioned.stage === 'tunnels') {
        mode = `--compound-ovg-${positioned.stage}`;
        request.stage = null;
      }
      const observed = JSON.parse(
        execFileSync(rust, [mode], {
          ...options,
          input: JSON.stringify(request),
        })
      );
      const normalize =
        positioned.stage === 'links'
          ? linkedGeometry
          : positioned.stage === 'boundary_points' || positioned.stage === 'tunnels'
            ? byCoordinates
            : (geometry) => geometry;
      assert.deepEqual(
        normalize(observed),
        normalize(expected),
        `${fixture} seed ${seed} stage ${positioned.stage}`
      );
      compared++;
    }
  }
}
console.log(
  `Matched ${compared} nested port, intersection, edge-fill boundary, tunnel and linked visibility captures.`
);

function byCoordinates({ vertices, portsByNode, tunnelLinks }) {
  const coordinates = ({ point: a }, { point: b }) => a.x - b.x || a.y - b.y;
  return {
    vertices: vertices.toSorted(coordinates),
    ports: portsByNode.map((slots) => slots.map((slot) => vertices[slot].point)),
    tunnels: tunnelLinks?.map((link) => link.map((slot) => vertices[slot].point)),
  };
}

function linkedGeometry({
  vertices,
  portsByNode,
  links,
  centersByNode,
  nearPortOwners,
  tunnelLinkCount,
}) {
  const ownerOfCenter = new Map(centersByNode.map((slot, index) => [slot, index]));
  const keys = vertices.map(
    ({ point }, slot) => `${point.x},${point.y},${ownerOfCenter.get(slot) ?? ''}`
  );
  const connection = ([from, to]) => [keys[from], keys[to]].sort().join(' -> ');
  return {
    vertices: vertices.map(({ owners }, slot) => `${keys[slot]} ${JSON.stringify(owners)}`).sort(),
    ports: portsByNode.map((slots) => slots.map((slot) => keys[slot])),
    centers: centersByNode.map((slot) => keys[slot] ?? null),
    links: links.map(connection).sort(),
    near: nearPortOwners.map((owners, slot) => `${keys[slot]} ${owners.join(',')}`).sort(),
    tunnelLinkCount,
  };
}
