import type { CSSProperties } from 'ardo/react';

import comparisons from '../data/renderer-comparison.json';
import { Source } from './homepage-specimens';

const order = ['mermaid12', 'mermaid13', 'pele', 'beautiful-mermaid', 'mmdr', 'ferrigura'] as const;

type CycleSample = (typeof comparisons.cycles)[number];
type CycleKey = (typeof order)[number];

const rendererMeta = new Map(comparisons.renderers.map((entry) => [entry.id, entry]));

function CycleRow({
  sample,
  base,
  rendererKey,
}: {
  sample: CycleSample;
  base: string;
  rendererKey: CycleKey;
}) {
  const meta = rendererMeta.get(rendererKey);
  const size = sample.results[rendererKey];
  if (meta === undefined) return null;
  const name = rendererKey === 'ferrigura' ? 'Ferrigura · TALA' : meta.name;
  const file = `${base}-${rendererKey}.svg`;
  const widest = Math.max(...order.map((key) => sample.results[key].width));
  const share: CSSProperties & Record<'--fgr-share', number> = {
    '--fgr-share': size.width / widest,
  };
  return (
    <div
      className={
        rendererKey === 'ferrigura' ? 'fgr-cycle-row fgr-cycle-row-featured' : 'fgr-cycle-row'
      }
    >
      <div className="fgr-cycle-label">
        <span className="fgr-cycle-name">
          <strong>{name}</strong>
          <span className="fgr-cycle-runtime">{meta.runtime}</span>
        </span>
        <a href={file} aria-label={`${size.width} × ${size.height} ↗ Open the ${name} SVG`}>
          {size.width} × {size.height} ↗
        </a>
      </div>
      <div className="fgr-cycle-paper">
        <img
          src={file}
          alt={`${sample.label} drawn by ${name}`}
          width={size.width}
          height={size.height}
          style={share}
        />
      </div>
    </div>
  );
}

export function CycleComparison({ id }: { id: string }) {
  const sample = comparisons.cycles.find((entry) => entry.id === id);
  if (!sample) throw new Error(`Unknown cycle ${id}`);
  const base = `/renderer-comparison/${sample.fileBase}`;
  return (
    <figure className="mono-wide fgr-cycle">
      <figcaption>
        <strong>{sample.label}</strong>
        <label>
          <input type="checkbox" /> Show at actual size
        </label>
      </figcaption>
      {order.map((rendererKey) => (
        <CycleRow key={rendererKey} sample={sample} base={base} rendererKey={rendererKey} />
      ))}
      <details className="fgr-side-source">
        <summary>Show the shared Mermaid source</summary>
        <Source label={sample.label}>{sample.source}</Source>
        <p className="fgr-open">
          <a href={`${base}.mmd`}>Open the Mermaid file</a>
        </p>
      </details>
    </figure>
  );
}
