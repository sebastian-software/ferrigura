import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoCard,
  MonoCards,
  MonoPassage,
  MonoSection,
  MonoVerdict,
  MonoWide,
} from 'ferramenta-family/monografie';
import { displayName, family } from 'ferramenta-family/registry';

import coverage from '../data/coverage.json';
import { grouped, tool } from './homepage-data';
import { CoverageProofs, StartCards } from './homepage-specimens';

/* The homepage's later chapters: the checks against Mermaid, the alternatives,
   the three ways in and the family. */

export function Checked() {
  return (
    <MonoSection
      id="checked"
      title="Checked against Mermaid itself."
      standfirst={`Ferrigura checks parsing and geometry for each supported type against a pinned Mermaid ${coverage.mermaid} reference in Chromium.`}
    >
      <MonoPassage
        note={{
          term: 'Reference',
          children: `Mermaid ${coverage.mermaid}, built from a pinned commit and run in Chromium, the browser engine of Chrome.`,
        }}
      >
        <p>The test harness runs Ferrigura beside the patched Mermaid reference.</p>
      </MonoPassage>
      <MonoPassage
        note={{
          side: 'right',
          figure: grouped(coverage.parsed),
          children: 'inputs read the way Mermaid reads them, or rejected by both',
        }}
      >
        <p>
          The first comparison is about reading. Fixtures, Mermaid&rsquo;s own test cases and the
          examples from its documentation go through both parsers, and the structures they produce
          are compared. The geometry check pairs boxes, positions, edge points and text in
          comparable fixtures and checks them to within 0.05 pixels in Chromium with{' '}
          <code>compat: true</code>. Snapshots on Linux arm64 pin Ferrigura&rsquo;s default drawing
          and its compat output.
        </p>
      </MonoPassage>
      <CoverageProofs />
      <p>
        {grouped(coverage.notCompared)} drawings are left out of the comparison, each for a stated
        reason: a hand-drawn look Ferrigura does not draw, a script no bundled font covers, or an
        input on which Mermaid itself fails.{' '}
        <Link to="/diagrams/overview/">The checks for each type</Link>
      </p>
      <p>
        To judge with your own eyes, nine everyday diagrams stand{' '}
        <Link to="/comparisons/side-by-side/">side by side with Mermaid&rsquo;s drawings</Link>.
      </p>
    </MonoSection>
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
    differs: 'It draws a layout and style of its own rather than Mermaid’s, and faster.',
  },
  {
    name: 'merman',
    href: 'https://github.com/Latias94/merman',
    runs: 'Rust, with many bindings',
    fit: 'A headless Rust implementation aimed at Mermaid’s output, with PNG, PDF and ASCII as well as SVG, and bindings such as WebAssembly and Python.',
    differs:
      'By default it estimates text widths rather than measuring bundled fonts, and leaves the fonts to the viewer.',
  },
];

export function Alternatives() {
  return (
    <MonoSection
      id="alternatives"
      title="Other ways to draw Mermaid diagrams."
      standfirst="Ferrigura is one of several renderers for Mermaid’s syntax. Which one fits depends on where the diagrams are drawn and how close to Mermaid they must look."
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
    </MonoSection>
  );
}

export function Runtimes() {
  return (
    <MonoSection
      id="runtimes"
      title="Three ways in, one engine."
      standfirst="Render from Node.js, from a Rust program or from the shell. All three run the same engine."
    >
      <MonoPassage
        note={{
          side: 'right',
          term: 'Native addon',
          children:
            'A compiled binary for each platform that npm installs beside the package. No build step on your side.',
        }}
      >
        <p>
          The engine is written in Rust. The crate gives a Rust program the renderer directly. The
          command-line tool renders files in a build script. The npm package brings the same engine
          to Node.js as a native addon, with a small JavaScript API and no WebAssembly. The library
          and the package render synchronously and return the SVG; the tool writes it to a file or
          to standard output.
        </p>
      </MonoPassage>
      <StartCards />
    </MonoSection>
  );
}

export function Family() {
  const notes = tool.editorial?.notes ?? [];
  const planned = family.filter((entry) => entry.plannedRunsOn?.includes(tool.name));
  return (
    <MonoSection
      id="family"
      title="Part of a workshop of engines."
      standfirst="Ferrigura works on its own. These are the places where it meets the rest of the Ferramenta family."
    >
      <p>
        Each Ferramenta engine has one job and its own interface, and none needs another beside it.
        {planned.length > 0 && (
          <>
            {' '}
            {planned.map((entry) => displayName(entry)).join(' and ')} plans to draw its diagrams
            with Ferrigura.
          </>
        )}
      </p>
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
    </MonoSection>
  );
}
