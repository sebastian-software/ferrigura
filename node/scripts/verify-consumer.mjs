import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { verifyPackedConsumer } from 'ferramenta-native';
import config from '../native-npm.config.mjs';
import {
  layoutSourceUrl,
  packageTala,
  readDependencyNotices,
  releaseNoticeRevision,
} from './write-notices.mjs';

// Compile the same public API examples against the installed tarball, not the checkout's types.
const fixture = new URL('../ferrigura/test/types.mts', import.meta.url);
// TypeScript exports only its package.json, not its bin scripts: find tsc through the manifest.
const typescriptManifest = import.meta.resolve('typescript/package.json');
const { bin: typescriptBin } = JSON.parse(await readFile(new URL(typescriptManifest), 'utf8'));
const compiler = fileURLToPath(new URL(typescriptBin.tsc, typescriptManifest));
const archiveDirectory = process.argv[2];
const consumerConfig = {
  ...config,
  consumer: {
    ...config.consumer,
    async verify({ consumer, installed, run, sidecar }) {
      await verifyNotices({ consumer, installed, sidecar });
      const source = await readFile(fixture, 'utf8');
      const localImport = "from '../index.mjs'";
      assert(source.includes(localImport), 'The TypeScript fixture must import the local entry');
      const installedFixture = join(consumer, 'types.mts');
      const catalogImport = "from '../font-catalog.mjs'";
      assert(
        source.includes(catalogImport),
        'The TypeScript fixture must import the catalog entry'
      );
      await writeFile(
        installedFixture,
        source
          .replace(localImport, "from '@ferrigura/core'")
          .replace(catalogImport, "from '@ferrigura/core/font-catalog'")
      );
      run(process.execPath, [
        '--input-type=module',
        '-e',
        "const m = await import('@ferrigura/core/font-catalog'); if (typeof m.resolveCatalogFonts !== 'function') throw Error('missing catalog export')",
      ]);
      run(process.execPath, [
        compiler,
        '--noEmit',
        '--strict',
        '--module',
        'NodeNext',
        '--moduleResolution',
        'NodeNext',
        '--target',
        'ES2022',
        installedFixture,
      ]);
      console.log('Packed consumer TypeScript examples passed');
    },
  },
};
await verifyPackedConsumer(consumerConfig, undefined, { archiveDirectory });

async function verifyNotices({ consumer, installed, sidecar }) {
  const notice = await readFile(join(installed, 'NOTICE.md'), 'utf8');
  const platform = join(consumer, 'node_modules', ...sidecar.manifest.name.split('/'));
  assert.equal(await readFile(join(platform, 'NOTICE.md'), 'utf8'), notice);
  assert(notice.endsWith(await readDependencyNotices()), 'Missing dependency notices');
  assert.match(notice, /^## crates\/ferrigura-elk\/LICENSE$/m);
  assert.match(notice, /Eclipse Public License/);
  const revision = packageTala
    ? (process.env.FERRIGURA_EXPECTED_SOURCE_SHA ?? releaseNoticeRevision())
    : undefined;
  assert(notice.includes(`[Corresponding ELK Rust source](${layoutSourceUrl('elk', revision)})`));
  const attribution = '## crates/ferrigura-tala/NOTICE.md';
  if (packageTala) {
    assert(notice.includes(attribution));
    const source = layoutSourceUrl('tala', revision);
    assert(
      notice.split('\n').includes(`[Corresponding Rust source](${source})`),
      'The package notice must point to the exact build source'
    );
    assert.match(notice, /^## crates\/ferrigura-tala\/LICENSE$/m);
    assert.match(notice, /Mozilla Public License Version 2\.0/);
  } else {
    assert(!notice.includes(attribution));
  }
}
