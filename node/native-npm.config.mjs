import { NATIVE_TARGETS } from 'ferramenta-native/targets';
import { globSync } from 'node:fs';
import path from 'node:path';
import { talaSmoke, verifyReleaseNotices } from './scripts/verify-release-notices.mjs';
const root = import.meta.dirname;
export default {
  name: 'ferrigura',
  packageDir: path.join(root, 'ferrigura'),
  platformDir: path.join(root, 'platforms'),
  packagePattern: '@ferrigura/{target}',
  binaryPattern: 'ferrigura.node',
  runtimeFile: 'native-runtime.mjs',
  repositoryPlatformDir: 'node/platforms',
  licenses: ['LICENSE', 'NOTICE.md'],
  workspaceProtocol: true,
  pack: {
    required: [
      'index.mjs',
      'index.d.mts',
      'native-runtime.mjs',
      'default-fonts.mjs',
      'native.d.ts',
    ],
    // The facade includes the full native dependency and layout engine notices.
    maxUnpackedSize: 250_000,
    // Each platform package, a few megabytes above its addon under the release profile and below
    // the 0.4.0 packages, built without LTO and unstripped (docs/decisions/0016-npm-packages-via-napi.md).
    // A Windows DLL keeps its symbols in a separate PDB, so stripping does not shrink it, and x86-64
    // code is larger than arm64: win32-x64 is 17.5 MB (0.4.0: 23.8 MB), linux-x64 about 16 MB and
    // darwin-arm64 about 13 MB (0.4.0: 19.8 MB).
    platformMaxUnpackedSize: { default: 18_000_000, 'win32-x64-msvc': 22_000_000 },
  },
  consumer: {
    smoke: talaSmoke,
  },
  release: {
    repository: 'https://github.com/sebastian-software/ferrigura',
    tagPrefix: 'v',
    verifyPublic: verifyReleaseNotices,
    ci: {
      requiredJobs: ['lint', 'test', 'rust', 'minimum-rust', 'snapshots', 'browser-fonts'],
      platformJobs: NATIVE_TARGETS.map(({ id }) => ({
        pattern: `^native-npm \\(.*${id}`,
        label: `native-npm ${id}`,
      })),
    },
    cargoFiles: ['Cargo.toml', ...globSync('crates/*/Cargo.toml', { cwd: path.dirname(root) })],
  },
};
