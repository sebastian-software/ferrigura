import { useState } from 'ardo/react';
import {
  MonoCaption,
  MonoFacing,
  MonoSegmented,
  MonoSheet,
  MonoTableView,
} from 'ferramenta-family/monografie';

import comparisons from '../data/renderer-comparison.json';
import { Source } from './homepage-specimens';

type RendererId = 'beautiful-mermaid' | 'ferrigura' | 'mermaid12' | 'mermaid13' | 'mmdr' | 'pele';
type CompetitorId = Exclude<RendererId, 'ferrigura'>;
type Entry = (typeof comparisons.gallery)[number];
type Renderer = Omit<(typeof comparisons.renderers)[number], 'id'> & { id: RendererId };
type Size = { width: number; height: number };

const rendererIds = new Set<string>([
  'ferrigura',
  'mermaid12',
  'mermaid13',
  'pele',
  'beautiful-mermaid',
  'mmdr',
]);
const isRendererId = (value: string): value is RendererId => rendererIds.has(value);
const isCompetitorId = (value: string): value is CompetitorId =>
  isRendererId(value) && value !== 'ferrigura';
const allRenderers: Renderer[] = comparisons.renderers.filter((entry): entry is Renderer =>
  isRendererId(entry.id)
);
const competitors = allRenderers.filter(
  (entry): entry is Renderer & { id: CompetitorId } => entry.id !== 'ferrigura'
);
const resultFor = (entry: Entry, id: RendererId): null | Size => entry.results[id];
const isWide = (entry: Entry) =>
  entry.results.ferrigura.width / entry.results.ferrigura.height > 2.2;

function UnsupportedNote({ name, label }: { name: string; label: string }) {
  return (
    <div className="fgr-renderer-empty">
      <p>
        {name} does not support {label.toLowerCase()} diagrams.
      </p>
    </div>
  );
}

function RendererCard({ entry, renderer }: { entry: Entry; renderer: Renderer }) {
  const result = resultFor(entry, renderer.id);
  const featured = renderer.id === 'ferrigura';
  if (result === null) {
    return (
      <div className="fgr-renderer-card fgr-renderer-unsupported">
        <div className="fgr-renderer-head">
          <strong>{renderer.name}</strong>
          <span className="fgr-renderer-meta">Not supported</span>
        </div>
        <UnsupportedNote name={renderer.name} label={entry.label} />
      </div>
    );
  }
  const file = `/renderer-comparison/${entry.fileBase}-${renderer.id}.svg`;
  return (
    <div className={featured ? 'fgr-renderer-card fgr-renderer-featured' : 'fgr-renderer-card'}>
      <div className="fgr-renderer-head">
        <strong>{renderer.name}</strong>
        <a
          className="fgr-renderer-meta"
          href={file}
          aria-label={`${result.width} × ${result.height} ↗ Open the ${renderer.name} SVG`}
        >
          {result.width} × {result.height} ↗
        </a>
      </div>
      <div className="fgr-renderer-paper">
        <img
          src={file}
          alt={`${entry.label} rendered by ${renderer.name}`}
          width={result.width}
          height={result.height}
          loading="lazy"
        />
      </div>
    </div>
  );
}

function PairSheet({ entry, renderer }: { entry: Entry; renderer: Renderer }) {
  const result = resultFor(entry, renderer.id);
  const featured = renderer.id === 'ferrigura';
  if (result === null) {
    return (
      <MonoSheet label={renderer.name} meta="Not supported" className="fgr-sheet-paper">
        <UnsupportedNote name={renderer.name} label={entry.label} />
      </MonoSheet>
    );
  }
  const file = `/renderer-comparison/${entry.fileBase}-${renderer.id}.svg`;
  return (
    <MonoSheet
      label={renderer.name}
      meta={`${result.width} × ${result.height}`}
      className={featured ? 'fgr-sheet-paper fgr-sheet-featured' : 'fgr-sheet-paper'}
    >
      <div className="fgr-compare-paper">
        <img
          className="fgr-compare-drawing"
          src={file}
          alt={`${entry.label} rendered by ${renderer.name}`}
          width={result.width}
          height={result.height}
          loading="lazy"
        />
      </div>
      <p className="fgr-open">
        <a href={file}>Open the {renderer.shortName} SVG</a>
      </p>
    </MonoSheet>
  );
}

function TypeSection({
  entry,
  mode,
  competitorId,
}: {
  entry: Entry;
  mode: 'all' | 'pair';
  competitorId: CompetitorId;
}) {
  const wide = isWide(entry);
  const competitor = competitors.find(({ id }) => id === competitorId) ?? competitors[0];
  const ferrigura = allRenderers[0];
  if (competitor === undefined || ferrigura === undefined) throw new Error('Missing renderer');

  return (
    <section className="fgr-renderer-section" id={`type-${entry.id}`}>
      <h3>{entry.label}</h3>
      <p className="fgr-renderer-desc">{entry.description}</p>
      {mode === 'pair' ? (
        <figure className={wide ? 'fgr-pair fgr-stacked' : 'fgr-pair'}>
          <MonoFacing>
            <PairSheet entry={entry} renderer={competitor} />
            <PairSheet entry={entry} renderer={ferrigura} />
          </MonoFacing>
        </figure>
      ) : (
        <div className={wide ? 'fgr-renderer-grid fgr-renderer-grid-wide' : 'fgr-renderer-grid'}>
          {allRenderers.map((renderer) => (
            <RendererCard key={renderer.id} entry={entry} renderer={renderer} />
          ))}
        </div>
      )}
      <MonoTableView summary="Show the shared Mermaid source">
        <Source label={`${entry.label}: shared Mermaid source`}>{entry.source}</Source>
        <p className="fgr-open">
          <a href={`/renderer-comparison/${entry.fileBase}.mmd`}>Open the Mermaid source file</a>
        </p>
      </MonoTableView>
    </section>
  );
}

export { RendererSupportMatrix } from './renderer-support-matrix';

function ControlGroup({
  title,
  ariaLabel,
  value,
  options,
  onChange,
}: {
  title: string;
  ariaLabel: string;
  value: string;
  options: Array<{ value: string; label: string }>;
  onChange: (value: string) => void;
}) {
  return (
    <div className="fgr-control-group">
      <span className="fgr-control-label">{title}</span>
      <MonoSegmented label={ariaLabel} value={value} options={options} onChange={onChange} />
    </div>
  );
}

const viewOptions = [
  { value: 'all', label: 'All six renderers' },
  { value: 'pair', label: 'Side by side' },
];
// The current Mermaid release leads the choice of renderer to pair with.
const competitorOptions = [
  ...competitors.filter(({ id }) => id === 'mermaid13'),
  ...competitors.filter(({ id }) => id !== 'mermaid13'),
].map(({ id, shortName }) => ({ value: id, label: shortName }));
const typeOptions = [
  { value: 'all', label: 'All ten' },
  ...comparisons.gallery.map(({ id, label }) => ({ value: id, label })),
];

function ComparisonToolbar({
  mode,
  competitorId,
  selectedType,
  onMode,
  onCompetitor,
  onType,
}: {
  mode: 'all' | 'pair';
  competitorId: CompetitorId;
  selectedType: string;
  onMode: (mode: 'all' | 'pair') => void;
  onCompetitor: (id: CompetitorId) => void;
  onType: (id: string) => void;
}) {
  return (
    <div className="fgr-compare-controls">
      <ControlGroup
        title="View"
        ariaLabel="Comparison view"
        value={mode}
        options={viewOptions}
        onChange={(value) => {
          if (value === 'all' || value === 'pair') onMode(value);
        }}
      />
      {mode === 'pair' ? (
        <ControlGroup
          title="Compare with"
          ariaLabel="Compare with"
          value={competitorId}
          options={competitorOptions}
          onChange={(value) => {
            if (isCompetitorId(value)) onCompetitor(value);
          }}
        />
      ) : null}
      <ControlGroup
        title="Diagram type"
        ariaLabel="Diagram type filter"
        value={selectedType}
        options={typeOptions}
        onChange={onType}
      />
    </div>
  );
}

/** Full ten-type gallery comparing Ferrigura, Mermaid 12, Mermaid 13, Pele, beautiful-mermaid and mmdr. */
export function AllTypesComparison() {
  const [selectedType, setSelectedType] = useState('all');
  const [mode, setMode] = useState<'all' | 'pair'>('all');
  const [competitorId, setCompetitorId] = useState<CompetitorId>('mermaid13');

  const visible =
    selectedType === 'all'
      ? comparisons.gallery
      : comparisons.gallery.filter(({ id }) => id === selectedType);

  return (
    <div className="fgr-renderers-page">
      <ComparisonToolbar
        mode={mode}
        competitorId={competitorId}
        selectedType={selectedType}
        onMode={setMode}
        onCompetitor={setCompetitorId}
        onType={setSelectedType}
      />
      {visible.map((entry) => (
        <TypeSection key={entry.id} entry={entry} mode={mode} competitorId={competitorId} />
      ))}
      <MonoCaption>
        Every drawing uses the same Mermaid input with each renderer&rsquo;s default theme and
        layout settings: Ferrigura (repository source), Mermaid {comparisons.versions.mermaid12}{' '}
        (Chromium), Mermaid {comparisons.versions.mermaid13} (Node.js), Pele{' '}
        {comparisons.versions.pele} (Node.js), beautiful-mermaid{' '}
        {comparisons.versions['beautiful-mermaid']} (Node.js) and mmdr {comparisons.versions.mmdr}{' '}
        (Rust CLI).
      </MonoCaption>
    </div>
  );
}
