/**
 * The corpus of `crates/ferrigura-syntax`: the texts of Mermaid's conformance suite for the diagram
 * types ferrigura draws, and whether Mermaid's parser accepts each of them.
 *
 * Mermaid keeps the texts in `packages/conformance/corpus` and what its Jison and Langium parsers made
 * of them in `packages/conformance/captured`, found by a hash of the text. Its current parsers are held
 * to those captures but for the entries of `packages/conformance/divergences`, which win here.
 *
 * Usage: pnpm -C tools/port port:mermaid-corpus <Mermaid checkout>
 *   (writes crates/ferrigura-syntax/tests/corpus/mermaid.json)
 */
import { createHash } from 'node:crypto';
import { existsSync } from 'node:fs';
import { readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const output = join(root, 'crates/ferrigura-syntax/tests/corpus/mermaid.json');

/** The types ferrigura draws, by their names in Mermaid's suite. */
const TYPES = [
  'flowchart',
  'state',
  'class',
  'er',
  'mindmap',
  'sequence',
  'gantt',
  'xychart',
  'pie',
  'quadrant',
];

/** The files of one type's texts: its own cases, those of the older specs, and error recovery. */
const PARTS = ['cases', 'v12-specs', 'recovery'];

interface Case {
  id: string;
  source: string;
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

/** The lines of the cases of one type, each text once. */
async function linesOf(type: string): Promise<string[]> {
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
  const lines: string[] = [];
  for (const part of PARTS) {
    const path = join(suite, `corpus/${type}-${part}.json`);
    if (!existsSync(path)) continue;
    for (const { id, source } of await json<Case[]>(path)) {
      const hash = hashOf(source);
      if (seen.has(hash)) continue;
      seen.add(hash);
      const accepts = accepted.get(hash);
      if (accepts === undefined) throw new Error(`${id}: Mermaid's suite has no verdict`);
      lines.push(JSON.stringify({ id, source, accepts }));
    }
  }
  return lines;
}

const { version } = await json<{ version: string }>(join(mermaid, 'packages/core/package.json'));
const lines = (await Promise.all(TYPES.map(linesOf))).flat();
await writeFile(
  output,
  `{"mermaid": ${JSON.stringify(version)}, "cases": [\n${lines.join(',\n')}\n]}\n`
);
console.log(`${lines.length} texts of Mermaid ${version}`);
