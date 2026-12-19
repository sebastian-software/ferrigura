import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoAside,
  MonoAsides,
  MonoCard,
  MonoCards,
  MonoChapter,
  MonoCredit,
  MonoFigures,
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
      label="Evidence"
      bridge="Reading Mermaid syntax faithfully is only useful when the parser and layout are verified."
      title="How close is close?"
      photo={{ ...check, position: 'right' }}
      lead={
        <>
          <p>
            &ldquo;Reads Mermaid&rdquo; is hard to check by eye. A parser can accept a line that
            Mermaid would reject, or drop an attribute before layout ever runs.
          </p>
          <p>
            The renderer itself runs without a browser. Its parsers and ported layout engines were
            verified against Mermaid {coverage.mermaid} across the corpus below, and ongoing checks
            run through Rust specs, engine corpora, browser font checks, visual regression, and
            snapshots.
          </p>
        </>
      }
    >
      <MonoFigures
        label="What the checks measure"
        items={[
          {
            value: grouped(coverage.parsed),
            label: 'Inputs read',
            description:
              'The parsers produced matching structures or both rejected the input. The cases include Mermaid’s tests, documentation examples and project fixtures.',
          },
          {
            value: grouped(coverage.agreed),
            label: 'Drawings within 0.05 pixels',
            description: `Of ${grouped(coverage.compared)} comparable drawings checked against Mermaid ${coverage.mermaid}. Boxes, positions, edge points and text were verified across every type.`,
          },
          {
            value: grouped(coverage.notCompared),
            label: 'Left out, each for a reason',
            description:
              'A hand-drawn look Ferrigura does not draw, a script no fixture font covers, or an input on which Mermaid itself fails.',
          },
        ]}
      />
      <CoverageProofs />
      <p>
        <Link to="/diagrams/overview/">The checks for each type</Link>
      </p>
    </MonoChapter>
  );
}

const alternatives = [
  {
    name: 'Mermaid (12 & 13)',
    href: 'https://mermaid.js.org/',
    runs: 'TypeScript (browser in v12, DOM-free core in v13)',
    fit: 'The original, and the right choice when you need every diagram type, the newest syntax first, or interactive browser diagrams with callbacks and tooltips.',
    differs:
      'Mermaid 12 needs a DOM and browser fonts; Mermaid 13 drops the DOM requirement and uses built-in font tables without embedding font subsets.',
  },
  {
    name: 'Pele',
    href: 'https://pele.run/',
    runs: 'TypeScript, any JavaScript runtime',
    fit: 'An independent zero-dependency renderer by Obsidian that covers all 33 Mermaid 12 types when browser/JS speed and tiny bundle size matter most.',
    differs:
      'Uses its own lightweight layout and host/canvas text measurement rather than embedded font subsets.',
  },
  {
    name: 'beautiful-mermaid',
    href: 'https://github.com/lukilabs/beautiful-mermaid',
    runs: 'TypeScript, zero DOM',
    fit: 'A popular pure-TypeScript renderer with built-in Shiki themes and terminal ASCII output alongside SVG.',
    differs:
      'Supports six of Ferrigura’s ten types (no gantt, mindmap, pie or quadrant) and relies on external/system web fonts.',
  },
  {
    name: 'mmdr & merman',
    href: 'https://github.com/1jehuang/mermaid-rs-renderer',
    runs: 'Rust CLIs and libraries',
    fit: 'Headless Rust renderers with broader diagram coverage and additional outputs such as PNG, PDF and ASCII.',
    differs:
      'mmdr measures machine-installed fonts; merman estimates text widths by default and leaves fonts to the viewer.',
  },
];

export function Alternatives() {
  return (
    <MonoChapter
      id="alternatives"
      label="Alternatives"
      bridge="Closeness to Mermaid is one way to judge a renderer; where it runs is another."
      align="end"
      title="Other ways to draw Mermaid diagrams."
      lead={
        <>
          <p>
            Ferrigura is one of several renderers for Mermaid&rsquo;s syntax, and it is not the
            right one for every project. Which one fits depends on where the diagrams are drawn,
            which types you use and how close to Mermaid they must look.
          </p>
          <p>
            Ferrigura draws its ten supported types to standalone SVG with embedded fonts, from
            Rust, the command line or Node.js. It writes SVG only. Each card below says when another
            renderer is the better choice.
          </p>
        </>
      }
    >
      <MonoWide>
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
        See every diagram type drawn side by side across all six renderers, or inspect measured
        sizes and render times.{' '}
        <Link to="/comparisons/renderers/">Visual comparison (10 types)</Link>
        {' · '}
        <Link to="/comparisons/overview/">Feature &amp; benchmark overview</Link>
      </p>
    </MonoChapter>
  );
}

export function Runtimes() {
  return (
    <MonoChapter
      id="runtimes"
      label="Runtimes"
      bridge="If Ferrigura is the one, the next question is where it runs."
      title="Where will you draw?"
      lead={
        <>
          <p>
            A release script renders a directory of diagrams at once. A documentation generator asks
            for one SVG at a time, in the middle of building a page. Neither should have to start a
            browser to get it.
          </p>
          <p>
            The same Rust engine ships as a Rust crate, a native Node.js addon and a command-line
            tool. The library and the addon return SVG synchronously; the command line writes to a
            file or standard output. Reuse one renderer for a batch to share its configuration.
            There is no browser or WebAssembly build.
          </p>
        </>
      }
    >
      <StartCards />
    </MonoChapter>
  );
}

export function Family() {
  const notes = tool.editorial?.notes ?? [];

  return (
    <MonoChapter
      id="family"
      label="Ferramenta"
      bridge="A documentation generator is one of those places."
      align="end"
      title="Diagrams for your documentation."
      lead={
        <>
          <p>
            A Mermaid block in a Markdown guide stays text until something draws it. If the site
            draws it in the reader&rsquo;s browser, every page with a diagram also ships a diagram
            renderer.
          </p>
          <p>
            Ardo, a documentation generator from the same family, can draw those blocks with
            Ferrigura while it builds the site, so the published pages carry finished SVG. The
            integration is optional. Outside Ardo, use Ferrigura on its own wherever you need an
            SVG.
          </p>
        </>
      }
    >
      <MonoAsides>
        {notes.map((note) => (
          <MonoAside key={note.title} label={note.title} links={<a href={note.href}>Read more</a>}>
            <p>{note.body}</p>
          </MonoAside>
        ))}
      </MonoAsides>
      <MonoCredit>
        {tool.proof} Mermaid was created by Knut Sveidqvist and is maintained by the Mermaid
        contributors. Ferrigura retains their license and copyright notice. Its core is
        MIT-licensed. The ELK port is under EPL-2.0 and the TALA port of D2’s layout engine is under
        MPL-2.0. Made by {WORKSHOP.name} in {WORKSHOP.place}.
      </MonoCredit>
    </MonoChapter>
  );
}
