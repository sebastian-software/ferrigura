import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { observeSourceTest } from './source-go-observation.mjs';

const [d2, mode] = process.argv.slice(2);
assert(d2 && (mode === undefined || mode === '--write'), 'Pass the pinned D2 checkout.');
const lines = await observeSourceTest(d2, {
  observer: 'trace-source-place-ownership-test.go.txt',
  packageName: 'placement',
  testPattern:
    '^(TestPilotSourcePlaceOwnerFixture|TestPlaceCancellationRestoresExactPreexistingOwners|TestPlacePanicRestoresExactPreexistingOwners|TestPlaceSnapshotCancellationRestoresPriorState|TestPlaceSuccessCommitsFinalOwners)$',
});
const prefix = 'TALA_SOURCE_PLACE_OWNER_FIXTURE ';
const rows = lines.filter((line) => line.startsWith(prefix));
assert.equal(rows.length, 1);
const fixture = JSON.parse(rows[0].slice(prefix.length));
const pinned = new URL(
  '../../crates/ferrigura-tala/src/source_engine/placement_controller/ownership.json',
  import.meta.url
);
if (mode === '--write') {
  await writeFile(pinned, JSON.stringify(fixture) + '\n');
} else {
  assert.deepEqual(fixture, JSON.parse(await readFile(pinned, 'utf8')));
}
console.log('The original Place ownership tests and pinned cluster fixture pass.');
