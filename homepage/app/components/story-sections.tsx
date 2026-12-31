import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoCapabilityGrid,
  MonoChapter,
  MonoCredit,
  MonoFacing,
  MonoLayerStack,
  MonoSheet,
  MonoSpread,
} from 'ferramenta-family/monografie';
import { draft, type as lettering, light, route } from 'ferramenta-family/photography/ferrigura';

import benchmark from '../data/benchmark.json';
import coverage from '../data/coverage.json';
import samples from '../data/diagram-samples.json';
import comparisons from '../data/renderer-comparison.json';
import { BenchmarkRace } from './benchmark-race';
import { DiagramWorkbench } from './diagram-workbench';
import { FoundrySource } from './foundry-source';
import { grouped } from './homepage-data';
import { OpeningSpecimen } from './opening-specimen';
import { SchemeSheets } from './scheme-sheets';
import { Size } from './size';

/* The homepage from the first drawing to its colors: the specimen, the overview, the evidence,
   the layers and the diagram types. */

export function Explainer() {
  return (
    <MonoChapter
      id="example"
      label="From text to SVG"
      title="Change one line. The diagram follows."
      photo={{ ...draft, position: 'right' }}
      lead={
        <>
          <p>
            A diagram exported from a drawing tool falls behind the process it describes. In Mermaid
            it is plain text, so it changes in the same pull request as the code, and the reviewer
            reads the change as a diff.
          </p>
          <p>
            Ferrigura turns that text into a finished SVG while your build runs. Your readers
            download no diagram renderer.
          </p>
        </>
      }
    >
      <OpeningSpecimen />
    </MonoChapter>
  );
}

/** The overview's cards; every number comes from the checked-in data. */
const capabilities = [
  {
    tag: 'Coverage',
    title: 'Twelve Mermaid types',
    summary:
      'Flowchart, sequence, class, state and ER diagrams, gantt charts, mindmaps, JSON and YAML documents, and XY, pie and quadrant charts.',
    meta: 'See all twelve',
    href: '#types',
  },
  {
    tag: 'Speed',
    title: 'A fraction of a millisecond',
    summary: `The median diagram renders in ${benchmark.median.ferrigura} ms through a reused renderer, fonts embedded.`,
    meta: `${benchmark.inputs} diagrams timed`,
    href: '#performance',
  },
  {
    tag: 'Fonts',
    title: 'Lettering included',
    summary:
      'Labels are measured with real font files, and the glyphs they use travel inside the SVG.',
    meta: 'Selectable text',
    href: '#text',
  },
  {
    tag: 'Layout',
    title: 'Paths you can follow',
    summary:
      'Boxes line up along the main path, decisions sit between their branches, and small loops fold.',
    meta: 'ELK Layered and TALA',
    href: '#visual-hierarchy',
  },
  {
    tag: 'Color',
    title: 'Light and dark in one file',
    summary:
      'The automatic scheme writes both palettes into a single SVG that follows the page around it.',
    meta: 'No script, no second file',
    href: '#schemes',
  },
  {
    tag: 'Checks',
    title: 'Reads Mermaid like Mermaid',
    summary: `Recorded inputs parse into the structure Mermaid ${coverage.mermaid} gives them, or are rejected as Mermaid rejects them.`,
    meta: `${grouped(coverage.parsed)} inputs`,
    href: '#checked',
  },
];

export function Overview() {
  return (
    <MonoChapter
      id="capabilities"
      label="Overview"
      title="Everything a diagram needs, in one engine."
      lead={
        <p>
          Parsing, type, layout and color all happen in Rust, in one call. Start with the part you
          care about most.
        </p>
      }
    >
      <MonoCapabilityGrid items={capabilities} />
    </MonoChapter>
  );
}

export function Performance() {
  const { median } = benchmark;
  return (
    <MonoChapter
      id="performance"
      label="Performance"
      tone="steel"
      title={`${median.ferrigura} ms a diagram, and no browser to start.`}
      lead={
        <p>
          In our benchmark, the median diagram took Mermaid in Chromium about{' '}
          {Math.round(median.mermaid / median.ferrigura)} times as long as Ferrigura. Pele, a small
          JavaScript renderer, was faster still: it estimates text widths where Ferrigura shapes the
          text and embeds the font.
        </p>
      }
    >
      <BenchmarkRace />
    </MonoChapter>
  );
}

export function Text() {
  return (
    <MonoChapter
      id="text"
      label="Typography"
      title="The font is part of the drawing."
      photo={{ ...lettering, position: 'right' }}
      lead={
        <>
          <p>
            Every box in a diagram is sized around its label. If a viewer later shows that label in
            another font, the text no longer fits the box it was measured for.
          </p>
          <p>
            Ferrigura measures each label with a real font file and embeds the glyphs it used, so
            the reader sees the font the layout was made for.
          </p>
        </>
      }
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>Measured, then embedded</h3>
          <p>
            Register your own fonts or use the verified defaults, Lexica Ultralegible and Atkinson
            Hyperlegible Mono. Each SVG carries a subset with only the glyphs its labels need. If
            your page already serves the same fonts, leave the data out.
          </p>
          <Link to="/guide/fonts/">Choose and embed fonts</Link>
        </div>
        <div>
          <h3>Words stay words</h3>
          <p>
            Labels are SVG text, never outlines or embedded HTML. Inline the drawing and a reader
            can select “Links resolve?” and paste it into a bug report.
          </p>
          <Link to="/architecture/decisions/0010-text-measurement-and-fonts/">
            How labels are measured
          </Link>
        </div>
      </MonoSpread>
      <figure className="mono-wide fgr-single">
        <MonoSheet label="The decision’s label, as it stands in the file" meta="release.svg">
          <FoundrySource label="The markup of the Links resolve? label">
            {samples.file.label}
          </FoundrySource>
        </MonoSheet>
      </figure>
    </MonoChapter>
  );
}

export function Pipeline() {
  return (
    <MonoChapter
      id="architecture"
      label="Architecture"
      title="Four layers from Mermaid text to SVG."
      lead={
        <p>
          Each layer is written in Rust and runs in your process. The library starts no browser and
          no JavaScript engine, and it makes no network request.
        </p>
      }
    >
      <MonoLayerStack
        label="Ferrigura’s rendering pipeline"
        layers={[
          {
            code: 'L1',
            role: 'Read',
            title: 'Hand-written Mermaid parsers',
            metric: grouped(coverage.parsed),
            status: `inputs read like Mermaid ${coverage.mermaid}`,
            chips: [
              'One parser per type',
              'Front matter and directives',
              'Ferroni for regular expressions',
              'Errors that name the type',
            ],
            tone: 'core',
          },
          {
            code: 'L2',
            role: 'Measure',
            title: 'Font shaping and text measurement',
            metric: '1/64 px',
            status: 'width agreement with Chromium',
            chips: [
              'HarfRust shaping',
              'Kerning and ligatures',
              'Fallback per character',
              'Your TTF and OTF files',
            ],
            tone: 'standard',
          },
          {
            code: 'L3',
            role: 'Arrange',
            title: 'Layout engines for graphs, trees and charts',
            metric: '4 engines',
            status: 'plus layouts of its own',
            chips: ['ELK Layered', 'TALA', 'cose-bilkent', 'Tidy tree', 'Sequence, gantt, charts'],
            tone: 'optional',
          },
          {
            code: 'L4',
            role: 'Deliver',
            title: 'Standalone SVG for your build',
            metric: '1 file',
            status: 'no script, no HTML',
            chips: [
              'Embedded glyph subsets',
              'Rust crate',
              'Node.js addon',
              'Command line',
              'Ardo and Ferromark integrations',
            ],
            tone: 'ecosystem',
          },
        ]}
        footerText="Widths agree with Chromium within its rounding of 1/64 pixel, checked in Chromium on macOS."
        footerActions={<Link to="/architecture/overview/">Read the architecture →</Link>}
      />
    </MonoChapter>
  );
}

/* How often each diagram type is written: the Mermaid blocks with a known header in a sample of
   1,000 Markdown files from 705 public repositories on GitHub. */
const usage = { repositories: 705, diagrams: 1284, ofTheTen: 1262, flowcharts: 945 };

/** Which diagram types Ferrigura draws, and why it draws these and no others. */
export function Types() {
  const share = Math.round((100 * usage.ofTheTen) / usage.diagrams);
  return (
    <MonoChapter
      id="types"
      label="Coverage"
      title={
        <>
          The <em>{coverage.types.length}</em> types Ferrigura draws.
        </>
      }
      lead={
        <p>
          We counted Mermaid diagrams in public GitHub repositories, and all of these types but JSON
          and YAML covered about {share}% of them.* Those two draw a document as it is. Text of any
          other Mermaid type returns an error that names the type and lists the supported ones.
        </p>
      }
    >
      <DiagramWorkbench />
      <p>
        The Node.js addon with every type but JSON and YAML is <Size of="all" />.{' '}
        <Link to="/architecture/size/">What each type adds</Link>
        {' · '}
        <Link to="/architecture/decisions/0024-a-fixed-list-of-diagram-types/">
          Why these types
        </Link>
        {' · '}
        <Link to="/diagrams/overview/">Coverage and known gaps</Link>
      </p>
      <p className="fgr-footnote">
        * Our own count, not an official statistic. We took 1,000 Markdown files with a Mermaid
        diagram from {grouped(usage.repositories)} public repositories, found with GitHub&rsquo;s
        code search. Of the {grouped(usage.diagrams)} diagrams whose type we could tell,{' '}
        {grouped(usage.ofTheTen)} are of these types, and {grouped(usage.flowcharts)} of those are
        flowcharts.
      </p>
    </MonoChapter>
  );
}

const paths = [
  { label: 'A decision and its branches', example: exampleOf(comparisons.hierarchy, 'decision') },
  { label: 'A loop in two rows', example: exampleOf(comparisons.cycles, 'delivery-cycle') },
];

function exampleOf<Example extends { id: string }>(examples: Example[], id: string): Example {
  const example = examples.find((entry) => entry.id === id);
  if (example === undefined) throw new Error(`No ${id} in the renderer comparison`);
  return example;
}

/** One small drawing under each of the chapter's two claims; other renderers have their own page. */
function PathDrawings() {
  return (
    <figure className="mono-wide">
      <MonoFacing>
        {paths.map(({ label, example }) => (
          <MonoSheet key={example.id} label={label} className="fgr-sheet-paper">
            <div className="fgr-compare-paper">
              <img
                className="fgr-compare-drawing"
                src={`/renderer-comparison/${example.fileBase}-ferrigura.svg`}
                alt={`${example.description} Drawn by Ferrigura.`}
                width={example.results.ferrigura.width}
                height={example.results.ferrigura.height}
                loading="lazy"
              />
            </div>
          </MonoSheet>
        ))}
      </MonoFacing>
    </figure>
  );
}

export function VisualHierarchy() {
  return (
    <MonoChapter
      id="visual-hierarchy"
      label="Visual hierarchy"
      title="The main path reads straight through."
      photo={{ ...route, position: 'left' }}
      lead={
        <>
          <p>
            Readers take small details in a diagram as meaning. A tiny bend between two steps can
            look like a turn in the process.
          </p>
          <p>
            Ferrigura gives its layout engines its own measures: room for the arrows, boxes that
            line up, and a color for decisions and data stores.
          </p>
        </>
      }
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>Decisions between their branches</h3>
          <p>
            A decision sits centered over the paths it opens, and the point where they meet again
            lines up below it. Labels stand in gaps along the arrows.
          </p>
          <Link to="/architecture/decisions/0023-the-default-rendering/">
            How the default rendering works
          </Link>
        </div>
        <div id="layout-engines">
          <h3>Loops that fold</h3>
          <p>
            For small feedback loops, Ferrigura tries ELK Layered and TALA and keeps TALA when it
            finds a compact grid with shorter routes. In Rust, this needs the <code>tala</code>{' '}
            feature.
          </p>
          <Link to="/guide/layout-engines/">Choose a layout engine</Link>
        </div>
      </MonoSpread>
      <PathDrawings />
      <MonoCredit>
        <Link to="/comparisons/visual-hierarchy/">Compare six renderers</Link>
        {' · '}
        <Link to="/comparisons/feedback-loops/">Compare feedback loops</Link>
        {' · '}
        <Link to="/comparisons/elk-and-tala/">Compare ELK and TALA</Link>
      </MonoCredit>
    </MonoChapter>
  );
}

export function Schemes() {
  return (
    <MonoChapter
      id="schemes"
      label="Color"
      title="One file for day and night."
      photo={{ ...light, position: 'right' }}
      lead={
        <>
          <p>
            A diagram drawn for a white page glares on a dark one, and two files per diagram mean
            extra markup everywhere.
          </p>
          <p>
            With the automatic scheme, one SVG carries both palettes as CSS{' '}
            <code>light-dark()</code> colors. Inline in a page it follows your theme switch. Opened
            on its own, it follows the reader&rsquo;s system.
          </p>
        </>
      }
    >
      <SchemeSheets />
      <p>
        The XY and quadrant charts take one palette per render, light or dark; the other eight types
        carry both. Viewers without CSS variables still find the colors on the elements.{' '}
        <Link to="/architecture/decisions/0011-themes-as-css-variables/">How themes work</Link>
      </p>
    </MonoChapter>
  );
}
