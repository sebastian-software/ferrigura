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
import { Drawing, Source } from './homepage-specimens';

/* The drawings of Ferrigura's look, written by scripts/render-diagram-samples.mjs into
   app/data/ like every other drawing of the page. */

// The other samples load when a visitor asks for them; the ones on the page
// from the start are imported above.
const drawings = import.meta.glob<string>(
  [
    '../data/diagrams/hierarchy-*.svg',
    '!../data/diagrams/hierarchy-pipeline.svg',
    '!../data/diagrams/hierarchy-decision.svg',
    '!../data/diagrams/hierarchy-decision-dark.svg',
  ],
  { query: '?raw', import: 'default' }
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

/** Three flowcharts, a state diagram and a class diagram in the default rendering. */
export function HierarchySheets() {
  const { sample, choose, svg } = useHierarchySample();
  return (
    <figure className="mono-wide fgr-pair fgr-hierarchy">
      <MonoSegmented
        label="Example"
        value={sample.id}
        options={samples.hierarchy.samples.map(({ id, label }) => ({ value: id, label }))}
        onChange={choose}
      />
      <div className="fgr-single fgr-hierarchy-sheet">
        <MonoSheet label="Ferrigura" meta={sample.file}>
          <Drawing svg={svg} label={sample.description} />
        </MonoSheet>
      </div>
      <MonoCaption>
        Each example renders directly from Mermaid text, with no options set.
      </MonoCaption>
      <MonoTableView summary="Show the diagram text">
        <Source label={`${sample.label}: the diagram text`}>{sample.source}</Source>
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
        <MonoSheet label="Light" meta="colorScheme: 'light'">
          <Drawing svg={hierarchyLight} label={`${sample.description} Light colors.`} />
        </MonoSheet>
        <MonoSheet label="Dark" meta="colorScheme: 'dark'" className="fgr-dark">
          <Drawing svg={hierarchyDark} label={`${sample.description} Dark colors.`} />
        </MonoSheet>
      </MonoFacing>
      <MonoCaption>
        Each set is checked for contrast: 4.5 to 1 for text, 3 to 1 for lines.
      </MonoCaption>
    </figure>
  );
}
