import { ArdoLink as Link } from 'ardo/runtime';
import { MonoAside, MonoAsides, MonoChapter } from 'ferramenta-family/monografie';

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
    body: 'Flowchart, state, class and ER diagrams: boxes and arrows, placed by one layout engine. These are the large diagrams, where the layout decides whether a reader can follow the structure. Ferrigura lays each one out by its own measures, with room for its arrows.',
  },
  {
    title: 'A form of their own',
    body: 'Sequence, gantt and mindmap diagrams: lifelines and messages, bars on a time axis, a tree around its center. Each has a layout made for it alone. After the flowchart, the sequence diagram is the type people write most.',
  },
  {
    title: 'Charts',
    body: 'XY charts, pie charts and quadrant charts: numbers on axes, in slices and in four fields, the figure a page needs beside its text. They use the same fonts and colors as the diagrams around them.',
  },
];

/** The three groups as notes beside the chapter. */
function Groups() {
  return (
    <MonoAsides>
      {groups.map((group) => (
        <MonoAside key={group.title} label={group.title}>
          <p>{group.body}</p>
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
  const share = Math.round((100 * usage.ofTheTen) / usage.diagrams);
  return (
    <MonoChapter
      id="types"
      label="Coverage"
      bridge="Every drawing in that gallery is one of ten types."
      align="end"
      title={
        <>
          Why these <em>{coverage.types.length}</em> types?
        </>
      }
      lead={
        <>
          <p>
            Mermaid supports many diagram types, but a few of them do most of the work. Before you
            adopt a renderer, what matters is whether it draws the diagrams your pages already
            contain.
          </p>
          <p>
            Ferrigura draws ten types. Text of any other Mermaid type returns an error that names
            the type and lists the ten it draws. In a sample of public GitHub repositories, these
            ten covered about {share}% of the Mermaid diagrams we could identify. Flowcharts alone
            made up nearly three quarters.*
          </p>
        </>
      }
    >
      <Groups />
      <p>
        Each type reads Mermaid {coverage.mermaid} syntax, held there by specs ported from
        Mermaid&rsquo;s own. The <Link to="/diagrams/overview/">diagram reference</Link> lists
        coverage and known gaps by type.
      </p>
      <p>
        The Node addon with all ten types is <Size of="all" />.{' '}
        <Link to="/architecture/size/">What each type adds</Link>
        {' · '}
        <Link to="/architecture/decisions/0024-a-fixed-list-of-diagram-types/">Why ten types</Link>
      </p>
      <Basis />
    </MonoChapter>
  );
}
