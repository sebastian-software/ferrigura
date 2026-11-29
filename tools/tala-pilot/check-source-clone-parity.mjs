// SPDX-License-Identifier: MPL-2.0
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { observeSourceTest } from './source-go-observation.mjs';

const [checkout, nativeTests] = process.argv.slice(2);
assert(checkout && nativeTests, 'Pass the pinned D2 checkout and the Rust test executable.');

function before(source, anchor, addition) {
  assert(source.includes(anchor), anchor);
  return source.replace(anchor, addition + anchor);
}

function after(source, anchor, addition) {
  assert(source.includes(anchor), anchor);
  return source.replace(anchor, anchor + addition);
}

function atEnd(source, addition) {
  const closing = source.lastIndexOf('\n}');
  assert(closing >= 0);
  return source.slice(0, closing) + '\n' + addition + source.slice(closing);
}

const errorAnchor =
  '\t\t\t\tt.Fatalf("Clone() = (%v, %v), want nil and error containing %q", direct, err, test.directWant)\n\t\t\t}';
function observeFailure(source) {
  return after(
    source,
    errorAnchor,
    '\n\t\t\tobserveSourceCloneParity(test.name, []string{err.Error(), test.codecWant})'
  );
}

const hooks = {
  TestCloneMatchesGraphJSONProjection(source) {
    return before(
      source,
      '\t\t\tif !reflect.DeepEqual(directProjection, codecProjection)',
      '\t\t\tobserveSourceCloneParity(test.name, directProjection)\n'
    );
  },
  TestCloneKeepsInactiveVesselsDetached(source) {
    return atEnd(
      source,
      '\tobserveSourceCloneParity("detached vessels", []layoutgraph.EntityID{cluster.Vessel.ID, sequence.Vessel.ID})'
    );
  },
  TestCloneAcceptsInactiveGroupingVesselHubSpokes(source) {
    const match =
      'if len(spokes) == 2 && spokes[0] == clusterVessel && spokes[1] == sequenceVessel {';
    return after(
      source,
      match,
      '\n\t\t\tobserveSourceCloneParity("inactive spokes", []layoutgraph.EntityID{spokes[0].ID, spokes[1].ID})'
    );
  },
  TestCloneOwnsIndependentGraphState(source) {
    return atEnd(
      source,
      `\tobserveSourceCloneParity("independent clone", map[string]any{
		"sourceX": sourceEdge.Points[0].X, "clonedX": clonedEdge.Points[0].X,
		"sourceStroke": sourceEdge.Style.Stroke.Value, "clonedStroke": clonedEdge.Style.Stroke.Value,
		"vessels": []layoutgraph.EntityID{cluster.Vessel.ID, sequence.Vessel.ID}, "tree": clonedTree.Node.ID,
	})`
    );
  },
  TestCloneRejectsDistinctAuxiliaryRecordsWithReusedIDs: observeFailure,
  TestCloneRejectsContainerChildAndHubSpokeAliases: observeFailure,
};

const go = await observeSourceTest(checkout, {
  observer: 'trace-source-clone-parity-test.go.txt',
  packageName: 'layoutgraph',
  testPattern: `^(${Object.keys(hooks).join('|')})$`,
  sourceHooks: {
    'clone_parity_test.go'(source) {
      for (const [name, hook] of Object.entries(hooks)) {
        const start = source.indexOf(`func ${name}(`);
        assert(start >= 0, name);
        const next = source.indexOf('\nfunc ', start + 1);
        const end = next < 0 ? source.length : next;
        source = source.slice(0, start) + hook(source.slice(start, end)) + source.slice(end);
      }
      return source;
    },
  },
});
const rust = execFileSync(
  resolve(nativeTests),
  ['clone::tests::parity', '--nocapture', '--test-threads=1'],
  { encoding: 'utf8', timeout: 60_000 }
).split('\n');
const prefix = 'TALA_CLONE_PARITY ';
function observations(lines) {
  const cases = lines
    .filter((line) => line.includes(prefix))
    .map((line) => JSON.parse(line.slice(line.indexOf(prefix) + prefix.length)));
  const indexed = new Map(cases.map(({ case: name, observed }) => [name, observed]));
  assert.equal(indexed.size, cases.length);
  return indexed;
}
const expected = observations(go);
const actual = observations(rust);
assert.equal(expected.size, 19);
assert.equal(actual.size, expected.size);
for (const [name, want] of expected) assert.deepEqual(actual.get(name), want, name);
console.log(`Matched ${expected.size} pinned Go clone projections, ownership, and failures.`);
