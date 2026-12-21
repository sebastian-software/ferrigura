import { useState } from 'ardo/react';
import {
  MonoCaption,
  MonoFacing,
  MonoSegmented,
  MonoSheet,
  MonoTableView,
} from 'ferramenta-family/monografie';

import samples from '../data/diagram-samples.json';
import hierarchyDark from '../data/diagrams/hierarchy-decision-dark.svg?raw';
import hierarchyLight from '../data/diagrams/hierarchy-decision.svg?raw';
import firstSampleSvg from '../data/diagrams/hierarchy-pipeline.svg?raw';
import comparisons from '../data/renderer-comparison.json';
import { Drawing, Source } from './homepage-specimens';

const drawings = import.meta.glob<string>(
  [
    '../data/diagrams/hierarchy-*.svg',
    '!../data/diagrams/hierarchy-pipeline.svg',
    '!../data/diagrams/hierarchy-decision.svg',
    '!../data/diagrams/hierarchy-decision-dark.svg',
  ],
  { query: '?raw', import: 'default' }
);

type CompetitorId = 'beautiful-mermaid' | 'mermaid12' | 'mermaid13' | 'mmdr' | 'pele';

const competitorIds = new Set<string>([
  'mermaid12',
  'mermaid13',
  'pele',
  'beautiful-mermaid',
  'mmdr',
]);

function isCompetitorId(value: string): value is CompetitorId {
  return competitorIds.has(value);
}

const competitors = comparisons.renderers.filter(
  (entry): entry is (typeof comparisons.renderers)[number] & { id: CompetitorId } =>
    isCompetitorId(entry.id)
);

/** The first sample, the one the page is prerendered with. */
function firstSample() {
  const [entry] = samples.hierarchy.samples;
  if (entry?.file !== 'hierarchy-pipeline.svg') {
    throw new Error('The hierarchy samples start with the pipeline');
  }
  return entry;
}
const first = firstSample();

/** The chosen sample and its drawing, loaded when it is chosen first. */
function useHierarchySample() {
  const [selected, setSelected] = useState(first.id);
  const [loaded, setLoaded] = useState<Record<string, string>>({
    [first.file]: firstSampleSvg,
    'hierarchy-decision.svg': hierarchyLight,
  });
  const sample = samples.hierarchy.samples.find(({ id }) => id === selected) ?? first;
  const choose = (id: string) => {
    const next = samples.hierarchy.samples.find((entry) => entry.id === id);
    if (next === undefined) return;
    if (loaded[next.file] !== undefined) {
      setSelected(id);
      return;
    }
    const load = drawings[`../data/diagrams/${next.file}`];
    if (load === undefined) throw new Error(`No rendered file ${next.file}`);
    void load().then((drawing) => {
      setLoaded((current) => ({ ...current, [next.file]: drawing }));
      setSelected(id);
    });
  };
  return { sample, choose, svg: loaded[sample.file] ?? firstSampleSvg };
}

function HierarchyControls({
  sampleId,
  competitorId,
  onSample,
  onCompetitor,
}: {
  sampleId: string;
  competitorId: CompetitorId;
  onSample: (id: string) => void;
  onCompetitor: (id: CompetitorId) => void;
}) {
  return (
    <div className="fgr-compare-controls">
      <div className="fgr-control-group">
        <span className="fgr-control-label">Example</span>
        <MonoSegmented
          label="Example"
          value={sampleId}
          options={samples.hierarchy.samples.map(({ id, label }) => ({ value: id, label }))}
          onChange={onSample}
        />
      </div>
      <div className="fgr-control-group">
        <span className="fgr-control-label">Compare with</span>
        <MonoSegmented
          label="Compare with"
          value={competitorId}
          options={competitors.map(({ id, shortName }) => ({ value: id, label: shortName }))}
          onChange={(value) => {
            if (isCompetitorId(value)) onCompetitor(value);
          }}
        />
      </div>
    </div>
  );
}

function CompetitorSheet({
  sampleLabel,
  file,
  competitor,
  size,
}: {
  sampleLabel: string;
  file: string;
  competitor: (typeof competitors)[number];
  size: { width: number; height: number };
}) {
  return (
    <MonoSheet
      label={competitor.name}
      meta={`${size.width} × ${size.height}`}
      className="fgr-sheet-paper"
    >
      <div className="fgr-compare-paper">
        <img
          className="fgr-compare-drawing"
          src={file}
          alt={`${sampleLabel} rendered by ${competitor.name}`}
          width={size.width}
          height={size.height}
        />
      </div>
      <p className="fgr-open">
        <a href={file}>Open the {competitor.shortName} SVG</a>
      </p>
    </MonoSheet>
  );
}

function HierarchyPair({
  sample,
  svg,
  compared,
  competitor,
}: {
  sample: (typeof samples.hierarchy.samples)[number];
  svg: string;
  compared: (typeof comparisons.hierarchy)[number];
  competitor: (typeof competitors)[number];
}) {
  const ferriguraSize = compared.results.ferrigura;
  const ferriguraFile = `/renderer-comparison/${compared.fileBase}-ferrigura.svg`;
  return (
    <MonoFacing>
      <CompetitorSheet
        sampleLabel={sample.label}
        file={`/renderer-comparison/${compared.fileBase}-${competitor.id}.svg`}
        competitor={competitor}
        size={compared.results[competitor.id]}
      />
      <MonoSheet
        label="Ferrigura"
        meta={`${ferriguraSize.width} × ${ferriguraSize.height}`}
        className="fgr-sheet-paper fgr-sheet-featured"
      >
        <div className="fgr-compare-paper">
          <Drawing svg={svg} label={`${sample.description} Rendered by Ferrigura.`} />
        </div>
        <p className="fgr-open">
          <a href={ferriguraFile}>Open the Ferrigura SVG</a>
        </p>
      </MonoSheet>
    </MonoFacing>
  );
}

/** Three flowcharts, a state diagram and a class diagram compared beside other renderers. */
export function HierarchySheets() {
  const { sample, choose, svg } = useHierarchySample();
  const [competitorId, setCompetitorId] = useState<CompetitorId>('mermaid12');
  const compared =
    comparisons.hierarchy.find(({ id }) => id === sample.id) ?? comparisons.hierarchy[0];
  const competitor = competitors.find(({ id }) => id === competitorId) ?? competitors[0];
  if (compared === undefined || competitor === undefined) {
    throw new Error('Missing renderer comparison data');
  }
  const stacked = compared.results.ferrigura.width / compared.results.ferrigura.height > 2.2;

  return (
    <figure
      className={
        stacked
          ? 'mono-wide fgr-pair fgr-hierarchy fgr-stacked'
          : 'mono-wide fgr-pair fgr-hierarchy'
      }
    >
      <HierarchyControls
        sampleId={sample.id}
        competitorId={competitor.id}
        onSample={choose}
        onCompetitor={setCompetitorId}
      />
      <HierarchyPair sample={sample} svg={svg} compared={compared} competitor={competitor} />
      <MonoCaption>
        Both drawings come from the same unchanged Mermaid text, with each renderer&rsquo;s defaults
        and no layout hints.
      </MonoCaption>
      <MonoTableView summary="Show the shared Mermaid source">
        <Source label={`${sample.label}: the diagram text`}>{sample.source}</Source>
        <p className="fgr-open">
          <a href={`/renderer-comparison/${compared.fileBase}.mmd`}>Open the Mermaid source file</a>
        </p>
      </MonoTableView>
    </figure>
  );
}

/** The decision sample of the default rendering in its light and its dark set. */
export function HierarchySchemeSheets() {
  const sample = samples.hierarchy.samples.find(({ id }) => id === 'decision') ?? first;
  return (
    <figure className="mono-wide fgr-pair">
      <MonoFacing>
        <MonoSheet label="Light" meta="colorScheme: 'light'" className="fgr-sheet-paper">
          <div className="fgr-compare-paper">
            <Drawing svg={hierarchyLight} label={`${sample.description} Light colors.`} />
          </div>
        </MonoSheet>
        <MonoSheet label="Dark" meta="colorScheme: 'dark'" className="fgr-dark">
          <div className="fgr-compare-paper fgr-compare-paper-dark">
            <Drawing svg={hierarchyDark} label={`${sample.description} Dark colors.`} />
          </div>
        </MonoSheet>
      </MonoFacing>
      <MonoCaption>
        Each set is checked for contrast: 4.5 to 1 for text, 3 to 1 for lines.
      </MonoCaption>
    </figure>
  );
}
