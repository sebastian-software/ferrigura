import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoCaption,
  MonoChapter,
  MonoFacing,
  MonoSheet,
  MonoTableView,
} from 'ferramenta-family/monografie';

import comparison from '../data/layout-comparison.json';
import { CycleComparison } from './cycle-comparison';
import { Source } from './homepage-specimens';

type Sample = (typeof comparison.examples)[number];
type ViewBox = { width: number; height: number };

const asset = (id: string, suffix: string) => `/layout-comparison/${id}${suffix}`;

/** A drawing much wider than tall is unreadable in half a column, so its pair stands stacked. */
const isWide = ({ width, height }: ViewBox) => width > 600 && width / height > 2.2;

function LayoutPair({ sample }: { sample: Sample }) {
  const stacked = isWide(sample.elk) || isWide(sample.tala);
  return (
    <figure
      className={`mono-wide fgr-pair fgr-layout-pair${stacked ? ' fgr-stacked' : ''}`}
      data-layout={sample.id}
    >
      <MonoFacing>
        {[
          { engine: 'elk', label: 'ELK Layered', fileLabel: 'ELK', size: sample.elk },
          { engine: 'tala', label: 'TALA in Rust', fileLabel: 'TALA', size: sample.tala },
        ].map(({ engine, label: name, fileLabel, size }) => {
          const svg = asset(sample.id, `-${engine}.svg`);
          return (
            <MonoSheet key={engine} label={name} className="fgr-sheet-paper">
              <img
                className="fgr-layout-drawing"
                src={svg}
                alt={`${sample.title}, laid out with ${name}`}
                width={size.width}
                height={size.height}
                loading="lazy"
              />
              <p className="fgr-open">
                <a href={svg}>Open the {fileLabel} SVG</a>
              </p>
            </MonoSheet>
          );
        })}
      </MonoFacing>
      <MonoCaption>
        {sample.title}. {sample.nodes} {sample.nodes === 1 ? 'node' : 'nodes'}, {sample.edges}{' '}
        {sample.edges === 1 ? 'edge' : 'edges'}
        {sample.groups === 0
          ? ''
          : `, ${sample.groups} ${sample.groups === 1 ? 'group' : 'groups'}`}
        . Ferrigura paints both SVGs from the same Mermaid source.
      </MonoCaption>
      <MonoTableView summary="Show the Mermaid source">
        <Source label={`${sample.title} Mermaid source`}>{sample.source}</Source>
        <p className="fgr-open">
          <a href={asset(sample.id, '.mmd')}>Open the Mermaid source file</a>
        </p>
      </MonoTableView>
    </figure>
  );
}

const metrics = [
  ['bends', 'Route bends'],
  ['crossings', 'Route crossings'],
  ['length', 'Total route length'],
  ['nodeOverlaps', 'Node overlaps'],
  ['labelOverlaps', 'Edge-label overlaps'],
  ['resizedNodes', 'Resized nodes'],
] as const;

const dimensions = ({ width, height }: ViewBox) => `${width} × ${height}`;
const area = ({ width, height }: ViewBox) => (width * height).toLocaleString('en-US');

function LayoutMetrics({ sample }: { sample: Sample }) {
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- A scrollable table needs focus.
    <div
      className="fgr-table fgr-layout-metrics"
      role="region"
      aria-label={`${sample.title} layout measurements`}
      tabIndex={0}
    >
      <table className="mono-table">
        <thead>
          <tr>
            <th scope="col">Geometry</th>
            <th scope="col" className="mono-num">
              ELK
            </th>
            <th scope="col" className="mono-num">
              TALA
            </th>
          </tr>
        </thead>
        <tbody>
          {metrics.map(([key, label]) => (
            <tr key={key}>
              <th scope="row">{label}</th>
              <td className="mono-num">{sample.elk[key].toLocaleString('en-US')}</td>
              <td className="mono-num">{sample.tala[key].toLocaleString('en-US')}</td>
            </tr>
          ))}
          <tr>
            <th scope="row">SVG view box</th>
            <td className="mono-num">{dimensions(sample.elk)}</td>
            <td className="mono-num">{dimensions(sample.tala)}</td>
          </tr>
          <tr>
            <th scope="row">Approximate view-box area</th>
            <td className="mono-num">{area(sample.elk)}</td>
            <td className="mono-num">{area(sample.tala)}</td>
          </tr>
        </tbody>
      </table>
    </div>
  );
}

export function LayoutExample({ id }: { id: string }) {
  const sample = comparison.examples.find((example) => example.id === id);
  if (!sample) throw new Error(`No layout comparison for ${id}`);
  return (
    <>
      <LayoutPair sample={sample} />
      <LayoutMetrics sample={sample} />
    </>
  );
}

export function HomepageLayouts() {
  return (
    <MonoChapter
      id="layout-engines"
      label="Layout engines"
      bridge="The layout matters most where an arrow has to turn back."
      title="Where does the feedback go?"
      lead={
        <>
          <p>
            A delivery process has a way back. A failed test returns work to planning, and so does a
            problem in production. A layout that puts every step in one line has to draw those
            returns as long arrows across the whole drawing.
          </p>
          <p>
            For small loops of four to eight steps, Ferrigura lays the flowchart out with two
            engines, ELK Layered and TALA, and keeps TALA when it draws a compact grid with shorter
            routes. The comparison costs extra render time; choose an engine yourself to skip it. In
            Rust, it needs the <code>tala</code> feature.
          </p>
        </>
      }
    >
      <p>
        Mermaid 12, Mermaid 13, Pele, beautiful-mermaid and mmdr all put the six steps in one row.
        Ferrigura selects TALA and keeps Plan, Code and Build together on the first row. Follow the
        arrows back from Test to see where the two paths diverge.
      </p>
      <CycleComparison id="delivery-cycle" />
      <p>
        <Link to="/comparisons/feedback-loops/">Compare all six renderers on feedback loops</Link>
        {' · '}
        <Link to="/comparisons/renderers/">Compare all ten diagram types</Link>
        {' · '}
        <Link to="/comparisons/elk-and-tala/">Compare ELK and TALA</Link>
        {' · '}
        <Link to="/guide/layout-engines/">Choose a layout engine</Link>
      </p>
    </MonoChapter>
  );
}
