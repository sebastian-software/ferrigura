import assert from 'node:assert/strict';
import { assertSource } from 'ferramenta-native/artifacts';
import {
  createReleaseSourceGate,
  githubApi,
  requireSuccessfulCi,
} from 'ferramenta-native/release-source';
import config from '../native-npm.config.mjs';

// Use the same checks as ferramenta-native source verify, with room for queued macOS runners.
const { GITHUB_REPOSITORY, GITHUB_WORKSPACE, RELEASE_SHA, RELEASE_VERSION } = process.env;
assert.equal(GITHUB_REPOSITORY, config.release.repository.replace('https://github.com/', ''));
assert(RELEASE_VERSION, 'The release must have a version');
assertSource(GITHUB_WORKSPACE, RELEASE_SHA);
await createReleaseSourceGate(config).checkManifestVersions(
  GITHUB_WORKSPACE,
  RELEASE_VERSION,
  RELEASE_SHA
);
await requireSuccessfulCi(
  (endpoint) => githubApi(GITHUB_REPOSITORY, endpoint),
  RELEASE_SHA,
  config.release.ci,
  { timeoutMs: 180 * 60_000, pollMs: 45_000 }
);
