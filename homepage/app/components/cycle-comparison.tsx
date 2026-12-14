import cycles from '../data/cycles.json';
import { Source } from './homepage-specimens';

const renderers = [
  ['mermaid', `Mermaid ${cycles.versions.mermaid}`],
  ['pele', `Pele ${cycles.versions.pele}`],
  ['ferrigura', 'Ferrigura · TALA'],
] as const;

export function CycleComparison({ id }: { id: string }) {
  const sample = cycles.samples.find((entry) => entry.id === id);
  if (!sample) throw new Error(`Unknown cycle ${id}`);
  const base = `/renderer-comparison/${id}`;
  return (
    <figure className="mono-wide fgr-cycle">
      <figcaption>
        <strong>{sample.title}</strong>
        <label>
          <input type="checkbox" /> Show at actual size
        </label>
      </figcaption>
      {renderers.map(([key, name]) => {
        const { width, height } = sample.sizes[key];
        const file = `${base}-${key}.svg`;
        return (
          <div key={key} className="fgr-cycle-row">
            <div className="fgr-cycle-label">
              <span>{name}</span>
              <a href={file} aria-label={`${width} × ${height} ↗ Open the ${name} SVG`}>
                {width} × {height} ↗
              </a>
            </div>
            <div className="fgr-cycle-paper">
              <img
                src={file}
                loading="lazy"
                alt={`${sample.title} drawn by ${name}`}
                width={width}
                height={height}
              />
            </div>
          </div>
        );
      })}
      <details className="fgr-side-source">
        <summary>Show the shared Mermaid source</summary>
        <Source label={sample.title}>{sample.source}</Source>
        <a href={`${base}.mmd`}>Open the Mermaid file</a>
      </details>
    </figure>
  );
}
