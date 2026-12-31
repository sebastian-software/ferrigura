/* eslint-disable security/detect-non-literal-fs-filename -- Source and output paths come from the repository-owned document manifest. */
import { mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { posix } from 'node:path';
import { format } from 'oxfmt';

import { foundrySources, paperSources } from './highlight-sources.mjs';
import { documents, pages } from './site-pages.mjs';

const repository = new URL('../../', import.meta.url);
const routes = new URL('../app/routes/', import.meta.url);
const data = new URL('../app/data/', import.meta.url);
const destinations = new Map(documents.map(({ source, path }) => [source, `/${path}/`]));
destinations.set('README.md', '/reference/overview/');
const repoUrl = 'https://github.com/sebastian-software/ferrigura';
await mkdir(data, { recursive: true });
// The generated pages are Markdown; the pages written by hand beside them stay.
for (const section of ['guide', 'reference', 'diagrams', 'architecture', 'comparisons']) {
  const directory = new URL(`${section}/`, routes);
  const files = await readdir(directory, { recursive: true }).catch(() => []);
  for (const file of files.filter((name) => name.endsWith('.md')))
    await rm(new URL(file, directory));
}

for (const document of documents) {
  const source = await readFile(new URL(document.source, repository), 'utf8');
  const body = source.startsWith('---\n') ? source.slice(source.indexOf('\n---\n') + 5) : source;
  const content = rewriteLinks(
    body
      .replace(/^# .+\n/, '')
      .replaceAll(
        /^```text(?=\n(?:---\n(?:config|title):|%%\{init:|flowchart |json\n|yaml\n))/gm,
        '```mermaid'
      )
      .replaceAll('```rust,no_run', '```rust'),
    document.source
  );
  const destination = new URL(`${document.path}.md`, routes);
  await mkdir(new URL('.', destination), { recursive: true });
  const heading = await format('frontmatter.yaml', `title: ${JSON.stringify(document.title)}\n`, {
    printWidth: 100,
    singleQuote: true,
  });
  if (heading.errors.length) throw new Error(`Cannot format ${document.source} front matter`);
  await writeFile(destination, `---\n${heading.code}---\n${content}`);
}

const cargo = await readFile(new URL('Cargo.toml', repository), 'utf8');
const version = /^version = "([^"]+)"/m.exec(cargo)?.[1];
if (!version) throw new Error('The package has no release version.');
const rustVersion = /^rust-version = "([^"]+)"/m.exec(cargo)?.[1];
if (!rustVersion) throw new Error('The workspace has no minimum Rust version.');
const npmManifest = JSON.parse(
  await readFile(new URL('node/ferrigura/package.json', repository), 'utf8')
);
const nodeVersion = /^>=\s*(\S+)$/.exec(npmManifest.engines?.node ?? '')?.[1];
if (!nodeVersion) throw new Error('The npm package has no minimum Node.js version.');
await writeData('site.json', { version, rustVersion, nodeVersion });
await writeData('coverage.json', await readCoverage());
await writeData('benchmark.json', await readBenchmark());
await writeData('source-code.json', await paperSources());
await writeData('source-code-foundry.json', await foundrySources());
const imageDirectory = new URL('../public/docs-images/', import.meta.url);
await rm(imageDirectory, { recursive: true, force: true });
await mkdir(imageDirectory, { recursive: true });
const imageSource = new URL('docs/images/', repository);
const images = await readdir(imageSource);
for (const file of images.filter((name) => name.endsWith('.svg')))
  await writeFile(new URL(file, imageDirectory), await readFile(new URL(file, imageSource)));
const noticeDirectory = new URL('../public/notices/', import.meta.url);
await mkdir(noticeDirectory, { recursive: true });
const fontRoot = new URL('crates/ferrigura-text/tests/fixtures/defaults/', repository);
const noticeFiles = [
  'NOTICE.md',
  'fonts/OFL-Lexica.txt',
  'fonts/OFL-AtkinsonMono.txt',
  'fonts/OFL-NotoSansMath.txt',
  'fonts/OFL-NotoSansSymbols2.txt',
  'fonts/LICENSE-TwemojiMozilla.md',
];
const notices = await Promise.all(
  noticeFiles.map(async (name) => `${name}\n\n${await readFile(new URL(name, fontRoot), 'utf8')}`)
);
await writeFile(new URL('diagram-fonts.txt', noticeDirectory), notices.join('\n\n'));
const labels = {
  guide: 'Guide',
  reference: 'Reference',
  diagrams: 'Diagrams',
  architecture: 'Architecture',
  comparisons: 'Comparisons',
  changelog: 'Changelog',
};
// Line icons from the family mark sprite, one per section in the section rail.
const icons = {
  guide: 'document',
  reference: 'package',
  diagrams: 'adapter',
  architecture: 'crate',
  comparisons: 'half',
  changelog: 'pen',
};
await writeData(
  'navigation.json',
  Object.entries(labels).map(([id, label]) => {
    const entries = pages
      .filter((page) => page.section === id)
      .map(({ path, title }) => ({ title, to: `/${path}/` }));
    return { id, label, icon: icons[id], to: entries[0].to, pages: entries };
  })
);
/**
 * What is checked today, per diagram type: the ported specs and the parse agreement from the
 * hand-maintained coverage table of docs/diagrams/README.md, and the drawings the snapshots pin.
 * The match with Mermaid that Ferrigura started from is the fixed record of app/data/origin.json.
 */
async function readCoverage() {
  const source = await readFile(new URL('docs/diagrams/README.md', repository), 'utf8');
  const [, count, mermaid] =
    /draws (\w+) diagram types of Mermaid: \w+ types of Mermaid (\d+\.\d+\.\d+)/.exec(source) ?? [];
  if (!mermaid) throw new Error('docs/diagrams/README.md names no Mermaid version.');
  const drawn = ['ten', 'eleven', 'twelve'].indexOf(count) + 10;
  const types = source
    .split('\n')
    .filter((line) => /^\| \[[a-z0-9-]+\]\(\.\/[a-z0-9-]+\.md\)/.test(line))
    .map((line) => {
      const cells = line
        .split('|')
        .slice(1, -1)
        .map((cell) => cell.trim());
      const type = /^\[([^\]]+)\]/.exec(cells[0])?.[1];
      const specs = /^(\d+) \/ \d+/.exec(cells[3]);
      // A type that this version of Mermaid does not have has no recorded inputs.
      const parse = /^(?:(\d+) inputs as Mermaid reads them|—)$/.exec(cells[4]);
      if (!type || !specs || !parse)
        throw new Error(`docs/diagrams/README.md: cannot read the coverage row ${cells[0]}`);
      return {
        type,
        layout: cells[2],
        specs: Number(specs[1]),
        parsed: Number(parse[1] ?? 0),
      };
    });
  if (types.length === 0) throw new Error('docs/diagrams/README.md has no coverage rows.');
  const sum = (key) => types.reduce((total, row) => total + row[key], 0);
  if (types.length !== drawn)
    throw new Error(`docs/diagrams/README.md lists ${types.length} of ${count} types.`);
  const manifest = await readFile(
    new URL('crates/ferrigura/tests/snapshots/svg.tsv', repository),
    'utf8'
  );
  const pinned = manifest.split('\n').filter((line) => /^\S+\t[0-9a-f]+$/.test(line)).length;
  if (pinned === 0) throw new Error('The snapshot manifest pins no drawings.');
  return { mermaid, types, specs: sum('specs'), parsed: sum('parsed'), pinned };
}

/** One row of a render time table: the medians of the three renderers the homepage shows. */
function renderTimes(columns, name, cells) {
  const at = (column) => {
    const value = Number(cells[columns.indexOf(column)]);
    if (Number.isNaN(value) || value <= 0)
      throw new Error(`docs/comparisons/README.md: ${name} has no ${column}`);
    return value;
  };
  return {
    name,
    ferrigura: at('ferrigura (Renderer)'),
    pele: at('Pele (Node)'),
    mermaid: at(columns.find((column) => column.startsWith('Mermaid'))),
  };
}

/**
 * The render times of docs/comparisons/README.md: the medians over all inputs, the medians per
 * fixture folder and the conditions of the run, so the homepage's chart cannot drift from them.
 */
async function readBenchmark() {
  const source = await readFile(new URL('docs/comparisons/README.md', repository), 'utf8');
  const start = source.indexOf('## Render time');
  const section = source.slice(start, source.indexOf('\n## ', start + 1));
  const rows = section
    .split('\n')
    .filter((line) => line.startsWith('|'))
    .map((line) =>
      line
        .split('|')
        .slice(1, -1)
        .map((cell) => cell.trim())
    );
  const fact = (pattern) => {
    const value = pattern.exec(section)?.[1];
    if (value === undefined) throw new Error(`docs/comparisons/README.md: no match for ${pattern}`);
    return value;
  };
  const totals = rows.findIndex(([name]) => /^Across \d+ fixtures$/.test(name));
  const folders = rows.findIndex(([name]) => name === 'Fixture folder');
  if (totals === -1 || folders <= totals)
    throw new Error('docs/comparisons/README.md: the render time tables moved.');
  const inputs = Number(/\d+/.exec(rows[totals][0])[0]);
  const types = rows.slice(folders + 2).map((cells) => ({
    ...renderTimes(rows[folders], cells[0], cells),
    inputs: Number(cells[1]),
  }));
  if (types.reduce((sum, type) => sum + type.inputs, 0) !== inputs)
    throw new Error(`docs/comparisons/README.md: the folders do not add up to ${inputs} inputs.`);
  return {
    inputs,
    median: renderTimes(rows[totals], 'Median', rows[totals + 2]),
    p90: renderTimes(rows[totals], '90th percentile', rows[totals + 3]),
    types,
    commit: fact(/ferrigura at `([0-9a-f]+)`/),
    pele: fact(/Pele (\d+\.\d+\.\d+) ran in Node/),
    mermaid: fact(/Mermaid (\d+\.\d+\.\d+) in Chromium/),
    machine: fact(/The machine was an? ([^\n]+?)\. The benchmark/),
    renders: Number(fact(/median of (\d+) renders/)),
    mermaidRenders: Number(fact(/\((\d+) for Mermaid\)/)),
  };
}

async function writeData(name, value) {
  const result = await format(name, JSON.stringify(value));
  if (result.errors.length) throw new Error(`Cannot format ${name}`);
  await writeFile(new URL(name, data), result.code);
}

function rewriteLinks(markdown, source) {
  let fence;
  return markdown
    .split('\n')
    .map((line) => {
      const delimiter = /^\s*(`{3,}|~{3,})/.exec(line);
      if (delimiter) {
        if (!fence)
          fence = {
            character: delimiter[1][0],
            length: delimiter[1].length,
            rust: line.slice(delimiter[0].length).trim() === 'rust',
          };
        else if (delimiter[1][0] === fence.character && delimiter[1].length >= fence.length)
          fence = undefined;
        return line;
      }
      if (fence) return fence.rust && /^#(?: |$)/.test(line) ? null : line;
      return line.replaceAll(/(?<=\]\()[^\s)]+/g, (href) => resolveLink(href, source));
    })
    .filter((line) => line !== null)
    .join('\n');
}

function resolveLink(href, source) {
  if (/^(?:[a-z][a-z0-9+.-]*:|\/|#)/i.test(href)) return href;
  const [file, fragment] = href.split('#');
  const target = posix.normalize(posix.join(posix.dirname(source), file));
  // A rendered diagram of docs/images is served from the site's public folder.
  if (target.startsWith('docs/images/') && target.endsWith('.svg'))
    return `/docs-images/${posix.basename(target)}`;
  const destination = destinations.get(target);
  if (destination) {
    return `${destination}${fragment ? `#${fragment}` : ''}`;
  }
  const kind = file.endsWith('/') || !posix.extname(file) ? 'tree' : 'blob';
  return `${repoUrl}/${kind}/main/${target}${fragment ? `#${fragment}` : ''}`;
}
