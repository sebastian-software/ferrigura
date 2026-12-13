import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { load } from 'js-yaml';

function workflow(name) {
  return load(
    readFileSync(new URL(`../../.github/workflows/${name}.yml`, import.meta.url), 'utf8')
  );
}

test('every registry writer and the installed crate check use the verified commit', () => {
  const { jobs } = workflow('publish');
  for (const name of ['publish-crates', 'verify-tala-crates', 'build-npm', 'publish-npm']) {
    const job = jobs[name];
    assert([job.needs].flat().includes('npm-release-source'), name);
    const checkout = job.steps.find((step) => step.uses?.startsWith('actions/checkout@'));
    assert.equal(checkout.with.ref, '${{ needs.npm-release-source.outputs.sha }}', name);
  }
  assert.match(jobs['publish-crates'].if, /needs\.npm-release-source\.result == 'success'/);
});

test('each CI job has a time limit', () => {
  for (const [name, job] of Object.entries(workflow('ci').jobs)) {
    assert(job['timeout-minutes'] > 0, name);
  }
});

test('release runs queue without overlapping or canceling one another', () => {
  const { concurrency } = workflow('publish');
  assert.equal(concurrency.group, 'publish-${{ github.repository }}');
  assert.equal(concurrency.queue, 'max');
  assert.notEqual(concurrency['cancel-in-progress'], true);
});

test('both registries require a protected release tag', () => {
  const { jobs } = workflow('publish');
  const dispatch = jobs['release-please'].steps.at(-1);
  assert.match(dispatch.if, /releases_created == 'true'/);
  assert.equal(dispatch.env.RELEASE_TAG, '${{ steps.release.outputs.tag_name }}');
  assert.match(dispatch.run, /--ref "\$RELEASE_TAG" -f tag="\$RELEASE_TAG"/);
  const source = jobs['npm-release-source'];
  assert.match(source.if, /github.event_name == 'workflow_dispatch'/);
  assert.match(source.if, /startsWith\(github.ref, 'refs\/tags\/v'\)/);
  assert.equal(source.needs, undefined);
  for (const name of ['publish-crates', 'publish-npm']) {
    assert.equal(jobs[name].environment, 'npm-release', name);
  }
});
