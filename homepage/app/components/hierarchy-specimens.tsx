import { useState } from 'ardo/react';
import {
  MonoCaption,
  MonoFacing,
  MonoSegmented,
  MonoSheet,
  MonoTableView,
} from 'ferramenta-family/monografie';

import comparisons from '../data/renderer-comparison.json';
import { FoundrySource } from './foundry-source';

/* Real output of six renderers, written by scripts/render-comparisons.mjs. The
   other renderers draw for a white page, so every drawing here lies on paper. */

type RendererId = keyof (typeof comparisons.hierarchy)[number]['results'];
type Size = { width: number; height: number };

const renderers = comparisons.renderers.map((entry) => ({ ...entry, id: rendererId(entry.id) }));
const competitors = renderers.filter(({ id }) => id !== 'ferrigura');
const examples = [
  ...comparisons.hierarchy,
  ...comparisons.cycles.filter(({ id }) => id === 'delivery-cycle'),
];

function rendererId(value: string): RendererId {
  switch (value) {
    case 'beautiful-mermaid':
    case 'ferrigura':
    case 'mermaid12':
    case 'mermaid13':
    case 'mmdr':
    case 'pele':
      return value;
    default:
      throw new Error(`Unknown renderer ${value}`);
  }
}

function rendererOf(id: RendererId) {
  const renderer = renderers.find((entry) => entry.id === id);
  if (renderer === undefined) throw new Error(`No renderer ${id}`);
  return renderer;
}

function PaperSheet({
  example,
  id,
  size,
}: {
  example: (typeof examples)[number];
  id: RendererId;
  size: Size;
}) {
  const { name, shortName } = rendererOf(id);
  const file = `/renderer-comparison/${example.fileBase}-${id}.svg`;
  return (
    <MonoSheet
      label={name}
      meta={
        <a href={file} aria-label={`${size.width} × ${size.height}, open the ${shortName} SVG`}>
          {size.width} × {size.height} <span aria-hidden="true">↗</span>
        </a>
      }
      className={id === 'ferrigura' ? 'fgr-sheet-paper fgr-sheet-featured' : 'fgr-sheet-paper'}
    >
      {/* oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- A wide drawing scrolls horizontally on a phone. */}
      <div className="fgr-compare-paper" role="region" aria-label={`${name}: drawing`} tabIndex={0}>
        <img
          className="fgr-compare-drawing"
          src={file}
          alt={`${example.description} Drawn by ${name}.`}
          width={size.width}
          height={size.height}
          loading="lazy"
        />
      </div>
    </MonoSheet>
  );
}

function Choice({
  label,
  ...choice
}: {
  label: string;
  value: string;
  options: Array<{ value: string; label: string }>;
  onChange: (value: string) => void;
}) {
  return (
    <div className="fgr-control-group">
      <span className="fgr-control-label">{label}</span>
      <MonoSegmented label={label} {...choice} />
    </div>
  );
}

/** One Mermaid text, drawn by another renderer and by Ferrigura. */
export function HierarchySheets() {
  const [exampleId, setExampleId] = useState('pipeline');
  const [competitor, setCompetitor] = useState<RendererId>('mermaid12');
  const example = examples.find(({ id }) => id === exampleId) ?? examples[0];
  if (example === undefined) throw new Error('Missing renderer comparison data');
  const sizes = [example.results[competitor], example.results.ferrigura];
  const stacked = sizes.some(({ width, height }) => width / height > 2.2);

  return (
    <figure
      className={
        stacked
          ? 'mono-wide fgr-pair fgr-hierarchy fgr-stacked'
          : 'mono-wide fgr-pair fgr-hierarchy'
      }
    >
      <div className="fgr-compare-controls">
        <Choice
          label="Example"
          value={example.id}
          options={examples.map(({ id, label }) => ({ value: id, label }))}
          onChange={setExampleId}
        />
        <Choice
          label="Compare with"
          value={competitor}
          options={competitors.map(({ id, shortName }) => ({ value: id, label: shortName }))}
          onChange={(value) => {
            setCompetitor(rendererId(value));
          }}
        />
      </div>
      <MonoFacing>
        <PaperSheet example={example} id={competitor} size={example.results[competitor]} />
        <PaperSheet example={example} id="ferrigura" size={example.results.ferrigura} />
      </MonoFacing>
      <MonoCaption>
        Both drawings come from the same unchanged Mermaid text, with each renderer&rsquo;s defaults
        and no layout hints.
      </MonoCaption>
      <MonoTableView summary="Show the shared Mermaid source">
        <FoundrySource label={`${example.label}: the diagram text`}>{example.source}</FoundrySource>
        <p className="fgr-open">
          <a href={`/renderer-comparison/${example.fileBase}.mmd`}>Open the Mermaid source file</a>
        </p>
      </MonoTableView>
    </figure>
  );
}
