import type { ArdoMetaFunction } from 'ardo/runtime';

import {
  MonoActions,
  MonoProductPage,
  type MonoProductPageProps,
} from 'ferramenta-family/monografie';
import { opening } from 'ferramenta-family/photography/ferrigura';
import { displayName, WORKSHOP } from 'ferramenta-family/registry';

import { Alternatives, Checked, Family, Runtimes } from '../components/feature-sections';
import { Focus } from '../components/focus-section';
import { tool } from '../components/homepage-data';
import { HomepageLayouts } from '../components/layout-comparison';
import { Design, Explainer, Modes, Schemes, Text } from '../components/story-sections';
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
  tone: 'graphite',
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
        }}
        guide="/guide/getting-started/"
        install={install}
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
        <Design />
        <Text />
        <Modes />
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
