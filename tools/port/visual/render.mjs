import { execFileSync } from 'node:child_process';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const input = process.argv.slice(2);
const isBase = input[0] === '--base';
const [binary, directory, ...extra] = isBase ? input.slice(2) : input;
if (!binary || !directory || extra.length) {
  throw new Error(
    'Usage: node visual/render.mjs [--base <checkout>] <ferrigura binary> <new directory>'
  );
}

const root = fileURLToPath(new URL('../../../', import.meta.url));
const read = (file) => readFile(join(root, file), 'utf8');
const cases = new Map();
function add(id, source, engine) {
  if (!/^[a-z0-9][a-z0-9-]*$/.test(id) || cases.has(id) || !source.trim()) {
    throw new Error(`Invalid or duplicate visual case: ${id}`);
  }
  cases.set(id, { source, engine });
}

// Both executables see the same inputs, including the current gallery's Mermaid text.
const gallery = JSON.parse(await read('homepage/app/data/diagram-samples.json'));
for (const { id, source } of gallery.samples) add(`gallery-${id}`, source);
for (const { id, source } of gallery.hierarchy.samples) add(`hierarchy-${id}`, source);
const files = await readFile(new URL('corpus.txt', import.meta.url), 'utf8');
for (const file of files.trim().split(/\r?\n/)) {
  if (!/^[\w/-]+\.mmd$/.test(file)) throw new Error(`Invalid fixture path: ${file}`);
  const id = file.slice(0, -4).replaceAll('/', '-').replaceAll('_', '-').toLowerCase();
  // These e2e fixtures encode angle brackets for Mermaid's HTML viewer.
  const source = await read(`e2e/diagrams/${file}`);
  if (/&(?!(lt|gt);)(?:#\d+|#x[\da-f]+|[a-z]+);/i.test(source)) {
    throw new Error(`Unsupported character reference in ${file}`);
  }
  add(id, source.replaceAll('&lt;', '<').replaceAll('&gt;', '>'));
}

for (const id of [
  'delivery-cycle',
  'library-architecture',
  'publishing-flow',
  'observatory-services',
  'workshop-edges',
  'native-loop',
  'native-boundary',
  'native-parallel',
  'service-mesh',
]) {
  const source = await read(`tools/tala-pilot/fixtures/${id}.mmd`);
  for (const engine of ['elk', 'tala']) add(`${engine}-${id}`, source, engine);
}

await mkdir(directory);
const env = {
  ...process.env,
  FERRIGURA_OFFLINE: '1',
  FERRIGURA_FONT_DIR: join(
    isBase ? resolve(input[1]) : root,
    'crates/ferrigura-text/tests/fixtures/defaults/fonts'
  ),
};
// The base does not draw a diagram type that the change adds: its case starts from nothing.
const NOTHING = '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>';
const added = new Set();
for (const [id, { source, engine }] of cases) {
  for (const scheme of ['light', 'dark']) {
    const name = `${id}-${scheme}`;
    const args = ['--scheme', scheme, '--id', 'visual', '--now', '1791000000000'];
    if (engine) args.push('--layout-engine', engine);
    try {
      const svg = execFileSync(resolve(binary), args, {
        input: source,
        env,
        maxBuffer: 16 * 1024 * 1024,
        timeout: 60_000,
      });
      await writeFile(join(directory, name + '.svg'), svg);
    } catch (error) {
      if (!isBase || !/^ferrigura: ferrigura does not draw [^\n]+\n?$/.test(error.stderr)) {
        throw new Error(`Cannot render ${name}`, { cause: error });
      }
      added.add(id);
      await writeFile(join(directory, name + '.svg'), NOTHING);
    }
  }
}
console.log(`Rendered ${2 * (cases.size - added.size)} SVGs in ${directory}`);
if (added.size) console.log(`The base does not draw the type of ${[...added].join(', ')}`);
