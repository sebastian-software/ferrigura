// The addon in Node.js. The test builds the library, then loads it with `process.dlopen`, which is how
// Node loads a `.node` file.
//
// Run from the repository root: `node --test crates/ferrigura-node/test/render.test.mjs`.
// Set FERRIGURA_TEST_TALA=1 to exercise the TALA build.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../../', import.meta.url));
process.env.FERRIGURA_FONT_DIR ??= join(
  root,
  'crates/ferrigura-text/tests/fixtures/defaults/fonts'
);
const tala = process.env.FERRIGURA_TEST_TALA === '1';
const { target_directory: target, build_directory: buildDir = target } = JSON.parse(
  execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1'], {
    cwd: root,
    encoding: 'utf8',
  })
);
// Keep the instrumented addon out of the ordinary build output while reusing compiled dependencies.
const addonTarget = join(target, tala ? 'node-test-tala' : 'node-test');
const build = ['rustc', '--locked', '-q', '-p', 'ferrigura-node', '--target-dir', addonTarget];
if (tala) build.push('--features', 'tala');
build.push('--', '--cfg', 'ferrigura_node_test_panics');
execFileSync('cargo', build, {
  cwd: root,
  env: { ...process.env, CARGO_BUILD_BUILD_DIR: buildDir },
  stdio: 'inherit',
});

const library =
  {
    darwin: 'libferrigura_node.dylib',
    win32: 'ferrigura_node.dll',
  }[process.platform] ?? 'libferrigura_node.so';
const addonPath = join(addonTarget, 'debug', library);
const addon = { exports: {} };
process.dlopen(addon, addonPath);
const { ensureDefaultFonts, render, Renderer } = addon.exports;

const PIE = 'pie title Pets\n  "Dogs" : 386\n  "Cats" : 85\n';

void test('native entry points throw JavaScript errors for Rust panics and remain usable', () => {
  const renderer = new Renderer();
  const trigger = 'ferrigura test panic';
  const isPanic = (error) => error instanceof Error && error.message === trigger;
  assert.throws(() => ensureDefaultFonts(Buffer.from(trigger)), isPanic);
  assert.throws(() => render(trigger), isPanic);
  assert.throws(() => new Renderer(trigger), isPanic);
  assert.throws(() => renderer.render(trigger), isPanic);
  assert.equal(ensureDefaultFonts(), null);
  const svg = render(PIE);
  assert.match(svg, /^<svg /);
  assert.equal(new Renderer().render(PIE), svg);
  assert.equal(renderer.render(PIE), svg);
});

void test('TALA selection follows the addon build feature', () => {
  const flow = 'flowchart TB\n A[Worker] -->|retry| A\n';
  const options = { id: 'example', layoutEngine: 'tala' };
  if (!tala) {
    assert.throws(() => render(flow, undefined, options), /enable the tala Cargo feature/);
    return;
  }

  const svg = render(flow, undefined, options);
  assert.match(svg, /^<svg /);
  assert.match(svg, />retry<\/tspan>/);
  assert.equal(new Renderer().render(flow, options), svg);
  assert.notEqual(render(flow, undefined, { ...options, layoutEngine: 'elk' }), svg);
});

void test('a document that names TALA follows the addon build feature', () => {
  const flow = '---\nconfig:\n  layout: tala\n---\nflowchart TB\n A[Worker] -->|retry| A\n';
  const renderer = new Renderer();
  const options = { id: 'document' };
  const elk = renderer.render(flow, { ...options, layoutEngine: 'elk' });
  if (!tala) {
    assert.equal(renderer.render(flow, options), elk);
    return;
  }
  const svg = renderer.render(flow, options);
  assert.equal(svg, renderer.render(flow, { ...options, layoutEngine: 'tala' }));
  assert.notEqual(svg, elk);
});

void test('a document that names TALA falls back to ELK when TALA declines', () => {
  // More nodes than TALA lays out: 10,001 ids of three letters stay within `maxTextSize`.
  const letters = 'abcdefghijklmnopqrstuvwxyz';
  const ids = [...letters]
    .flatMap((a) => [...letters].flatMap((b) => [...letters].map((c) => a + b + c)))
    .filter((id) => id !== 'end')
    .slice(0, 10_001);
  const body = `flowchart TB\n${ids.join('\n')}\n`;
  const named = (layout) => `---\nconfig:\n  layout: ${layout}\n---\n${body}`;
  const renderer = new Renderer();
  const options = { id: 'document' };
  assert.equal(renderer.render(named('tala'), options), renderer.render(named('elk'), options));
  if (tala) {
    assert.throws(
      () => renderer.render(named('tala'), { ...options, layoutEngine: 'tala' }),
      /TALA input exceeds its work limit/
    );
  }
});

void test('automatic layout respects build features', () => {
  const flow = readFileSync(join(root, 'tools/tala-pilot/fixtures/delivery-cycle.mmd'), 'utf8');
  const renderer = new Renderer();
  const options = { id: 'cycle' };
  const layoutEngine = tala ? 'tala' : 'elk';
  assert.equal(renderer.render(flow, options), renderer.render(flow, { ...options, layoutEngine }));
});

void test('renders a pie to an SVG document with a derived id', () => {
  const svg = render(PIE);
  assert.match(svg, /^<svg /);
  assert.match(svg, /<\/svg>$/);
  assert.match(svg, /id="ferrigura-[\da-f]{16}"/);
});

void test('the same input gives the same SVG', () => {
  assert.equal(render(PIE), render(PIE));
});

void test('the id option names the diagram and scopes its styles', () => {
  const svg = render(PIE, undefined, { id: 'pie-one' });
  assert.match(svg, /id="pie-one"/);
  assert.match(svg, /#pie-one \.pieCircle/);
});

void test('the auto color scheme writes light-dark() values', () => {
  const svg = render(PIE, undefined, { id: 'pie-one', colorScheme: 'auto' });
  assert.match(svg, /svg:root{color-scheme:light dark;}#pie-one{[^}]*light-dark\(/);
  assert.doesNotMatch(svg, /prefers-color-scheme/);
});

void test('the configuration applies its theme variables', () => {
  const svg = render(PIE, { themeVariables: { pie1: '#00ff00' } }, { colorScheme: 'light' });
  assert.match(svg, /--pie1: #00ff00;/);
});

void test('a color scheme that is not known is refused', () => {
  assert.throws(() => render(PIE, undefined, { colorScheme: 'blue' }), /unknown color scheme blue/);
});

void test('text that is not a diagram throws', () => {
  assert.throws(() => render('not a diagram\n'), /no diagram type detected/);
});

void test('a type ferrigura does not draw throws an error that names it and the drawn types', () => {
  assert.throws(
    () => render('sankey-beta\n  a,b,8\n'),
    new Error(
      'ferrigura does not draw sankey diagrams; it draws flowchart, state, class, ER, mindmap, ' +
        'sequence, gantt, JSON, YAML, XY chart, pie and quadrant chart diagrams'
    )
  );
  assert.throws(() => new Renderer().render('gitGraph\n  commit\n'), /does not draw Git graph/);
});

const DIRECTED = '%%{init: {"theme": "forest"}}%%\n' + PIE;

void test('a renderer gives the SVG of render with its configuration', () => {
  const config = { themeVariables: { pie1: '#00ff00' } };
  const renderer = new Renderer(config);
  assert.equal(
    renderer.render(PIE, { colorScheme: 'auto' }),
    render(PIE, config, { colorScheme: 'auto' })
  );
  assert.equal(renderer.render(PIE), render(PIE, config));
});

void test('a renderer without a configuration gives the defaults', () => {
  assert.equal(new Renderer().render(PIE), render(PIE, {}));
});

void test('a renderer serves many renders, and directives merge on top of its configuration', () => {
  const renderer = new Renderer({ themeVariables: { pie1: '#00ff00' } });
  const first = renderer.render(DIRECTED);
  assert.equal(renderer.render(PIE), render(PIE, { themeVariables: { pie1: '#00ff00' } }));
  assert.equal(first, renderer.render(DIRECTED));
  assert.equal(first, render(DIRECTED, { themeVariables: { pie1: '#00ff00' } }));
});

void test('a renderer refuses a color scheme that is not known, and text that is not a diagram', () => {
  const renderer = new Renderer();
  assert.throws(() => renderer.render(PIE, { colorScheme: 'blue' }), /unknown color scheme blue/);
  assert.throws(() => renderer.render('not a diagram\n'), /no diagram type detected/);
});

void test('sequence participants use ferrigura geometry', () => {
  const renderer = new Renderer();
  const sequence = 'sequenceDiagram\n participant App\n participant API\n App->>API: Request\n';
  const drawn = renderer.render(sequence);
  assert.match(drawn, /height="56" name="App"/);
});

const FONT_DATA = readFileSync(
  join(
    root,
    'crates/ferrigura-text/tests/fixtures/defaults/fonts/AtkinsonHyperlegibleMono-Regular.ttf'
  )
);
const FONT_TEXT = 'flowchart LR\n A[Wide WWW narrow iii]\n';
void test('an offline cache miss is deferred until a render needs defaults', (t) => {
  // Start without any process-wide default faces registered by previous tests.
  const cache = mkdtempSync(join(tmpdir(), 'ferrigura-offline-'));
  t.after(() => rmSync(cache, { recursive: true, force: true }));
  const env = { ...process.env, FERRIGURA_FONT_CACHE: cache, FERRIGURA_OFFLINE: '1' };
  delete env.FERRIGURA_FONT_DIR;
  const exercise = () => {
    const assert = require('node:assert/strict');
    const addon = { exports: {} };
    process.dlopen(addon, process.argv[1]);
    const { Renderer, render } = addon.exports;
    const text = 'flowchart LR\n A[Hello]';
    for (const fonts of [undefined, {}, { fonts: [] }]) {
      const renderer = new Renderer(undefined, fonts);
      assert.throws(
        () => renderer.render(text, { noEmbedFonts: true }),
        /default fonts unavailable/i
      );
      assert.throws(() => render(text, undefined, undefined, fonts), /default fonts unavailable/i);
    }
    const data = require('node:fs').readFileSync(process.argv[2]);
    const supplied = { fonts: [{ family: 'Fixture', data }] };
    assert.match(new Renderer(undefined, supplied).render(text), /data:font\//);
    assert.match(render(text, undefined, undefined, supplied), /data:font\//);
  };
  execFileSync(
    process.execPath,
    [
      '-e',
      `(${exercise})()`,
      addonPath,
      join(
        root,
        'crates/ferrigura-text/tests/fixtures/defaults/fonts/LexicaUltralegible-Regular.ttf'
      ),
    ],
    { env }
  );
});

void test('noEmbedFonts keeps measured geometry and applies to one render', () => {
  const renderer = new Renderer();
  const embedded = renderer.render(FONT_TEXT);
  const external = renderer.render(FONT_TEXT, { noEmbedFonts: true });
  assert.match(embedded, /data:font\//);
  assert.doesNotMatch(external, /@font-face|data:font\//);
  assert.match(external, />Wide<\/tspan>/);
  assert.equal(external.match(/viewBox="[^"]+"/)[0], embedded.match(/viewBox="[^"]+"/)[0]);
  assert.equal(render(FONT_TEXT, undefined, { noEmbedFonts: true }), external);
  assert.equal(renderer.render(FONT_TEXT), embedded);
  assert.equal(render(FONT_TEXT, undefined, { noEmbedFonts: false }), embedded);
});

void test('host byte arrays register owned faces and default to weight 400 normal', () => {
  const bytes = new Uint8Array(FONT_DATA);
  const fonts = { fonts: [{ family: 'Project Mono', data: bytes }] };
  const renderer = new Renderer(undefined, fonts);
  const custom = renderer.render(FONT_TEXT, { id: 'fonts' });
  assert.notEqual(custom, render(FONT_TEXT, undefined, { id: 'fonts' }));
  assert.notEqual(
    custom.match(/viewBox="([^"]+)"/)[1],
    render(FONT_TEXT, undefined, { id: 'fonts' }).match(/viewBox="([^"]+)"/)[1]
  );
  assert.notEqual(
    custom.match(/data:font\/[^;]+;base64,([^"')]+)/)[1],
    render(FONT_TEXT, undefined, { id: 'fonts' }).match(/data:font\/[^;]+;base64,([^"')]+)/)[1]
  );
  assert.match(custom, /data:font\//);
  assert.equal(custom, render(FONT_TEXT, undefined, { id: 'fonts' }, fonts));
  assert.equal(
    custom,
    render(
      FONT_TEXT,
      undefined,
      { id: 'fonts' },
      { fonts: [{ family: 'Project Mono', data: FONT_DATA, weight: 400, style: 'normal' }] }
    )
  );
  bytes.fill(0);
  assert.equal(custom, renderer.render(FONT_TEXT, { id: 'fonts' }));
  assert.match(
    new Renderer(undefined, {
      fonts: [{ family: 'Numeric Weight', data: FONT_DATA, weight: 600, style: 'italic' }],
    }).render(FONT_TEXT),
    /data:font\//
  );
});
void test('registered OpenType faces embed subsets on repeated renders', () => {
  for (const file of ['SourceCodePro-Regular.otf', 'FerriguraCff2Fixture-Regular.otf']) {
    const data = readFileSync(join(root, 'crates/ferrigura-text/tests/fixtures', file));
    const fonts = { fonts: [{ family: 'OpenType', data }] };
    const text = 'flowchart LR\n  A[Hello] --> B[World]';
    const svg = render(text, undefined, undefined, fonts);
    const encoded = svg.match(/data:font\/otf;base64,([^)]*)/)?.[1];
    assert.ok(encoded, file);
    const subset = Buffer.from(encoded, 'base64');
    assert.equal(subset.toString('ascii', 0, 4), 'OTTO');
    assert.ok(subset.length < data.length, file);
    assert.equal(render(text, undefined, undefined, fonts), svg);
  }
});

void test('font registration errors are eager and numeric metadata stays bounded', () => {
  assert.throws(
    () => new Renderer(undefined, { fonts: [{ family: 'Broken', data: Buffer.from('invalid') }] }),
    /font/i
  );
  for (const weight of [1, 600, 1000]) {
    assert.doesNotThrow(
      () => new Renderer(undefined, { fonts: [{ family: 'Weight', data: FONT_DATA, weight }] })
    );
  }
  for (const weight of [0, 1001, 2.5, NaN, Infinity]) {
    assert.throws(
      () => new Renderer(undefined, { fonts: [{ family: 'Weight', data: FONT_DATA, weight }] }),
      /font weight/
    );
  }
  assert.throws(
    () =>
      render(FONT_TEXT, undefined, undefined, {
        fonts: [{ family: 'Style', data: FONT_DATA, style: 'oblique' }],
      }),
    /font style/
  );
});

void test('inferred font families may contain CSS list punctuation', () => {
  for (const family of ['A, B', 'A"B', "A'B", 'A\\B', ' A ']) {
    const fonts = { fonts: [{ family, data: FONT_DATA }] };
    const svg = render(FONT_TEXT, undefined, undefined, fonts);
    assert.match(svg, /data:font\//);
    assert.equal(new Renderer(undefined, fonts).render(FONT_TEXT), svg);
  }
});

void test('a missing maximum profile fails at registration', () => {
  const missingMaxp = Buffer.from(FONT_DATA);
  const tableCount = missingMaxp.readUInt16BE(4);
  const records = Array.from({ length: tableCount }, (_, index) => 12 + index * 16);
  const maxp = records.find(
    (offset) => missingMaxp.toString('ascii', offset, offset + 4) === 'maxp'
  );
  assert.notEqual(maxp, undefined);
  missingMaxp.write('maxq', maxp, 4, 'ascii');

  const fonts = { fonts: [{ family: 'Missing Maxp', data: missingMaxp }] };
  assert.throws(() => new Renderer(undefined, fonts), /font data does not parse/);
  assert.throws(() => render(FONT_TEXT, undefined, undefined, fonts), /font data does not parse/);
});

void test('host font options without faces use the default fonts', () => {
  const text = 'pie\n"Defaults" : 1\n';
  const baseline = render(text);
  for (const fonts of [
    {},
    { fonts: [] },
    { fallbacks: [] },
    { fallbacks: ['Unregistered'] },
    { fonts: [], fallbacks: ['Unregistered'] },
  ]) {
    assert.equal(render(text, undefined, undefined, fonts), baseline);
    assert.equal(new Renderer(undefined, fonts).render(text), baseline);
  }
});

void test('fixed Gantt clock agrees with the CLI', () => {
  const text = 'gantt\n dateFormat HH:mm\n section Work\n Task :a, 00:00, 30d\n';
  const now = 1705276800000;
  execFileSync('cargo', ['build', '-q', '-p', 'ferrigura-cli'], { cwd: root, stdio: 'inherit' });
  const cli = execFileSync(join(target, 'debug', 'ferrigura'), ['--now', String(now)], {
    input: text,
    encoding: 'utf8',
  });
  assert.equal(cli, `${render(text, {}, { now })}\n`);
  assert.equal(new Renderer().render(text, { now }), render(text, {}, { now }));
});

void test('non-object, cyclic, and reentrant config objects fail safely', () => {
  for (const invalid of [123, true, 'dark', []]) {
    assert.throws(() => render(PIE, invalid), /object/);
    assert.throws(() => new Renderer(invalid), /object/);
  }
  const cyclic = {};
  cyclic.self = cyclic;
  assert.throws(() => render(PIE, cyclic));
  assert.throws(() => new Renderer(cyclic));

  // A getter on `config` runs before `fonts` Uint8Array slices are acquired, so detaching the
  // buffer cannot invalidate a live Rust slice.
  const copy = new Uint8Array(FONT_DATA);
  const reentrant = {
    get theme() {
      structuredClone(copy.buffer, { transfer: [copy.buffer] });
      return 'default';
    },
  };
  assert.throws(() =>
    render(FONT_TEXT, reentrant, undefined, {
      fonts: [{ family: 'Detached', data: copy }],
    })
  );
});
