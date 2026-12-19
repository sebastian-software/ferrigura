import type { ArdoMetaFunction } from 'ardo/runtime';

import {
  MonoActions,
  MonoProductPage,
  type MonoProductPageProps,
} from 'ferramenta-family/monografie';
import { banner, opening } from 'ferramenta-family/photography/ferrigura';
import { displayName, WORKSHOP } from 'ferramenta-family/registry';

import { Alternatives, Checked, Family, Runtimes } from '../components/feature-sections';
import { Focus } from '../components/focus-section';
import { grouped, tool } from '../components/homepage-data';
import { HomepageLayouts } from '../components/layout-comparison';
import { Explainer, Schemes, Text, VisualHierarchy } from '../components/story-sections';
import coverage from '../data/coverage.json';
import samples from '../data/diagram-samples.json';
import { nodeVersion, releaseLine, rustVersion } from '../version';

// oxlint-disable-next-line react/only-export-components -- Ardo reads route metadata.
export const meta: ArdoMetaFunction = () => [
  { title: 'Ferrigura — Mermaid diagrams, drawn without a browser' },
  {
    name: 'description',
    content:
      'Ferrigura renders ten Mermaid diagram types to standalone SVG without a browser, with embedded fonts and selectable labels. For Rust, Node.js and the command line.',
  },
];
// oxlint-disable-next-line react/only-export-components -- Ardo reads the route layout.
export const handle = { layout: 'bare' };

const install = {
  label: 'Installation',
  bridge: 'You have seen what Ferrigura draws and where it runs; the rest takes one command.',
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
          subtitle: 'A diagram you can edit in a pull request.',
          pitch: (
            <>
              Change a line of Mermaid alongside the code it explains. Ferrigura draws the SVG
              during your build, without launching a browser. The fonts travel with the diagram, and
              readers can still select the labels.{' '}
              <a href="#example">Explore ten diagrams&nbsp;↓</a>
            </>
          ),
          figures: [
            {
              value: coverage.types.length,
              label: 'Mermaid diagram types, drawn to SVG without a browser',
              href: '#types',
            },
            {
              value: samples.file.htmlElements,
              label:
                'HTML elements in the sample flowchart’s SVG: its labels stay selectable SVG text',
              href: '#text',
            },
            {
              value: grouped(coverage.agreed),
              label: `reference drawings verified within 0.05 pixels of Mermaid ${coverage.mermaid}, of ${grouped(coverage.compared)} compared`,
              href: '#checked',
            },
            {
              value: install.commands.length,
              label: 'ways to run one Rust engine: a crate, a Node.js addon and a command line',
              href: '#runtimes',
            },
          ],
        }}
        guide="/guide/getting-started/"
        install={install}
        close={{
          line: 'Edit the Mermaid. Ship the SVG.',
          text: 'Ferrigura draws the diagram during your build, from Rust, Node.js or the command line. The guides cover the rest: fonts for offline builds, the choice of layout engine and draw animation.',
        }}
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
        <Focus />
        <VisualHierarchy />
        <Text />
        <HomepageLayouts />
        <Schemes />
        <Checked />
        <Alternatives />
        <Runtimes />
        <Family />
      </MonoProductPage>
    </div>
  );
}
