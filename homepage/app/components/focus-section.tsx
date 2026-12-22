import { ArdoLink as Link } from 'ardo/runtime';
import { MonoAside, MonoAsides, MonoChapter, MonoFigures } from 'ferramenta-family/monografie';

import coverage from '../data/coverage.json';
import { grouped } from './homepage-data';
import { Size } from './size';

/* The homepage's second chapter: the ten diagram types Ferrigura draws, and why these. */

/* How often each diagram type is written: the Mermaid blocks with a known header in a sample of
   1,000 Markdown files from 705 public repositories on GitHub. */
const usage = { repositories: 705, diagrams: 1284, ofTheTen: 1262, flowcharts: 945 };

/** The ten diagram types in the three groups of decision 0024. */
const groups = [
  {
    title: 'Graphs',
    types: 'Flowchart, state, class, ER',
    body: 'Boxes and arrows, placed by a layout engine. These grow large, so the layout decides whether a reader can follow them.',
  },
  {
    title: 'A form of their own',
    types: 'Sequence, gantt, mindmap',
    body: 'Lifelines and messages, bars on a time axis, a tree around its center. Each has a layout made for it alone.',
  },
  {
    title: 'Charts',
    types: 'XY chart, pie, quadrant',
    body: 'Numbers on axes, in slices and in four fields, in the same fonts and colors as the diagrams around them.',
  },
];

const percent = (part: number) => `${Math.round((100 * part) / usage.diagrams)}%`;

/** Three figures over the three groups, on the same columns. */
function Shares() {
  return (
    <MonoFigures
      label="How far the ten types reach"
      items={[
        {
          value: `${percent(usage.ofTheTen)}*`,
          label: 'Of the diagrams in our sample',
          description: 'are one of these ten types.',
        },
        {
          value: `${percent(usage.flowcharts)}*`,
          label: 'Flowcharts alone',
          description: 'The sequence diagram comes second.',
        },
        {
          value: <Size of="all" />,
          label: 'The Node.js addon',
          description: 'with all ten types built in.',
        },
      ]}
    />
  );
}

function Groups() {
  return (
    <MonoAsides>
      {groups.map(({ title, types, body }) => (
        <MonoAside key={title} label={title}>
          <p>
            <strong>{types}</strong>
          </p>
          <p>{body}</p>
        </MonoAside>
      ))}
    </MonoAsides>
  );
}

/** The footnote of the share: what was counted, and that the count is our own. */
function Basis() {
  return (
    <p className="fgr-footnote">
      * Our own count, made as carefully as we could, and not an official statistic. We took 1,000
      Markdown files with a Mermaid diagram from {grouped(usage.repositories)} public repositories,
      found with GitHub&rsquo;s code search. Of the {grouped(usage.diagrams)} diagrams whose type we
      could tell, {grouped(usage.ofTheTen)} are of these ten types, and {grouped(usage.flowcharts)}{' '}
      of those are flowcharts.
    </p>
  );
}

/** Which diagram types Ferrigura draws, and why it draws these and no others. */
export function Focus() {
  return (
    <MonoChapter
      id="types"
      label="Coverage"
      bridge="Every drawing in that gallery is one of ten types."
      title={
        <>
          Why these <em>{coverage.types.length}</em> types?
        </>
      }
      lead={
        <p>
          Mermaid has many diagram types, but a few of them do most of the work. Ferrigura draws ten
          and reads them as Mermaid {coverage.mermaid} does. Any other type returns an error that
          names it and lists the ten.
        </p>
      }
    >
      <Shares />
      <Groups />
      <div className="fgr-notes">
        <p>
          <Link to="/diagrams/overview/">Coverage and known gaps by type</Link>
          {' · '}
          <Link to="/architecture/size/">What each type adds in size</Link>
          {' · '}
          <Link to="/architecture/decisions/0024-a-fixed-list-of-diagram-types/">
            Why ten types
          </Link>
        </p>
        <Basis />
      </div>
    </MonoChapter>
  );
}
