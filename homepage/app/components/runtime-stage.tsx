import { useState } from 'ardo/react';
import { MonoProofs, MonoSubBar, MonoWide } from 'ferramenta-family/monografie';

import samples from '../data/diagram-samples.json';
import snippets from '../data/runtime-examples.json';
import { nodeVersion, rustVersion } from '../version';
import { DiagramStage } from './drawing';
import { FoundrySource } from './foundry-source';

const runtimes = [
  {
    id: 'node',
    label: 'Node.js',
    meta: 'npm install @ferrigura/core',
    source: snippets.javascript,
    link: { href: '/reference/npm/', label: 'Node.js reference →' },
    note: `Node.js ${nodeVersion} or newer, on macOS (Apple silicon), Linux and Windows. The call is synchronous and returns the SVG.`,
  },
  {
    id: 'rust',
    label: 'Rust',
    meta: 'cargo add ferrigura',
    source: snippets.rust,
    link: { href: '/reference/rust/', label: 'Rust reference →' },
    note: `Rust ${rustVersion} or newer. One renderer can serve several threads at once.`,
  },
  {
    id: 'cli',
    label: 'Command line',
    meta: 'cargo install --locked ferrigura-cli',
    source: snippets.shellscript,
    link: { href: '/reference/cli/', label: 'Command-line reference →' },
    note: 'Reads files or standard input. Several files go through one renderer.',
  },
] as const;

type RuntimeId = (typeof runtimes)[number]['id'];

const kilobytes = (bytes: number) => `${(bytes / 1000).toFixed(1)} kB`;

/** What one file carries, counted in the drawing at the top of the page. */
function FileContents() {
  const { file } = samples;
  return (
    <MonoProofs
      className="fgr-proofs"
      items={[
        { label: 'Labels as SVG text', value: file.textElements },
        { label: 'HTML elements', value: file.htmlElements || 'none' },
        { label: 'Scripts', value: file.scripts || 'none' },
        {
          label: `Embedded font, ${file.fontFaces === 1 ? 'one face' : `${file.fontFaces} faces`}`,
          value: kilobytes(file.fontBytes),
        },
        { label: 'The whole file', value: kilobytes(file.bytes) },
      ]}
    />
  );
}

/** The three ways in: the call on the left, what the file holds on the right. */
export function RuntimeStage() {
  const [selected, setSelected] = useState<RuntimeId>('node');
  const runtime = runtimes.find(({ id }) => id === selected) ?? runtimes[0];
  return (
    <MonoWide className="fgr-runtimes">
      <MonoSubBar<RuntimeId>
        label="Runtime"
        options={runtimes}
        value={runtime.id}
        onChange={setSelected}
        link={runtime.link}
      />
      <DiagramStage
        leftTitle="Your call"
        leftMeta={runtime.meta}
        leftBody={
          <FoundrySource label={`${runtime.label} example`}>{runtime.source}</FoundrySource>
        }
        rightTitle="One file back"
        rightMeta={samples.example.file}
        rightBody={<FileContents />}
        caption={
          <>{runtime.note} The counts describe the release diagram from the top of the page.</>
        }
      />
    </MonoWide>
  );
}
