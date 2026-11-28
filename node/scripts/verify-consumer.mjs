import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { verifyPackedConsumer } from 'ferramenta-native';
import config from '../native-npm.config.mjs';
import { packageTala, talaSourceUrl } from './write-notices.mjs';

// Compile the same public API examples against the installed tarball, not the checkout's types.
const fixture = new URL('../ferrigura/test/types.mts', import.meta.url);
const compiler = fileURLToPath(import.meta.resolve('typescript/bin/tsc'));
const archiveDirectory = process.argv[2];
const consumerConfig = {
  ...config,
  consumer: {
    ...config.consumer,
    async verify({ consumer, installed, run, sidecar }) {
      await verifyTala({ consumer, installed, run, sidecar });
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

async function verifyTala({ consumer, installed, run, sidecar }) {
  const notice = await readFile(join(installed, 'NOTICE.md'), 'utf8');
  const platform = join(consumer, 'node_modules', ...sidecar.manifest.name.split('/'));
  assert.equal(await readFile(join(platform, 'NOTICE.md'), 'utf8'), notice);
  assert.match(notice, /^## crates\/ferrigura-elk\/LICENSE$/m);
  assert.match(notice, /Eclipse Public License/);
  const attribution = '## crates/ferrigura-tala/NOTICE.md';
  if (packageTala) {
    assert(notice.includes(attribution) && notice.includes(talaSourceUrl()));
    assert.match(notice, /^## crates\/ferrigura-tala\/LICENSE$/m);
    assert.match(notice, /Mozilla Public License Version 2\.0/);
  } else {
    assert(!notice.includes(attribution));
  }
  run(process.execPath, [
    '--input-type=module',
    '-e',
    `import assert from 'node:assert/strict';
     import { render } from '@ferrigura/core';
     const diagram = 'flowchart LR; Retry --> Retry';
     assert.match(render(diagram, undefined, { layoutEngine: 'elk' }), /<svg/);
     const renderTala = () => render(diagram, undefined, { layoutEngine: 'tala' });
     ${packageTala ? 'assert.match(renderTala(), /<svg/);' : 'assert.throws(renderTala, /enable the experimental-tala feature/);'}`,
  ]);
}
