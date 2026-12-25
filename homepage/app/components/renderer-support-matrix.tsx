import comparisons from '../data/renderer-comparison.json';

type RendererId = 'beautiful-mermaid' | 'ferrigura' | 'mermaid12' | 'mermaid13' | 'mmdr' | 'pele';
type Renderer = Omit<(typeof comparisons.renderers)[number], 'id'> & { id: RendererId };
type Entry = (typeof comparisons.gallery)[number];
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
const allRenderers: Renderer[] = comparisons.renderers.filter((entry): entry is Renderer =>
  isRendererId(entry.id)
);
const resultFor = (entry: Entry, id: RendererId): null | Size => entry.results[id];

/** Support summary across all ten gallery types for the six compared renderers. */
export function RendererSupportMatrix() {
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- A scrollable table needs focus.
    <div
      className="fgr-table fgr-matrix"
      role="region"
      aria-label="Diagram type support across the six renderers"
      tabIndex={0}
    >
      <table className="mono-table">
        <thead>
          <tr>
            <th scope="col">Diagram type</th>
            {allRenderers.map((renderer) => (
              <th key={renderer.id} scope="col" className="mono-num">
                {renderer.shortName}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {comparisons.gallery.map((entry) => (
            <tr key={entry.id}>
              <th scope="row">{entry.label}</th>
              {allRenderers.map((renderer) => {
                const result = resultFor(entry, renderer.id);
                return (
                  <td key={renderer.id} className="mono-num">
                    {result === null ? '—' : `${result.width} × ${result.height}`}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
