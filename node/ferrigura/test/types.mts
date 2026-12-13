import {
  render,
  Renderer,
  type Animation,
  type Config,
  type FontFace,
  type FontOptions,
  type FontSource,
  type RenderOptions,
} from '../index.mjs';
import {
  resolveCatalogFonts,
  type CatalogFamily,
  type CatalogFontOptions,
  type FontCatalog,
} from '../font-catalog.mjs';

const config: Config = { theme: 'redux-color', themeVariables: { primaryColor: '#336699' } };
const animation: Animation = { speed: 1.5, order: 'flow' };
const source: FontSource = { family: 'Project Sans', url: 'https://example.org/sans.woff2' };
const options: RenderOptions = {
  now: 1704067200000,
  id: 'example',
  colorScheme: 'auto',
  compat: true,
  noEmbedFonts: true,
  fontSources: [source],
};
const svg: string = new Renderer(config).render('pie\n"A" : 1', options);
const other: string = render('pie\n"B" : 2', config, options);
void [svg, other];
render('flowchart LR\n A --> B', {}, { animation: {} });
render('flowchart LR\n A --> B', {}, { animation });
new Renderer().render('flowchart LR\n A', { layoutEngine: 'elk' });
render('flowchart LR\n A', {}, { layoutEngine: 'tala' });
// @ts-expect-error Unsupported layout engine names must be rejected statically.
render('flowchart LR\n A', {}, { layoutEngine: 'dagre' });
// @ts-expect-error Unsupported animation orders must be rejected statically.
render('flowchart LR\n A --> B', {}, { animation: { order: 'typo' } });
// @ts-expect-error Unsupported color schemes must be rejected statically.
render('pie', {}, { colorScheme: 'wrong' });
// @ts-expect-error The removed flowchart-only option must not reappear.
render('flowchart TD\n A --> B', {}, { flowchartMode: 'mermaid' });

// @ts-expect-error Compatibility is a boolean render option.
render('sequenceDiagram', {}, { compat: 'true' });
// @ts-expect-error Font embedding is a boolean render option.
render('sequenceDiagram', {}, { noEmbedFonts: 'true' });
// @ts-expect-error A font source requires a URL.
render('sequenceDiagram', {}, { noEmbedFonts: true, fontSources: [{ family: 'Missing' }] });

const face: FontFace = {
  family: 'Project Sans',
  data: new Uint8Array(),
  weight: 600,
  style: 'italic',
};
const fonts: FontOptions = {
  fonts: [face],
  fallbacks: ['Symbols'],
};
new Renderer({}, fonts);
render('flowchart LR\n A --> B', {}, {}, fonts);
new Renderer({}, { fonts: [{ family: 'Project Sans', path: '/explicit/font.ttf' }] });
// @ts-expect-error A face must select exactly one source.
new Renderer({}, { fonts: [{ family: 'Missing' }] });
// @ts-expect-error Bytes and paths cannot be supplied together.
new Renderer({}, { fonts: [{ family: 'Ambiguous', data: new Uint8Array(), path: '/font.ttf' }] });
// @ts-expect-error Only normal and italic styles are supported.
new Renderer({}, { fonts: [{ family: 'Style', data: new Uint8Array(), style: 'oblique' }] });

const catalog: FontCatalog = {
  manifestUrl: 'https://x.test/catalog.json',
  manifestSha256: '0'.repeat(64),
  assetBase: 'https://x.test/',
};
const family: CatalogFamily = { family: 'Mono', alias: 'monospace' };
const catalogOptions: CatalogFontOptions = {
  families: ['Lexica Ultralegible', family],
  cacheDir: '/cache/fonts',
  fallbacks: ['monospace'],
  protectedDownloads: true,
};
const resolvedFonts: Promise<FontOptions> = resolveCatalogFonts(catalogOptions);
resolveCatalogFonts({ ...catalogOptions, protectedDownloads: false, catalog });
void resolvedFonts;
resolveCatalogFonts({
  families: ['X'],
  cacheDir: '/cache',
  // @ts-expect-error The immutable catalog override needs a SHA-256 pin.
  catalog: { manifestUrl: 'https://x.test/c.json', assetBase: 'https://x.test/' },
});

// @ts-expect-error Protected downloads are an explicit boolean option.
resolveCatalogFonts({ families: ['X'], cacheDir: '/cache', protectedDownloads: 'yes' });
