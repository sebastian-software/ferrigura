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
      bridge="Compat aims for Mermaid’s geometry; the test lab measures how close it comes."
      title="How close is close?"
      photo={{ ...check, position: 'right' }}
      lead={
        <>
          <p>
            &ldquo;Looks like Mermaid&rdquo; is hard to check by eye. Two drawings can look alike
            and still put a box or an edge point in different places, and a parser can accept a line
            that Mermaid would reject.
          </p>
          <p>
            The renderer itself runs without a browser. The test lab compares it with a pinned
            Mermaid {coverage.mermaid} reference in two steps: first whether both parsers read an
            input the same way, then, with <code>compat</code>, whether Ferrigura&rsquo;s drawing
            matches the one Mermaid draws in Chromium. The figures below come from the latest runs.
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
            description: (
              <>
                {`Of ${grouped(coverage.compared)} comparable drawings with `}
                <code>compat</code>. The harness checks boxes, positions, edge points and text.
              </>
            ),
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
        To judge with your own eyes, nine everyday diagrams stand{' '}
        <Link to="/comparisons/side-by-side/">side by side with Mermaid&rsquo;s drawings</Link>.{' '}
        <Link to="/diagrams/overview/">The checks for each type</Link>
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
            Ferrigura draws its ten supported types to standalone SVG with embedded fonts, in its
            own look or in Mermaid&rsquo;s geometry, from Rust, the command line or Node.js. It
            writes SVG only. Each card below says when another renderer is the better choice.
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
