/**
 * The corpus of `crates/ferrigura-syntax`: the texts of Mermaid's conformance suite for the diagram
 * types ferrigura draws, and whether Mermaid's parser accepts each of them.
 *
 * Mermaid keeps the texts in `packages/conformance/corpus` and in the diagrams of `e2e/diagrams`, and
 * what its Jison and Langium parsers made of them in `packages/conformance/captured`, found by a hash
 * of the text. Its current parsers are held to those captures but for the entries of
 * `packages/conformance/divergences`, which win here. The variants that Mermaid's suite builds in code
 * from these texts, with comments, directives and other line breaks, are left out.
 *
 * Usage: pnpm -C tools/port port:mermaid-corpus <Mermaid checkout>
 *   (writes mermaid.json and Mermaid's license to crates/ferrigura-syntax/tests/corpus)
 */
import { createHash } from 'node:crypto';
import { existsSync } from 'node:fs';
import { copyFile, readdir, readFile, writeFile } from 'node:fs/promises';
import { join, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const output = join(root, 'crates/ferrigura-syntax/tests/corpus');

/** The types ferrigura draws, by their names in Mermaid's suite, and their folders in `e2e/diagrams`. */
const TYPES = {
  flowchart: ['flowchart'],
  state: ['state-diagram', 'state-diagram-v2'],
  class: ['class-diagram'],
  er: ['er-diagram'],
  mindmap: ['mindmap'],
  sequence: ['sequence'],
  gantt: ['gantt'],
  xychart: ['xychart'],
  pie: ['pie'],
  quadrant: ['quadrant-chart'],
};

/** The files of one type's texts: its own cases, those of the older specs, and error recovery. */
const PARTS = ['cases', 'v12-specs', 'recovery'];

interface Case {
  id: string;
  source: string;
}

interface Verdict extends Case {
  accepts: boolean;
}

interface Capture {
  hash: string;
  parse: { accepted: boolean };
}

interface Divergence {
  inputHash: string;
  /** `accept` and `reject` are about the verdict, `model` is about what the text means. */
  kind: 'accept' | 'reject' | 'model';
}

const checkout = process.argv[2];
if (!checkout) {
  console.error('Usage: pnpm -C tools/port port:mermaid-corpus <Mermaid checkout>');
  process.exit(1);
}
// pnpm runs the script in `tools/port`; a relative path is meant from where pnpm was started.
const mermaid = resolve(process.env.INIT_CWD ?? '.', checkout);
const suite = join(mermaid, 'packages/conformance');

async function json<T>(path: string): Promise<T> {
  return JSON.parse(await readFile(path, 'utf8')) as T;
}

function hashOf(source: string): string {
  return `sha256:${createHash('sha256').update(source).digest('hex').slice(0, 16)}`;
}

/** The texts of one type, those of the suite's lists before the diagrams, whose ids are their paths. */
async function casesOf(type: string, folders: string[]): Promise<Case[]> {
  const cases: Case[] = [];
  for (const part of PARTS) {
    const path = join(suite, `corpus/${type}-${part}.json`);
    if (!existsSync(path)) continue;
    // Mermaid numbers the texts of a spec within a type, and two types can share a spec.
    for (const { id, source } of await json<Case[]>(path))
      cases.push({ id: `${type}/${id}`, source });
  }
  for (const folder of folders) {
    const directory = join(mermaid, 'e2e/diagrams', folder);
    const files = await readdir(directory, { recursive: true });
    for (const file of files.filter((name) => name.endsWith('.mmd')).toSorted()) {
      const source = await readFile(join(directory, file), 'utf8');
      cases.push({ id: `e2e/${folder}/${file.split(sep).join('/')}`, source });
    }
  }
  return cases;
}

/** The cases of one type with Mermaid's verdicts, each text once. */
async function verdictsOf(type: string, folders: string[]): Promise<Verdict[]> {
  const captured = await readFile(join(suite, `captured/v12/${type}.jsonl`), 'utf8');
  const accepted = new Map<string, boolean>();
  for (const line of captured.split('\n').filter(Boolean)) {
    const capture = JSON.parse(line) as Capture;
    accepted.set(capture.hash, capture.parse.accepted);
  }
  const divergences = join(suite, `divergences/${type}.json`);
  if (existsSync(divergences)) {
    for (const { inputHash, kind } of await json<Divergence[]>(divergences)) {
      if (kind !== 'model') accepted.set(inputHash, kind === 'accept');
    }
  }
  const seen = new Set<string>();
  const verdicts: Verdict[] = [];
  for (const { id, source } of await casesOf(type, folders)) {
    const hash = hashOf(source);
    if (seen.has(hash)) continue;
    seen.add(hash);
    const accepts = accepted.get(hash);
    if (accepts === undefined) throw new Error(`${id}: Mermaid's suite has no verdict`);
    verdicts.push({ id, source, accepts });
  }
  return verdicts;
}

const { version } = await json<{ version: string }>(join(mermaid, 'packages/core/package.json'));
const verdicts = (
  await Promise.all(Object.entries(TYPES).map(([type, folders]) => verdictsOf(type, folders)))
).flat();
const ids = new Set(verdicts.map(({ id }) => id));
if (ids.size < verdicts.length) throw new Error('Two texts have the same id');
const lines = verdicts.map((verdict) => JSON.stringify(verdict));
await copyFile(join(mermaid, 'LICENSE'), join(output, 'LICENSE'));
await writeFile(
  join(output, 'mermaid.json'),
  `{"mermaid": ${JSON.stringify(version)}, "cases": [\n${lines.join(',\n')}\n]}\n`
);
console.log(`${lines.length} texts of Mermaid ${version}`);
