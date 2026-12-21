import type { ArdoMetaFunction } from 'ardo/runtime';

import { MonoMagazine } from 'ferramenta-family/monografie';

import {
  Alternatives,
  Close,
  Difference,
  Facts,
  Hero,
  Origin,
  Reasons,
  Runtimes,
  Types,
} from '../components/home-sections';

// oxlint-disable-next-line react/only-export-components -- Ardo reads route metadata.
export const meta: ArdoMetaFunction = () => [
  { title: 'Ferrigura — Mermaid diagrams to SVG, drawn calmer and without a browser' },
  {
    name: 'description',
    content:
      'Ferrigura renders the Mermaid you already write to standalone SVG during your build: ten diagram types, embedded fonts, one file for light and dark pages. For Node.js, Rust and the command line.',
  },
];
// oxlint-disable-next-line react/only-export-components -- Ardo reads the route layout.
export const handle = { layout: 'bare' };

export default function HomePage() {
  return (
    <div id="overview" className="fgr-home">
      <MonoMagazine>
        <Hero />
        <Facts />
        <Difference />
        <Reasons />
        <Runtimes />
        <Types />
        <Origin />
        <Alternatives />
        <Close />
      </MonoMagazine>
    </div>
  );
}
