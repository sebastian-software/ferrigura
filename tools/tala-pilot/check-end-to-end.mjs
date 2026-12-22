// Compare the native runtime with the unmodified Go engine on the same measured input.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual, parseArgs } from 'node:util';

const { values } = parseArgs({
  options: {
    reference: { type: 'string' },
    ferrigura: { type: 'string' },
    rust: { type: 'string' },
    case: { type: 'string', multiple: true },
    'explicit-seeds': { type: 'boolean' },
    'source-seed-trials': { type: 'boolean' },
  },
});
assert(
  values.reference && values.ferrigura && values.rust,
  'Pass --reference, --ferrigura and --rust.'
);
const sourceTrials = values['source-seed-trials'] ?? false;
const reference = resolve(values.reference);
const ferrigura = resolve(values.ferrigura);
const rust = resolve(values.rust);
const fixtures = fileURLToPath(new URL('fixtures/', import.meta.url));
const available = (await readdir(fixtures, { recursive: true }))
  .filter((name) => name.endsWith('.mmd'))
  .sort();
// The public renderer folds a short cycle declared in reading order into two
// rows of fixed positions and lets TALA route it (decision 0026). Its SVG then
// differs from Go's on purpose. For these fixtures the check paints the native
// layout without the fold against Go's and requires the public drawing to keep
// exactly these rows, read along the diagram's direction.
const folds = new Map([
  [
    'delivery-cycle.mmd',
    [
      ['Plan', 'Code', 'Build'],
      ['Watch', 'Ship', 'Test'],
    ],
  ],
]);
for (const name of folds.keys()) assert(available.includes(name), `Unknown folded fixture ${name}`);
const selected = values.case ?? available;
assert(selected.length > 0, 'No flowchart fixtures');
assert.equal(new Set(selected).size, selected.length, 'A fixture was selected more than once');
for (const name of selected) assert(available.includes(name), `Unknown fixture ${name}`);

const temp = await mkdtemp(join(tmpdir(), 'ferrigura-tala-parity-'));
const results = [];
const seedResults = [];
try {
  for (const name of selected) {
    const source = join(fixtures, name);
    let measured;
    try {
      measured = run(ferrigura, ['measure', source]);
    } catch (error) {
      results.push({ name, status: 'oracle-input-error', detail: diagnostic(error) });
      continue;
    }
    if (values['explicit-seeds']) {
      for (const seed of [1, 2, 3]) {
        const result = await compareConfiguredSeed(source, measured, seed);
        seedResults.push({ name, seed, ...result });
      }
    }

    let capture;
    let expected;
    try {
      capture = run(reference, ['--default'], measured);
      expected = geometry(JSON.parse(capture));
    } catch (error) {
      results.push({ name, status: 'oracle-input-error', detail: diagnostic(error) });
      continue;
    }
    let actual;
    let sourceLayout;
    try {
      sourceLayout = sourceTrials ? readSourceLayout(measured) : null;
      actual = geometry(sourceLayout ?? JSON.parse(run(rust, ['--layout'], measured)));
    } catch (error) {
      results.push({ name, status: 'rust-error', detail: diagnostic(error) });
      continue;
    }
    const difference = firstDifference(expected, actual);
    if (difference) {
      results.push({ name, status: 'geometry-mismatch', ...difference });
      continue;
    }
    if (!sourceTrials && ['nested-clusters', 'disconnected-compounds'].includes(dirname(name))) {
      const seededDifference = compareCompoundSeeds(measured);
      if (seededDifference) {
        results.push({ name, ...seededDifference });
        continue;
      }
    }
    const capturePath = join(temp, 'reference.json');
    await writeFile(capturePath, capture);
    let expectedSvg;
    try {
      expectedSvg = run(ferrigura, ['paint', source, capturePath]);
    } catch (error) {
      results.push({ name, status: 'oracle-paint-error', detail: diagnostic(error) });
      continue;
    }
    try {
      if (!sourceTrials && folds.has(name)) {
        results.push({ name, ...checkFold(source, expectedSvg, folds.get(name)) });
        continue;
      }
      const actualSvg = sourceTrials
        ? await paintSourceLayout(source, sourceLayout)
        : run(ferrigura, ['tala', source]);
      results.push({ name, status: actualSvg === expectedSvg ? 'pass' : 'svg-mismatch' });
    } catch (error) {
      results.push({ name, status: 'rust-render-error', detail: diagnostic(error) });
    }
  }
} finally {
  await rm(temp, { recursive: true, force: true });
}

const passed = results.filter(({ status }) => status === 'pass').length;
const seeded = seedResults.filter(({ status }) => status === 'pass').length;
const report = { reference: 'D2 default layout', passed, total: results.length, results };
if (sourceTrials) report.implementation = 'source seed trials';
if (values['explicit-seeds']) {
  report.explicitSeeds = { passed: seeded, total: seedResults.length, results: seedResults };
}
console.log(JSON.stringify(report, null, 2));
process.exitCode = passed === results.length && seeded === seedResults.length ? 0 : 1;

async function compareConfiguredSeed(source, measured, seed) {
  let goCapture;
  let expected;
  try {
    goCapture = run(reference, ['--seed', String(seed)], measured);
    expected = geometry(JSON.parse(goCapture));
  } catch (error) {
    return { status: 'oracle-seed-error', detail: diagnostic(error) };
  }
  let rustCapture;
  let actual;
  try {
    const graph = JSON.parse(measured);
    const request = JSON.stringify({ graph, seeds: [seed], maxConcurrency: 1 });
    rustCapture = sourceTrials
      ? JSON.stringify(readSourceLayout(measured, seed))
      : run(rust, ['--layout-configured'], request);
    actual = geometry(JSON.parse(rustCapture));
  } catch (error) {
    return { status: 'rust-seed-error', detail: diagnostic(error) };
  }
  const difference = firstDifference(expected, actual);
  if (difference) return { status: 'seed-geometry-mismatch', ...difference };

  const goPath = join(temp, 'configured-go.json');
  const rustPath = join(temp, 'configured-rust.json');
  await writeFile(goPath, goCapture);
  await writeFile(rustPath, rustCapture);
  try {
    const expectedSvg = run(ferrigura, ['paint', source, goPath]);
    const actualSvg = run(ferrigura, [sourceTrials ? 'paint-source' : 'paint', source, rustPath]);
    return { status: actualSvg === expectedSvg ? 'pass' : 'seed-svg-mismatch' };
  } catch (error) {
    return { status: 'seed-paint-error', detail: diagnostic(error) };
  }
}

function readSourceLayout(measured, seed) {
  const graph = JSON.parse(measured);
  const input = seed === undefined ? { graph } : { graph, seeds: [seed], maxConcurrency: 1 };
  return JSON.parse(run(rust, ['--source-seed-trials'], JSON.stringify(input))).layout;
}

function checkFold(source, expectedSvg, rows) {
  if (run(ferrigura, ['reference-tala', source]) !== expectedSvg) {
    return { status: 'svg-mismatch', fold: 'the unfolded native drawing differs from Go' };
  }
  if (run(ferrigura, ['tala', source]) === expectedSvg) {
    return { status: 'fold-missing', fold: 'the public drawing equals the unfolded Go drawing' };
  }
  const { direction } = JSON.parse(run(ferrigura, ['measure', source]));
  const nodes = new Map(
    JSON.parse(run(ferrigura, ['tala-geometry', source])).nodes.map((node) => [node.id, node])
  );
  const sideways = ['LR', 'RL'].includes(direction);
  const [along, across] = sideways ? ['x', 'y'] : ['y', 'x'];
  const center = (node, axis) => node[axis] + node[axis === 'x' ? 'width' : 'height'] / 2;
  const sign = ['RL', 'BT'].includes(direction) ? -1 : 1;
  const placed = rows.flat();
  if (nodes.size !== placed.length || placed.some((id) => !nodes.has(id))) {
    return { status: 'fold-changed', fold: `expected exactly the nodes ${placed.join(', ')}` };
  }
  const lines = rows.map((row) => row.map((id) => nodes.get(id)));
  for (const [index, row] of lines.entries()) {
    const line = center(row[0], across);
    for (const [column, node] of row.entries()) {
      if (center(node, across) !== line) {
        return { status: 'fold-changed', fold: `${node.id} left row ${index + 1}` };
      }
      if (column > 0 && sign * (center(node, along) - center(row[column - 1], along)) <= 0) {
        return { status: 'fold-changed', fold: `${node.id} is out of order in row ${index + 1}` };
      }
      if (index > 0 && center(node, along) !== center(lines[0][column], along)) {
        return { status: 'fold-changed', fold: `${node.id} left column ${column + 1}` };
      }
    }
    if (index > 0 && line <= center(lines[index - 1][0], across)) {
      return { status: 'fold-changed', fold: `row ${index + 1} is not after row ${index}` };
    }
  }
  return { status: 'pass', fold: `${rows.length} rows` };
}

async function paintSourceLayout(source, layout) {
  const path = join(temp, 'source-trial.json');
  await writeFile(path, JSON.stringify(layout));
  return run(ferrigura, ['paint-source', source, path]);
}

function compareCompoundSeeds(measured) {
  const graph = JSON.parse(measured);
  for (const seed of [1, 2, 3]) {
    let expected;
    try {
      expected = geometry(JSON.parse(run(reference, ['--seed', String(seed)], measured)));
    } catch (error) {
      return { status: 'oracle-seed-error', seed, detail: diagnostic(error) };
    }
    let actual;
    try {
      actual = geometry(
        JSON.parse(run(rust, ['--compound-layout-selected'], JSON.stringify({ graph, seed })))
          .layout
      );
    } catch (error) {
      return { status: 'rust-seed-error', seed, detail: diagnostic(error) };
    }
    const difference = firstDifference(expected, actual);
    if (difference) return { status: 'seed-geometry-mismatch', seed, ...difference };
  }
  return null;
}

function run(binary, args, input) {
  return execFileSync(binary, args, {
    encoding: 'utf8',
    input,
    stdio: ['pipe', 'pipe', 'pipe'],
    timeout: 60_000,
    maxBuffer: 8 * 1024 * 1024,
  });
}

function diagnostic(error) {
  return error.stderr?.trim() || error.message;
}

function geometry(layout) {
  return {
    nodes: layout.nodes,
    edges: layout.edges.map(({ id, points, label }) => ({ id, points, label: label ?? null })),
  };
}

function firstDifference(expected, actual) {
  for (const section of ['nodes', 'edges']) {
    const want = expected[section];
    const got = actual[section];
    if (want.length !== got.length) {
      return { path: `${section}.length`, expected: want.length, actual: got.length };
    }
    for (let index = 0; index < want.length; index++) {
      for (const field of Object.keys(want[index])) {
        if (!isDeepStrictEqual(want[index][field], got[index][field])) {
          return {
            path: `${section}[${index}].${field}`,
            id: want[index].id,
            expected: want[index][field],
            actual: got[index][field],
          };
        }
      }
    }
  }
}
