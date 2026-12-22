import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoAside,
  MonoAsides,
  MonoChapter,
  MonoCredit,
  MonoFigures,
  MonoTableView,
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
      <MonoTableView summary="Where it started: matching Mermaid">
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

/** When another renderer fits better, each leading to its comparison page. */
const alternatives = [
  {
    name: 'Mermaid',
    href: '/comparisons/mermaid/',
    fit: 'When you need every diagram type, the newest syntax first, or interactive diagrams in the browser.',
  },
  {
    name: 'Pele',
    href: '/comparisons/pele/',
    fit: 'When all 33 Mermaid types, speed in the browser and a small bundle matter most.',
  },
  {
    name: 'beautiful-mermaid',
    href: '/comparisons/beautiful-mermaid/',
    fit: 'When you want Shiki themes, or ASCII output for a terminal alongside SVG.',
  },
  {
    name: 'mmdr & merman',
    href: '/comparisons/overview/',
    fit: 'When you work in Rust and need more diagram types, or PNG as well as SVG.',
  },
];

export function Alternatives() {
  return (
    <MonoChapter
      id="alternatives"
      label="Alternatives"
      bridge="How a drawing reads is one way to judge a renderer; where it runs is another."
      title="Other ways to draw Mermaid diagrams."
      lead={
        <p>
          Ferrigura draws its ten types to standalone SVG with embedded fonts, and nothing else. It
          is not the right renderer for every project. These are the cases where another one fits
          better.
        </p>
      }
    >
      <div className="fgr-alternatives">
        <MonoAsides>
          {alternatives.map(({ name, href, fit }) => (
            <MonoAside key={name} label={name} links={<Link to={href}>How it differs</Link>}>
              <p>{fit}</p>
            </MonoAside>
          ))}
        </MonoAsides>
      </div>
      <p>
        <Link to="/comparisons/renderers/">See all ten types across six renderers</Link>
        {' · '}
        <Link to="/comparisons/overview/">Features, sizes and render times</Link>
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
      title="Diagrams for your documentation."
      lead={
        <p>
          Ardo, a documentation generator from the same family, can draw the Mermaid blocks in your
          Markdown while it builds the site. Readers get finished SVG and download no diagram
          renderer. The integration is optional.
        </p>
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
