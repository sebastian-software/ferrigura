import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

// The installed consumer runs in a temporary directory outside the checkout.
const fonts = fileURLToPath(
  new URL('../../crates/ferrigura-text/tests/fixtures/defaults/fonts/', import.meta.url)
);

// Run from a clean installation: the package notice is also the contract for
// which optional engine the installed addon can select.
export const talaSmoke = `
  import assert from 'node:assert/strict';
  import { readFileSync, writeSync } from 'node:fs';
  import { render, Renderer } from '@ferrigura/core';
  import manifest from '@ferrigura/core/package.json' with { type: 'json' };

  writeSync(2, 'Loaded the packaged native addon.\\n');
  process.env.FERRIGURA_FONT_DIR ??= ${JSON.stringify(fonts)};
  process.env.FERRIGURA_OFFLINE = '1';
  const example = 'flowchart TD; A-->B';
  const renderer = new Renderer();
  assert(manifest.version);
  for (const svg of [render(example), renderer.render(example), renderer.render(example)]) {
    assert.match(svg, /<svg/);
    assert(svg.includes('data:font/'));
  }
  const external = renderer.render(example, { noEmbedFonts: true });
  assert.match(external, /<svg/);
  assert(!external.includes('data:font/') && !external.includes('@font-face'));

  const manifestUrl = import.meta.resolve('@ferrigura/core/package.json');
  const notice = readFileSync(new URL('NOTICE.md', manifestUrl), 'utf8');
  const includesTala = notice.includes('## crates/ferrigura-tala/NOTICE.md');
  if (process.env.FERRIGURA_PACKAGE_TALA !== undefined) {
    assert.equal(includesTala, process.env.FERRIGURA_PACKAGE_TALA === '1');
  }
  assert(notice.includes('## crates/ferrigura-elk/LICENSE'));
  assert(notice.includes('## Third-party Cargo dependencies'));
  const diagram = 'flowchart TB\\n  Queue[Retry queue] -->|retry job| Queue\\n';
  const renderTala = () => render(diagram, { htmlLabels: false }, { layoutEngine: 'tala' });
  if (includesTala) {
    assert(notice.includes('## crates/ferrigura-tala/LICENSE'));
    assert(notice.includes('## crates/ferrigura-tala/LICENSE-GO'));
    assert(notice.includes('## crates/ferrigura-tala/LICENSE-CSSCOLORPARSER'));
    writeSync(2, 'Rendering the packaged TALA self-loop.\\n');
    const svg = renderTala();
    writeSync(2, 'Rendered the packaged TALA self-loop.\\n');
    assert.match(svg, /<svg/);
    assert(svg.includes('>retry</tspan>') && svg.includes('job</tspan>'));
  } else {
    assert.throws(renderTala, /enable the tala Cargo feature/);
  }
`;

export async function verifyReleaseNotices({ name, version }, { directory, installed, run }) {
  assert.equal(name, '@ferrigura/core');
  const expected = await readFile(new URL('../ferrigura/NOTICE.md', import.meta.url), 'utf8');
  assert.equal(await readFile(join(installed, 'NOTICE.md'), 'utf8'), expected);
  const manifest = JSON.parse(await readFile(join(installed, 'package.json'), 'utf8'));
  const source = JSON.parse(await readFile(new URL('../ferrigura/package.json', import.meta.url)));
  assert.equal(manifest.license, source.license);
  for (const [sidecar, release] of Object.entries(manifest.optionalDependencies)) {
    assert.equal(release, version);
    const report = JSON.parse(
      run('npm', ['pack', '--ignore-scripts', '--json', `${sidecar}@${version}`]).stdout
    );
    const downloaded = Array.isArray(report) ? report : Object.values(report);
    assert.equal(downloaded.length, 1);
    const [{ name, version: packedVersion, filename }] = downloaded;
    assert.equal(name, sidecar);
    assert.equal(packedVersion, version);
    const archive = join(directory, filename);
    const notice = run('tar', ['-xOf', archive, 'package/NOTICE.md']).stdout;
    assert.equal(notice, expected, `${sidecar} must carry the exact release notice`);
    const metadata = JSON.parse(run('tar', ['-xOf', archive, 'package/package.json']).stdout);
    assert.equal(metadata.license, manifest.license);
  }
}
