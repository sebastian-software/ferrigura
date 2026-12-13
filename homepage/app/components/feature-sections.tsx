import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoCard,
  MonoCards,
  MonoChapter,
  MonoCredit,
  MonoSpread,
  MonoVerdict,
  MonoWide,
} from 'ferramenta-family/monografie';
import { check } from 'ferramenta-family/photography/ferrigura';
import { WORKSHOP } from 'ferramenta-family/registry';

import coverage from '../data/coverage.json';
import { grouped, tool } from './homepage-data';
import { CoverageProofs, StartCards } from './homepage-specimens';

/* The homepage's later chapters: the checks against Mermaid, the alternatives,
   the three ways in and the family. */

export function Checked() {
  return (
    <MonoChapter
      id="checked"
      label="08 / Evidence"
      title="How close is close?"
      photo={{ ...check, position: 'left' }}
      lead={
        <>
          The renderer runs without a browser. The test lab uses Chromium to compare its output with
          a pinned Mermaid {coverage.mermaid} reference. Here’s what the checks actually measure.
        </>
      }
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>Reading the source</h3>
          <p>
            Across <em>{grouped(coverage.parsed)}</em> inputs, the parsers produced matching
            structures or both rejected the input. The cases include Mermaid’s tests, documentation
            examples and project fixtures.
          </p>
        </div>
        <div>
          <h3>Measuring the drawing</h3>
          <p>
            With <code>compat</code>, <em>{grouped(coverage.agreed)}</em> of{' '}
            {grouped(coverage.compared)} comparable drawings matched within 0.05 pixels. The harness
            checks boxes, positions, edge points and text.
          </p>
        </div>
      </MonoSpread>
      <CoverageProofs />
      <p>
        {grouped(coverage.notCompared)} drawings are left out of the comparison, each for a stated
        reason: a hand-drawn look Ferrigura does not draw, a script no fixture font covers, or an
        input on which Mermaid itself fails.{' '}
        <Link to="/diagrams/overview/">The checks for each type</Link>
      </p>
      <p>
        To judge with your own eyes, nine everyday diagrams stand{' '}
        <Link to="/comparisons/side-by-side/">side by side with Mermaid&rsquo;s drawings</Link>.
      </p>
    </MonoChapter>
  );
}

const alternatives = [
  {
    name: 'Mermaid',
    href: 'https://mermaid.js.org/',
    runs: 'TypeScript, in a browser',
    fit: 'The original, and the right choice when diagrams are drawn in the reader’s browser, with click callbacks, tooltips and every diagram type, the newest first.',
    differs:
      'On a server it needs a headless browser, through mermaid-cli. Labels use the page’s fonts.',
  },
  {
    name: 'Pele',
    href: 'https://pele.run/',
    runs: 'TypeScript, any JavaScript runtime',
    fit: 'An independent renderer of Mermaid’s syntax, built for Obsidian, when speed matters most.',
    differs: 'It uses its own layout and visual style.',
  },
  {
    name: 'merman',
    href: 'https://github.com/Latias94/merman',
    runs: 'Rust, with many bindings',
    fit: 'A headless Rust implementation aimed at Mermaid’s output, with PNG, PDF and ASCII as well as SVG, and bindings such as WebAssembly and Python.',
    differs:
      'By default it estimates text widths rather than measuring font files, and leaves the fonts to the viewer.',
  },
];

export function Alternatives() {
  return (
    <MonoChapter
      id="alternatives"
      label="09 / Alternatives"
      tone="sheet"
      title="Other ways to draw Mermaid diagrams."
      lead="Ferrigura is one of several renderers for Mermaid’s syntax. Which one fits depends on where the diagrams are drawn and how close to Mermaid they must look."
    >
      <p>
        Ferrigura draws its ten supported types to standalone SVG with embedded fonts. It offers its
        own look and a Mermaid geometry mode in Rust, on the command line and in Node.js.
      </p>
      <MonoWide className="fgr-gap">
        <MonoCards>
          {alternatives.map((entry) => (
            <MonoCard key={entry.name} title={entry.name} api={entry.runs}>
              <p className="fgr-card-text">{entry.fit}</p>
              <MonoVerdict>{entry.differs}</MonoVerdict>
              <p className="fgr-card-link">
                <a href={entry.href}>{entry.href.replace(/^https:\/\//, '').replace(/\/$/, '')}</a>
              </p>
            </MonoCard>
          ))}
        </MonoCards>
      </MonoWide>
      <p>
        The comparison page sets these and mermaid-rs-renderer side by side, with measured sizes and
        render times, and says what each does better.{' '}
        <Link to="/comparisons/overview/">Compare the renderers</Link>
      </p>
    </MonoChapter>
  );
}

export function Runtimes() {
  return (
    <MonoChapter
      id="runtimes"
      label="10 / Runtimes"
      title="Where will you draw?"
      lead="A release script can render a directory of diagrams. A documentation generator can request a single SVG. Either way, the same Rust engine does the drawing."
    >
      <p>
        The Rust library and Node.js native addon return SVG synchronously. The command line writes
        to a file or standard output. Reuse a renderer for a batch to share the configuration across
        diagrams.
      </p>
      <StartCards />
    </MonoChapter>
  );
}

export function Family() {
  const notes = tool.editorial?.notes ?? [];

  return (
    <MonoChapter
      id="family"
      label="11 / Ferramenta"
      tone="sheet"
      title="Diagrams for your documentation."
      lead="Ardo can render Mermaid blocks while building a documentation site. Enable the optional integration or use Ferrigura on its own wherever you need an SVG."
    >
      <MonoWide>
        <MonoCards layout="two">
          {notes.map((note) => (
            <MonoCard key={note.title} title={note.title}>
              <p className="fgr-card-text">{note.body}</p>
              <MonoVerdict>
                <a href={note.href}>Read more</a>
              </MonoVerdict>
            </MonoCard>
          ))}
        </MonoCards>
      </MonoWide>
      <MonoCredit>
        {tool.proof} Mermaid was created by Knut Sveidqvist and is maintained by the Mermaid
        contributors. Ferrigura retains their license and copyright notice. Its core is
        MIT-licensed. The ELK port is under EPL-2.0 and the TALA port of D2’s layout engine is under
        MPL-2.0. Made by {WORKSHOP.name} in {WORKSHOP.place}.
      </MonoCredit>
    </MonoChapter>
  );
}
