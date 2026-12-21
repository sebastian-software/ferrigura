import type { CSSProperties, ReactNode } from 'ardo/react';

import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoAction,
  MonoActions,
  MonoCaption,
  MonoFacing,
  MonoFigures,
  MonoInstall,
  type MonoInstallProps,
  MonoProofs,
  MonoSheet,
  MonoTableView,
} from 'ferramenta-family/monografie';
import { opening } from 'ferramenta-family/photography/ferrigura';
import { WORKSHOP } from 'ferramenta-family/registry';

import coverage from '../data/coverage.json';
import samples from '../data/diagram-samples.json';
import schemeDark from '../data/diagrams/scheme-dark.svg?raw';
import schemeLight from '../data/diagrams/scheme-light.svg?raw';
import origin from '../data/origin.json';
import comparisons from '../data/renderer-comparison.json';
import { nodeVersion, rustVersion, version } from '../version';
import { HierarchySheets } from './hierarchy-specimens';
import { grouped, tool } from './homepage-data';
import { DiagramGallery, Drawing, Source, StartCards } from './homepage-specimens';

/* The homepage, top to bottom: the claim with real output, the facts that
   matter to someone who already writes Mermaid, the comparison, the three
   decisions behind the drawing, where it runs, what it covers, where it
   started, the alternatives and the way in. Every drawing is generated; see
   scripts/render-comparisons.mjs and scripts/render-diagram-samples.mjs. */

const guide = '/guide/getting-started/';

/** The three ways to install, shared by the opening and the closing section. */
const commands: MonoInstallProps['commands'] = [
  {
    value: 'node',
    label: 'Node.js',
    command: 'npm install @ferrigura/core',
    note: `Node.js ${nodeVersion} or newer. Downloads and verifies the default fonts on first use.`,
  },
  {
    value: 'rust',
    label: 'Rust',
    command: 'cargo add ferrigura',
    note: `Rust ${rustVersion} or newer. Reads local fonts only; register your own or reuse the CLI’s cache.`,
  },
  {
    value: 'cli',
    label: 'CLI',
    command: 'cargo install --locked ferrigura-cli',
    note: 'Downloads and verifies the default fonts on first use. Run ferrigura --help for options.',
  },
];

/* How often each diagram type is written: the Mermaid blocks with a known header in a sample of
   1,000 Markdown files from 705 public repositories on GitHub. */
const usage = { repositories: 705, diagrams: 1284, ofTheTen: 1262, flowcharts: 945 };
const share = Math.round((100 * usage.ofTheTen) / usage.diagrams);

/** One section of the page: a short head on the left edge, then its material. */
function Section({
  id,
  label,
  title,
  lead,
  children,
}: {
  id: string;
  label: string;
  title: ReactNode;
  lead?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="fgr-section" id={id} aria-labelledby={`${id}-title`}>
      <div className="mono-edition">
        <header className="fgr-section-head">
          <p className="mono-folio">{label}</p>
          <h2 id={`${id}-title`}>{title}</h2>
          {lead != null && <div className="fgr-section-lead">{lead}</div>}
        </header>
        {children}
      </div>
    </section>
  );
}

/** Inline style with the CSS custom properties a stylesheet reads. */
type CustomProperties = CSSProperties & Record<`--${string}`, string>;
const widthShare = (ratio: number): CustomProperties => ({ '--fgr-share': ratio.toFixed(4) });

const loop = (() => {
  const entry = comparisons.cycles.find(({ id }) => id === 'delivery-cycle');
  const mermaid = comparisons.renderers.find(({ id }) => id === 'mermaid13');
  if (entry?.results.mermaid13 == null || mermaid === undefined) {
    throw new Error('The opening needs the delivery cycle drawn by Mermaid 13');
  }
  return { entry, mermaid };
})();

/* The opening's drawings share one scale, which the figure sets in CSS from its own width:
   the widest drawing fills the column where that keeps the scale at 0.7 or more, otherwise
   the narrowest fills it, up to 0.7, and the widest scrolls sideways. Never above 1:1. */
function HeroDrawings() {
  const { entry, mermaid } = loop;
  const sides = [
    { id: 'mermaid13', name: mermaid.name, size: entry.results.mermaid13 },
    { id: 'ferrigura', name: 'Ferrigura', size: entry.results.ferrigura },
  ] as const;
  const widest = Math.max(...sides.map(({ size }) => size.width));
  const narrowest = Math.min(...sides.map(({ size }) => size.width));
  const scale: CustomProperties = {
    '--fgr-hero-widest': `${widest}px`,
    '--fgr-hero-ratio': (widest / narrowest).toFixed(4),
  };
  return (
    <figure className="fgr-hero-figure" style={scale}>
      {sides.map(({ id, name, size }) => {
        const file = `/renderer-comparison/${entry.fileBase}-${id}.svg`;
        const own = id === 'ferrigura';
        return (
          <div key={id} className={own ? 'fgr-hero-sheet fgr-hero-own' : 'fgr-hero-sheet'}>
            <p className="fgr-hero-sheet-head">
              <strong>{name}</strong>
              <a href={file} aria-label={`${size.width} × ${size.height}, open the ${name} SVG`}>
                {size.width} × {size.height}
              </a>
            </p>
            <div
              className="fgr-hero-paper"
              {...(own ? {} : { role: 'region', tabIndex: 0, 'aria-label': `${name} drawing` })}
            >
              <img
                src={file}
                alt={`${entry.description} Drawn by ${name}.`}
                width={size.width}
                height={size.height}
                style={widthShare(size.width / widest)}
                fetchPriority={own ? 'high' : 'auto'}
              />
            </div>
          </div>
        );
      })}
      <div className="fgr-hero-note">
        <MonoCaption>
          The same Mermaid text, drawn at one scale with each renderer&rsquo;s default settings. For
          this loop, Ferrigura&rsquo;s defaults pick its TALA layout. Where Mermaid&rsquo;s strip
          does not fit, it scrolls sideways at the same scale.{' '}
          <a href="#compare">Compare more examples&nbsp;↓</a>
        </MonoCaption>
        <MonoTableView summary="Show the Mermaid text">
          <Source label="The loop’s Mermaid text">{entry.source}</Source>
        </MonoTableView>
      </div>
    </figure>
  );
}

export function Hero() {
  return (
    <div className="fgr-hero">
      <div className="mono-edition">
        <div className="fgr-hero-copy">
          <p className="mono-folio">
            <strong>Ferrigura</strong> · <span className="fgr-version">v{version}</span> · Rust,
            Node.js and CLI
          </p>
          <h1>Same Mermaid. Calmer drawings. No browser.</h1>
          <p className="fgr-hero-lead">
            Ferrigura renders the Mermaid you already write to standalone SVG during your build,
            with its fonts embedded and one file for light and dark pages.
          </p>
        </div>
        <HeroDrawings />
        <div className="fgr-hero-install">
          <MonoInstall label="Install for" commands={commands} />
          <MonoActions>
            <MonoAction primary href={guide}>
              Render your first diagram
            </MonoAction>
            <Link to="/comparisons/renderers/">Compare all ten types&nbsp;→</Link>
          </MonoActions>
        </div>
      </div>
    </div>
  );
}

const facts = [
  {
    href: '#runtimes',
    title: 'No browser in the build',
    text: 'Rust draws the SVG. No headless Chromium in CI, and no diagram renderer shipped to your readers.',
  },
  {
    href: '#text',
    title: 'The fonts travel along',
    text: 'Each label is measured with the font it is drawn in, embedded in the file and kept as selectable text.',
  },
  {
    href: '#schemes',
    title: 'One file, light and dark',
    text: 'The automatic scheme follows the page’s color scheme, without a script.',
  },
  {
    href: '#types',
    title: `Ten types, about ${share}%`,
    text: `Of the ${grouped(usage.diagrams)} Mermaid diagrams in our sample of ${grouped(usage.repositories)} public repositories.*`,
  },
];

export function Facts() {
  return (
    <ul className="fgr-facts mono-edition" aria-label="What Ferrigura does differently">
      {facts.map((fact) => (
        <li key={fact.href}>
          <a href={fact.href}>
            <strong>{fact.title}</strong>
            <span>{fact.text}</span>
          </a>
        </li>
      ))}
    </ul>
  );
}

export function Difference() {
  return (
    <Section
      id="compare"
      label="Compare"
      title="Same text, side by side."
      lead={
        <p>
          Pick an example and a renderer. Both drawings come from the same unchanged Mermaid text,
          with each renderer&rsquo;s defaults and no layout hints. Decide which one you would rather
          put in front of your readers.
        </p>
      }
    >
      <HierarchySheets />
      <p className="fgr-section-links">
        <Link to="/comparisons/renderers/">All ten types across six renderers</Link>
        <Link to="/architecture/decisions/0023-the-default-rendering/">
          How the default rendering works
        </Link>
      </p>
    </Section>
  );
}

const flowchart = (() => {
  const entry = comparisons.gallery.find(({ id }) => id === 'flowchart');
  if (entry?.results.mermaid13 == null) throw new Error('Missing the gallery flowchart');
  return entry;
})();

/** The gallery's review flowchart by Mermaid 13 and by Ferrigura, each at most its own size. */
function FlowchartPair() {
  const sides = [
    { id: 'mermaid13', name: 'Mermaid 13', size: flowchart.results.mermaid13 },
    { id: 'ferrigura', name: 'Ferrigura', size: flowchart.results.ferrigura },
  ] as const;
  return (
    <figure className="fgr-reason-visual fgr-cycle-pair">
      {sides.map(({ id, name, size }) => (
        <div key={id} className="fgr-hero-sheet">
          <p className="fgr-hero-sheet-head">
            <strong>{name}</strong>
            <span>
              {size.width} × {size.height}
            </span>
          </p>
          <div className="fgr-hero-paper">
            <img
              src={`/renderer-comparison/${flowchart.fileBase}-${id}.svg`}
              alt={`${flowchart.description} Drawn by ${name}.`}
              width={size.width}
              height={size.height}
              loading="lazy"
            />
          </div>
        </div>
      ))}
      <MonoCaption>
        A review flowchart, each drawing at most its own size. Ferrigura keeps Draft to Live on one
        line, colors the decision and folds the request for changes back underneath.
      </MonoCaption>
    </figure>
  );
}

const kilobytes = (bytes: number) => `${(bytes / 1000).toFixed(1)} kB`;

/** What the flowchart file from the gallery carries. */
function FileProofs() {
  const { file } = samples;
  return (
    <figure className="fgr-reason-visual">
      <MonoProofs
        className="fgr-proofs"
        items={[
          { label: 'The whole file', value: kilobytes(file.bytes) },
          {
            label: `Embedded font data, ${file.fontFaces === 1 ? 'one face' : `${file.fontFaces} faces`}`,
            value: kilobytes(file.fontBytes),
          },
          { label: 'Labels as SVG text', value: file.textElements },
          { label: 'HTML inside the drawing', value: file.htmlElements || 'none' },
          { label: 'Scripts', value: file.scripts || 'none' },
          { label: 'A second render on the same build and target', value: 'the same bytes' },
        ]}
      />
      <MonoCaption>
        Counted in the gallery&rsquo;s flowchart, rendered by the npm package.
      </MonoCaption>
    </figure>
  );
}

/** The gallery's sequence diagram in the light and the dark scheme. */
function SchemePair() {
  const { schemes } = samples;
  return (
    <figure className="fgr-reason-visual fgr-pair">
      <MonoFacing>
        <MonoSheet label="Light" meta="colorScheme: 'light'">
          <Drawing svg={schemeLight} label={`${schemes.description} Light colors.`} />
        </MonoSheet>
        <MonoSheet label="Dark" meta="colorScheme: 'dark'" className="fgr-dark">
          <Drawing svg={schemeDark} label={`${schemes.description} Dark colors.`} />
        </MonoSheet>
      </MonoFacing>
      <MonoCaption>
        Both color sets are checked for contrast: 4.5 to 1 for text, 3 to 1 for lines. The dark
        drawing brings no ground of its own; it stands on the page behind it.
      </MonoCaption>
    </figure>
  );
}

function Reason({
  id,
  title,
  children,
  visual,
  links,
}: {
  id: string;
  title: string;
  children: ReactNode;
  visual: ReactNode;
  links: ReactNode;
}) {
  return (
    <article className="fgr-reason" id={id} aria-labelledby={`${id}-title`}>
      <div className="fgr-reason-text">
        <h3 id={`${id}-title`}>{title}</h3>
        {children}
        <p className="fgr-section-links">{links}</p>
      </div>
      {visual}
    </article>
  );
}

export function Reasons() {
  return (
    <Section
      id="why"
      label="How it draws"
      title="Three decisions behind a calmer drawing."
      lead={
        <p>
          Ferrigura reads Mermaid&rsquo;s syntax, then makes its own choices about where boxes go,
          how labels are set and which colors a reader&rsquo;s page gets.
        </p>
      }
    >
      <div className="fgr-reasons">
        <Reason
          id="layout-engines"
          title="Loops fold back instead of stretching out."
          visual={<FlowchartPair />}
          links={
            <>
              <Link to="/comparisons/feedback-loops/">Feedback loops in six renderers</Link>
              <Link to="/comparisons/elk-and-tala/">ELK and TALA compared</Link>
              <Link to="/guide/layout-engines/">Choose a layout engine</Link>
            </>
          }
        >
          <p>
            Ferrigura has two layout engines, ELK Layered and TALA. For a small feedback loop of
            four to eight steps it tries both and keeps TALA when TALA draws a compact grid with
            shorter routes, as for the loop at the top of this page. Choose an engine yourself to
            skip the comparison.
          </p>
          <p>
            Decisions sit between their branches, the main path reads straight through, and shapes
            with a conventional meaning, such as decisions and data stores, get a color of their
            own.
          </p>
        </Reason>
        <Reason
          id="text"
          title="The font is part of the drawing."
          visual={<FileProofs />}
          links={
            <>
              <Link to="/guide/fonts/">Prepare fonts for offline builds</Link>
              <Link to="/architecture/decisions/0010-text-measurement-and-fonts/">
                How labels are measured
              </Link>
            </>
          }
        >
          <p>
            Every box is sized around its label, so a label shown in another font no longer fits its
            box. Ferrigura measures each label with a real font file and embeds the glyphs it used.
            The drawing looks the same in every browser and viewer.
          </p>
          <p>
            Labels stay SVG text, never HTML: readers can select and copy them. Use your own fonts
            or the verified defaults, Lexica Ultralegible and Atkinson Hyperlegible Mono.
          </p>
        </Reason>
        <Reason
          id="schemes"
          title="One file for light and dark pages."
          visual={<SchemePair />}
          links={
            <Link to="/architecture/decisions/0011-themes-as-css-variables/">How themes work</Link>
          }
        >
          <p>
            Render with the automatic scheme and the SVG carries both palettes as CSS{' '}
            <code>light-dark()</code> colors, without a script. Inline in a page, it follows the
            page&rsquo;s <code>color-scheme</code>, so a theme toggle recolors it too. Opened on its
            own, it follows the reader&rsquo;s system setting.
          </p>
          <p>Prefer one scheme? Choose light or dark when you render.</p>
        </Reason>
      </div>
    </Section>
  );
}

export function Runtimes() {
  const ardo = tool.editorial?.notes.find(({ title }) => title.includes('documentation build'));
  return (
    <Section
      id="runtimes"
      label="Runs where you build"
      title="Node.js, Rust or the command line."
      lead={
        <p>
          One Rust engine ships as a native Node.js addon, a Rust crate and a command-line tool. The
          library and the addon return the SVG synchronously; the command line writes files or
          standard output. There is no browser or WebAssembly build.
        </p>
      }
    >
      <StartCards />
      <p className="fgr-section-note" id="family">
        Building documentation with Ardo? It can draw Mermaid blocks with Ferrigura while it builds
        the site, so the published pages carry finished SVG.{' '}
        {ardo !== undefined && <a href={ardo.href}>How Ardo enables it&nbsp;↗</a>}
      </p>
    </Section>
  );
}

export function Types() {
  return (
    <Section
      id="types"
      label="Coverage"
      title={`Ten types cover about ${share}% of the Mermaid we sampled.*`}
      lead={
        <p>
          Flowchart, sequence, class, state and ER diagrams, gantt, mindmap, pie, XY and quadrant
          charts, each read with Mermaid {coverage.mermaid} syntax. Text of another Mermaid type
          returns an error that names the type and lists the ten. Pick a type to see its text and
          its drawing.
        </p>
      }
    >
      <div id="example">
        <DiagramGallery />
      </div>
      <p className="fgr-footnote">
        * Our own count, made as carefully as we could, and not an official statistic. We took 1,000
        Markdown files with a Mermaid diagram from {grouped(usage.repositories)} public
        repositories, found with GitHub&rsquo;s code search. Of the {grouped(usage.diagrams)}{' '}
        diagrams whose type we could tell, {grouped(usage.ofTheTen)} are of these ten types, and{' '}
        {grouped(usage.flowcharts)} of those are flowcharts.
      </p>
      <p className="fgr-section-links">
        <Link to="/diagrams/overview/">Coverage and known gaps by type</Link>
        <Link to="/architecture/decisions/0024-a-fixed-list-of-diagram-types/">Why ten types</Link>
        <Link to="/architecture/size/">What each type adds to the package</Link>
      </p>
    </Section>
  );
}

export function Origin() {
  return (
    <Section
      id="checked"
      label="Origin"
      title="Learn the rules, then draw your own."
      lead={
        <p>
          Ferrigura began as a copy: the first goal was to draw exactly what Mermaid{' '}
          {origin.mermaid} draws. Once every type matched, it built a look of its own on that
          foundation, then dropped the copy. The parsers still read Mermaid as Mermaid does; the
          drawing is Ferrigura&rsquo;s own.
        </p>
      }
    >
      <div className="fgr-origin">
        <div>
          <h3>Where it started</h3>
          <p>A record of the match with Mermaid {origin.mermaid}. No check repeats it today.</p>
          <MonoFigures
            label={`The match with Mermaid ${origin.mermaid}, before Ferrigura drew its own look`}
            items={[
              { value: origin.types, label: 'Types matched' },
              {
                value: grouped(origin.agreed),
                label: `Drawings within ${origin.tolerance} pixels`,
                description: `Of ${grouped(origin.compared)} comparable drawings.`,
              },
              {
                value: grouped(origin.notCompared),
                label: 'Left out, each for a reason',
              },
            ]}
          />
        </div>
        <div>
          <h3>What is checked today</h3>
          <p>Every change to the drawing shows in review.</p>
          <MonoFigures
            label="What is checked today"
            items={[
              {
                value: grouped(coverage.parsed),
                label: 'Inputs read as Mermaid reads them',
              },
              { value: grouped(coverage.specs), label: 'Ported Mermaid specs' },
              { value: grouped(coverage.pinned), label: 'Drawings pinned by snapshots' },
            ]}
          />
        </div>
      </div>
      <p className="fgr-section-links">
        <Link to="/diagrams/overview/">The checks for each type</Link>
        <Link to="/architecture/decisions/0015-differential-testing/">How the checks work</Link>
      </p>
    </Section>
  );
}

const alternatives = [
  {
    name: 'Mermaid',
    page: '/comparisons/mermaid/',
    fit: 'The original. Choose it for every diagram type, the newest syntax first, or interactive diagrams with callbacks and tooltips.',
  },
  {
    name: 'Pele',
    page: '/comparisons/pele/',
    fit: 'A zero-dependency TypeScript renderer by Obsidian for all 33 Mermaid 12 types, when a small bundle in any JavaScript runtime matters most.',
  },
  {
    name: 'beautiful-mermaid',
    page: '/comparisons/beautiful-mermaid/',
    fit: 'Pure TypeScript with Shiki themes and ASCII output for the terminal; it draws six of Ferrigura’s ten types.',
  },
  {
    name: 'mmdr and merman',
    page: '/comparisons/mmdr/',
    fit: 'Headless Rust renderers with more diagram types and PNG, PDF or ASCII output.',
  },
];

export function Alternatives() {
  return (
    <Section
      id="alternatives"
      label="Alternatives"
      title="When another renderer fits better."
      lead={
        <p>
          Ferrigura draws ten types and writes SVG only. If your project needs something else, one
          of these may serve it better.
        </p>
      }
    >
      <dl className="fgr-alternatives">
        {alternatives.map((entry) => (
          <div key={entry.name}>
            <dt>
              <Link to={entry.page}>{entry.name}</Link>
            </dt>
            <dd>{entry.fit}</dd>
          </div>
        ))}
      </dl>
      <p className="fgr-section-links">
        <Link to="/comparisons/overview/">Choosing a renderer</Link>
      </p>
    </Section>
  );
}

export function Close() {
  return (
    <section className="fgr-section fgr-close" id="install" aria-labelledby="install-title">
      <div className="mono-edition">
        <div className="fgr-close-copy">
          <p className="mono-folio">Get started</p>
          <h2 id="install-title">Render your first diagram.</h2>
          <p id="start">
            Take a Mermaid block from your README. Save it as a .mmd file for the command line, or
            pass the text straight to the renderer in Node.js or Rust.
          </p>
          <MonoInstall label="Installation command" commands={commands} />
          <MonoActions>
            <MonoAction primary href={guide}>
              Read the getting-started guide
            </MonoAction>
          </MonoActions>
          <p className="fgr-section-links">
            <Link to="/reference/npm/">Node.js API</Link>
            <Link to="/guide/getting-started/#use-the-rust-library">Rust guide</Link>
            <a href="https://crates.io/crates/ferrigura">crates.io&nbsp;↗</a>
            <a href="https://www.npmjs.com/package/@ferrigura/core">npm&nbsp;↗</a>
            <a href={tool.repo}>GitHub&nbsp;↗</a>
            <a href={WORKSHOP.consulting}>Integration and support&nbsp;↗</a>
          </p>
        </div>
        <img
          className="fgr-close-photo"
          src={opening.src}
          srcSet={`${opening.small} 960w, ${opening.src} 2160w`}
          sizes="(max-width: 900px) 90vw, 40vw"
          width={2160}
          height={1215}
          alt={opening.alt}
          loading="lazy"
        />
      </div>
      <p className="fgr-credit mono-edition">
        Mermaid was created by Knut Sveidqvist and is maintained by the Mermaid contributors.
        Ferrigura retains their license and copyright notice. Its core is MIT-licensed. The ELK port
        is under EPL-2.0 and the TALA port of D2&rsquo;s layout engine is under MPL-2.0. Made by{' '}
        {WORKSHOP.name} in {WORKSHOP.place}.
      </p>
    </section>
  );
}
