import type { ArdoMetaFunction } from 'ardo/runtime';

import {
  MonoActions,
  MonoHeroInstall,
  MonoProductPage,
  type MonoProductPageProps,
} from 'ferramenta-family/monografie';
import { banner, opening } from 'ferramenta-family/photography/ferrigura';
import { displayName, WORKSHOP } from 'ferramenta-family/registry';

import { Alternatives, Checked, Finale, Runtimes } from '../components/feature-sections';
import { grouped, tool } from '../components/homepage-data';
import {
  Explainer,
  Overview,
  Performance,
  Pipeline,
  Schemes,
  Text,
  Types,
  VisualHierarchy,
} from '../components/story-sections';
import benchmark from '../data/benchmark.json';
import coverage from '../data/coverage.json';
import { nodeVersion, releaseLine, rustVersion } from '../version';

// oxlint-disable-next-line react/only-export-components -- Ardo reads route metadata.
export const meta: ArdoMetaFunction = () => [
  { title: 'Ferrigura — Mermaid diagrams, drawn without a browser' },
  {
    name: 'description',
    content:
      'Ferrigura renders twelve Mermaid diagram types to standalone SVG without a browser, with embedded fonts and selectable labels. For Rust, Node.js and the command line.',
  },
];
// oxlint-disable-next-line react/only-export-components -- Ardo reads the route layout.
export const handle = { layout: 'bare' };

const install = {
  label: 'Installation',
  title: 'Draw your first diagram.',
  lead: (
    <>
      <p id="start">
        Take a Mermaid block from your README. Save it as a .mmd file for the command line, or pass
        the text straight to the renderer in Rust or Node.js.
      </p>
      <p>
        The command line and Node.js download the default fonts on first use, verify them and reuse
        the cache. Set <code>FERRIGURA_OFFLINE=1</code> to prevent downloads. The Rust library reads
        local fonts only, so register your own or point it at the cache.
      </p>
    </>
  ),
  commands: [
    {
      value: 'node',
      label: 'Node.js',
      command: 'npm install @ferrigura/core',
      note: `Requires Node.js ${nodeVersion} or newer.`,
    },
    {
      value: 'rust',
      label: 'Rust',
      command: 'cargo add ferrigura',
      note: `Requires Rust ${rustVersion} or newer.`,
    },
    {
      value: 'cli',
      label: 'CLI',
      command: 'cargo install --locked ferrigura-cli',
      note: 'Run ferrigura --help for file and output options.',
    },
  ],
} satisfies MonoProductPageProps['install'];

export default function HomePage() {
  return (
    <div id="overview">
      <MonoProductPage
        hero={{
          product: 'ferrigura',
          photo: opening,
          banner,
          instrumentLabel: opening.alt,
          kicker: `${tool.what} · ${releaseLine} · Rust, Node.js and CLI`,
          title: displayName(tool),
          subtitle: 'Mermaid diagrams. No browser required.',
          pitch: (
            <>
              <p>
                Ferrigura renders twelve Mermaid diagram types to standalone SVG in Rust, from
                Node.js, Cargo or your shell. The fonts travel inside each file, so labels stay
                sharp and selectable.
              </p>
              <MonoHeroInstall
                commands={install.commands.map(({ value, label, command }) => ({
                  id: value,
                  label,
                  command,
                }))}
              />
            </>
          ),
          figures: [
            {
              value: coverage.types.length,
              label: 'Mermaid diagram types, each with a parser and renderer in Rust',
              href: '#types',
            },
            {
              value: `${benchmark.median.ferrigura} ms`,
              label: `median render across ${benchmark.inputs} benchmark diagrams`,
              href: '#performance',
            },
            {
              value: grouped(coverage.parsed),
              label: `test inputs read exactly as Mermaid ${coverage.mermaid} reads them`,
              href: '#checked',
            },
            {
              value: install.commands.length,
              label: 'ways to run one engine: Node.js addon, Rust crate and command line',
              href: '#runtimes',
            },
          ],
        }}
        guide="/guide/getting-started/"
        install={install}
        finale={<Finale />}
        links={
          <MonoActions>
            <a href="/reference/npm/">Node.js API</a>
            <a href="/guide/getting-started/#use-the-rust-library">Rust guide</a>
            <a href="https://crates.io/crates/ferrigura">crates.io&nbsp;↗</a>
            <a href="https://www.npmjs.com/package/@ferrigura/core">npm&nbsp;↗</a>
            <a href={tool.repo}>GitHub&nbsp;↗</a>
            <a href={WORKSHOP.consulting}>Integration and support&nbsp;↗</a>
          </MonoActions>
        }
      >
        <Explainer />
        <Overview />
        <Performance />
        <Text />
        <Pipeline />
        <Types />
        <VisualHierarchy />
        <Schemes />
        <Checked />
        <Runtimes />
        <Alternatives />
      </MonoProductPage>
    </div>
  );
}
