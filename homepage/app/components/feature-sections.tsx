import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoCard,
  MonoCards,
  MonoChapter,
  MonoEcosystemFinale,
  MonoFigures,
  MonoSpread,
  MonoVerdict,
  MonoWide,
} from 'ferramenta-family/monografie';
import { check } from 'ferramenta-family/photography/ferrigura';

import coverage from '../data/coverage.json';
import origin from '../data/origin.json';
import { CoverageChecks } from './coverage-checks';
import { grouped } from './homepage-data';
import { RuntimeStage } from './runtime-stage';

/* The homepage's later chapters: where Ferrigura started and what is checked
   today, the three ways in, the alternatives and the light closing band. */

export function Checked() {
  return (
    <MonoChapter
      id="checked"
      label="Origin"
      title="It learned Mermaid by matching it."
      photo={{ ...check, position: 'left' }}
      lead={
        <>
          <p>
            Ferrigura began as a copy of Mermaid {origin.mermaid}: the same parse, the same layout,
            the same boxes, edge points and text.
          </p>
          <p>
            Once every type matched, it got a look of its own and dropped the copy. The parsers
            still hold to Mermaid&rsquo;s syntax. Only the drawing went its own way.
          </p>
        </>
      }
    >
      <div className="fgr-part">
        <h3>Where it started</h3>
        <p>
          These figures are a record of the match from before the new look. No check repeats them
          today.
        </p>
      </div>
      <MonoFigures
        label={`The match with Mermaid ${origin.mermaid}, before Ferrigura drew its own look`}
        items={[
          {
            value: origin.types,
            label: 'Types matched',
            description: 'Every type Ferrigura draws, from the flowchart to the quadrant chart.',
          },
          {
            value: grouped(origin.agreed),
            label: `Drawings within ${origin.tolerance} pixels`,
            description: `Of ${grouped(origin.compared)} comparable drawings. Boxes, positions, edge points and text agreed in every one.`,
          },
          {
            value: grouped(origin.notCompared),
            label: 'Left out, each for a reason',
            description:
              'A hand-drawn look Ferrigura never drew, a script no fixture font covered, or an input on which Mermaid itself failed.',
          },
        ]}
      />
      <div className="fgr-part">
        <h3>What is checked today</h3>
        <p>
          Browser font checks, layout corpora and pixel diffs of each pull request run beside these.
        </p>
      </div>
      <MonoFigures
        label="What is checked today"
        items={[
          {
            value: grouped(coverage.parsed),
            label: 'Inputs read as Mermaid reads them',
            description:
              'From Mermaid’s tests, documentation examples and project fixtures, parsed into the same structure or rejected alike.',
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
              'Snapshots fix the output of every fixture, so a changed drawing shows in review.',
          },
        ]}
      />
      <CoverageChecks />
    </MonoChapter>
  );
}

export function Runtimes() {
  return (
    <MonoChapter
      id="runtimes"
      label="Runtimes"
      title="Runs where your build runs."
      lead={
        <p>
          One Rust engine ships as a crate, a native Node.js addon and a command-line tool. There is
          no browser to install in CI and no WebAssembly to load.
        </p>
      }
    >
      <RuntimeStage />
      <MonoSpread layout="balanced">
        <div>
          <h3>The same bytes every time</h3>
          <p>
            Keep the build, target, text, options and fonts fixed, and the SVG stays the same byte
            for byte. Build caches hit and diffs stay quiet. A gantt chart that reads the clock also
            needs a fixed <code>now</code>.
          </p>
          <Link to="/architecture/decisions/0018-deterministic-output/">
            What makes a render repeatable
          </Link>
        </div>
        <div>
          <h3>Offline when you need it</h3>
          <p>
            Node.js and the command line fetch the default fonts once, verify them and reuse the
            cache. Set <code>FERRIGURA_OFFLINE=1</code> to prevent downloads. Your diagram text
            never leaves the machine.
          </p>
          <Link to="/guide/fonts/">Prepare fonts for offline builds</Link>
        </div>
      </MonoSpread>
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
      'Supports six of Ferrigura’s twelve types (no gantt, mindmap, JSON, YAML, pie or quadrant) and relies on external/system web fonts.',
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
      title="When another renderer fits better."
      lead={
        <p>
          Ferrigura draws twelve types and writes SVG only. If you need every Mermaid type, a
          browser runtime or PNG output, one of these is the better choice.
        </p>
      }
    >
      <MonoWide className="fgr-cards">
        <MonoCards layout="two">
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
        See ten diagram types drawn side by side across all six renderers, or inspect measured sizes
        and render times. <Link to="/comparisons/renderers/">Visual comparison (10 types)</Link>
        {' · '}
        <Link to="/comparisons/overview/">Feature &amp; benchmark overview</Link>
      </p>
    </MonoChapter>
  );
}

export function Finale() {
  return (
    <MonoEcosystemFinale
      id="family"
      product="ferrigura"
      title="Mermaid wrote the language. Ferrigura draws it."
      lead={
        <p>
          Mermaid made diagrams something you can type. Ferrigura gives that text a native home in
          documentation builds, next to the other engines from the same workshop.
        </p>
      }
      provenance={
        <MonoSpread layout="balanced">
          <div>
            <h3>Built on Mermaid</h3>
            <p>
              <a href="https://github.com/mermaid-js/mermaid">Mermaid</a> was created by Knut
              Sveidqvist and is maintained by the Mermaid contributors. Ferrigura is a port and
              retains their license and copyright notice. Its core is MIT-licensed. The ELK port is
              under EPL-2.0 and the TALA port of D2’s layout engine is under MPL-2.0.
            </p>
            <a href="https://github.com/sebastian-software/ferrigura#license-and-credits">
              Licenses and credits
            </a>
          </div>
          <div>
            <h3>Diagrams for your documentation</h3>
            <p>
              <a href="https://ardo-docs.dev">Ardo</a>, our documentation framework, can draw
              Mermaid blocks with Ferrigura while it builds a site, so the published pages carry
              finished SVG. <a href="https://ferromark.dev">Ferromark</a>, our Markdown engine,
              offers the same for the code blocks it parses. Both integrations are optional.
            </p>
            <a href="https://github.com/sebastian-software/ferromark/blob/main/docs/ferrigura.md">
              Use Ferrigura with Ferromark
            </a>
          </div>
        </MonoSpread>
      }
    />
  );
}
