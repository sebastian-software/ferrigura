import { useState } from 'ardo/react';
import { MonoSubBar, MonoWorkbench } from 'ferramenta-family/monografie';

import samples from '../data/diagram-samples.json';
import flowchartSvg from '../data/diagrams/flowchart.svg?raw';
import sequenceSvg from '../data/diagrams/sequence.svg?raw';
import xychartSvg from '../data/diagrams/xychart.svg?raw';
import { DiagramStage, Drawing } from './drawing';
import { urlOf } from './drawing-files';
import { FoundrySource } from './foundry-source';

/* The twelve diagram types in the three groups of decision 0024. */

// Each tab's first drawing is part of the page; the others load when chosen.
const prerendered: Record<string, string> = {
  flowchart: flowchartSvg,
  sequence: sequenceSvg,
  xychart: xychartSvg,
};
const drawings = import.meta.glob<string>(
  [
    '../data/diagrams/*.svg',
    '!../data/diagrams/flowchart.svg',
    '!../data/diagrams/sequence.svg',
    '!../data/diagrams/xychart.svg',
    '!../data/diagrams/release.svg',
    '!../data/diagrams/scheme-*.svg',
  ],
  { query: '?raw', import: 'default' }
);

type Sample = (typeof samples.samples)[number];

function sampleOf(id: string): Sample {
  const sample = samples.samples.find((entry) => entry.id === id);
  if (sample === undefined) throw new Error(`No gallery sample ${id}`);
  return sample;
}

/** The chosen type of one tab; its drawing appears with it once loaded. */
function useDrawing(first: string) {
  const [selected, setSelected] = useState(first);
  const [loaded, setLoaded] = useState(prerendered);
  const choose = (id: string) => {
    if (loaded[id] !== undefined) {
      setSelected(id);
      return;
    }
    const load = drawings[`../data/diagrams/${sampleOf(id).file}`];
    if (load === undefined) throw new Error(`No rendered file for ${id}`);
    void load().then((drawing) => {
      setLoaded((current) => ({ ...current, [id]: drawing }));
      setSelected(id);
    });
  };
  return { sample: sampleOf(selected), svg: loaded[selected] ?? '', choose };
}

function TypeStage({ label, types }: { label: string; types: readonly [string, ...string[]] }) {
  const { sample, svg, choose } = useDrawing(types[0]);
  return (
    <div className="fgr-family">
      <MonoSubBar
        label={label}
        options={types.map((id) => ({ id, label: sampleOf(id).label }))}
        value={sample.id}
        onChange={choose}
        link={{ href: `/diagrams/${sample.id}/`, label: `${sample.label} reference →` }}
      />
      <DiagramStage
        wide={sample.wide}
        leftTitle="Mermaid"
        leftMeta={`${sample.id}.mmd`}
        leftBody={
          <FoundrySource label={`${sample.label} diagram text`}>{sample.source}</FoundrySource>
        }
        rightTitle="SVG"
        rightMeta={`colorScheme: '${sample.scheme}'`}
        rightBody={<Drawing svg={svg} label={sample.description} />}
        caption={
          <>
            {sample.description} <a href={urlOf(sample.file)}>Open the SVG file</a>
          </>
        }
      />
    </div>
  );
}

/** One everyday diagram of each of the twelve types, the text beside its drawing. */
export function DiagramWorkbench() {
  return (
    <MonoWorkbench
      label="Diagram families"
      tabs={[
        {
          id: 'graphs',
          label: 'Graphs',
          meta: 'flowchart, state, class, ER',
          content: <TypeStage label="Graph type" types={['flowchart', 'class', 'state', 'er']} />,
        },
        {
          id: 'time-ideas-and-data',
          label: 'Time, ideas and data',
          meta: 'sequence, gantt, mindmap, JSON, YAML',
          content: (
            <TypeStage
              label="Time, idea or data type"
              types={['sequence', 'gantt', 'mindmap', 'json', 'yaml']}
            />
          ),
        },
        {
          id: 'charts',
          label: 'Charts',
          meta: 'XY, pie, quadrant',
          content: <TypeStage label="Chart type" types={['xychart', 'pie', 'quadrant']} />,
        },
      ]}
    />
  );
}
