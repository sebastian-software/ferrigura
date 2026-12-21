import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoAside,
  MonoAsides,
  MonoCard,
  MonoCards,
  MonoChapter,
  MonoCredit,
  MonoFigures,
  MonoTableView,
  MonoVerdict,
  MonoWide,
} from 'ferramenta-family/monografie';
import { check } from 'ferramenta-family/photography/ferrigura';
import { WORKSHOP } from 'ferramenta-family/registry';

import coverage from '../data/coverage.json';
import origin from '../data/origin.json';
import { grouped, tool } from './homepage-data';
import { CoverageTable, StartCards } from './homepage-specimens';

/* The homepage's later chapters: where Ferrigura started and what is checked
   today, the alternatives, the three ways in and the family. */

export function Checked() {
  return (
    <MonoChapter
      id="checked"
      label="Origin"
      bridge="Every choice in these drawings is Ferrigura’s own. It did not start that way."
      title="Learn the rules, then draw your own."
      photo={{ ...check, position: 'right' }}
      lead={
        <>
          <p>
            Ferrigura began as a copy. The first goal was to draw exactly what Mermaid{' '}
            {origin.mermaid} draws: the same parse, the same layout, the same boxes, edge points and
            text.
          </p>
          <p>
            Once every type matched, we built a look of our own on that foundation: lines with room
            to turn, boxes that give their edges space, one palette across all ten types. Then we
            dropped the copy. Ferrigura now draws only its own look.
          </p>
        </>
      }
    >
      <h3>What is checked today</h3>
      <p>
        The parsers still read Mermaid as Mermaid {coverage.mermaid} does. The drawing is
        Ferrigura&rsquo;s own, and every change to it shows in review.
      </p>
      <MonoFigures
        label="What is checked today"
        items={[
          {
            value: grouped(coverage.parsed),
            label: 'Inputs read as Mermaid reads them',
            description:
              'Mermaid’s tests, documentation examples and project fixtures, parsed into the same structure or rejected alike.',
          },
          {
            value: grouped(coverage.specs),
            label: 'Ported Mermaid specs',
            description:
              'Tests from Mermaid’s own spec files, rewritten in Rust, that keep the parsers on Mermaid’s syntax.',
          },
          {
            value: grouped(coverage.pinned),
            label: 'Drawings pinned',
            description:
              'Snapshots fix the output of every fixture. Engine corpora, browser font checks and pixel diffs of each pull request run beside them.',
          },
        ]}
      />
      <CoverageTable />
      <MonoTableView summary={`Where it started: the match with Mermaid ${origin.mermaid}`}>
        <p>
          Before Ferrigura drew its own look, every drawing that could be compared matched Mermaid{' '}
          {origin.mermaid}. These figures are a record of that match. No check repeats them today.
        </p>
        <MonoFigures
          label={`The match with Mermaid ${origin.mermaid}, before Ferrigura drew its own look`}
          items={[
            {
              value: origin.types,
              label: 'Types matched',
              description:
                'Every type Ferrigura draws, from the flowchart to the quadrant chart, before any of them took the new look.',
            },
            {
              value: grouped(origin.agreed),
              label: `Drawings within ${origin.tolerance} pixels`,
              description: `Of ${grouped(origin.compared)} comparable drawings. Boxes, positions, edge points and text agreed with Mermaid ${origin.mermaid} in every one.`,
            },
            {
              value: grouped(origin.notCompared),
              label: 'Left out, each for a reason',
              description:
                'A hand-drawn look Ferrigura never drew, a script no fixture font covered, or an input on which Mermaid itself failed.',
            },
          ]}
        />
      </MonoTableView>
      <p>
        Ferrigura draws differently from Mermaid on purpose: calmer type, edges that meet a node
        around its middle, color that follows a node&rsquo;s role.{' '}
        <Link to="/comparisons/renderers/">Compare all ten types across six renderers</Link>
        {' · '}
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
      bridge="How a drawing reads is one way to judge a renderer; where it runs is another."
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
        <MonoCards layout="two" className="fgr-cards">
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
