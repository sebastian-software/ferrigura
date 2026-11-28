// Compare PlaceNewEdges ownership, ordering, geometry, and accounting with the pinned Go source.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [d2, rust] = process.argv.slice(2).map((path) => resolve(path));
assert(d2 && rust, 'Pass the pinned D2 checkout and Rust pilot executable.');
const revision = 'b463ea5d47272f4da6e1e08012dbb15a6a4dbcde';
assert.equal(
  execFileSync('git', ['-C', d2, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim(),
  revision
);
const temporary = await mkdtemp(join(tmpdir(), 'tala-selected-edge-labels-'));
const packageDir = 'd2layouts/d2talalayout/internal/labeling';
const prefix = 'TALA_SELECTED_EDGE_LABELS ';
try {
  const fixed = join(d2, packageDir, 'fixed_caption_test.go');
  const placement = join(d2, packageDir, 'placement.go');
  const test = join(temporary, 'fixed_caption_test.go');
  const observer = join(temporary, 'placement.go');
  const overlay = join(temporary, 'overlay.json');
  const testSource = await readFile(fixed, 'utf8');
  const testExtension = await readFile(
    new URL('trace-selected-edge-labels.go.txt', import.meta.url),
    'utf8'
  );
  await writeFile(
    test,
    testSource.replace('import (', 'import (\n"encoding/json"\n"fmt"') + testExtension
  );
  const source = await readFile(placement, 'utf8');
  const start = source.indexOf('func placeNewEdges(');
  const returnCall =
    'return placeMovableEdgeLabels(g, sortedEdges, placedFakeNodes, sharedSegmentFakeNodes, guard)';
  assert(start !== -1 && source.slice(start).split(returnCall).length === 2);
  const captureWork = `err = ${returnCall.slice(7)}\npilotSelectedLabelWork = guard.used\nreturn err`;
  await writeFile(
    observer,
    source.slice(0, start) +
      source.slice(start).replace(returnCall, captureWork) +
      '\nvar pilotSelectedLabelWork int64\n'
  );
  await writeFile(overlay, JSON.stringify({ Replace: { [fixed]: test, [placement]: observer } }));
  const go = execFileSync(
    'go',
    [
      'test',
      '-overlay',
      overlay,
      `./${packageDir}`,
      '-run',
      '^TestPilotSelectedEdgeCaptions$',
      '-v',
      '-count=1',
    ],
    { cwd: d2, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 60_000 }
  );
  const records = go
    .split('\n')
    .filter((line) => line.startsWith(prefix))
    .map((line) => JSON.parse(line.slice(prefix.length)));
  assert.equal(records.length, 9);
  for (const { name, input, expected } of records) {
    const actual = JSON.parse(
      execFileSync(rust, ['--place-new-edge-labels'], {
        encoding: 'utf8',
        input: JSON.stringify(input),
        timeout: 60_000,
      })
    );
    assert.deepEqual(actual, expected, name);
    console.log(`${name} · ${actual.work} work units`);
  }
} finally {
  await rm(temporary, { force: true, recursive: true });
}
