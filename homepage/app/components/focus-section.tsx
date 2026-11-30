import { ArdoLink as Link } from 'ardo/runtime';
import {
  MonoCard,
  MonoCards,
  MonoPassage,
  MonoSection,
  MonoVerdict,
  MonoWide,
} from 'ferramenta-family/monografie';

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
    types: 'flowchart · state · class · ER',
    body: 'Boxes and arrows, placed by one layout engine. These are the large diagrams, where the layout decides whether a reader can follow the structure.',
    verdict: 'Each one laid out by Ferrigura’s own measures, with room for its arrows.',
  },
  {
    title: 'A form of their own',
    types: 'sequence · gantt · mindmap',
    body: 'Lifelines and messages, bars on a time axis, a tree around its center. Each has a layout made for it alone.',
    verdict: 'After the flowchart, the sequence diagram is the type people write most.',
  },
  {
    title: 'Charts',
    types: 'XY chart · pie · quadrant chart',
    body: 'Numbers on axes, in slices and in four fields: the figure a page needs beside its text.',
    verdict: 'Drawn with the same fonts and colors as the diagrams around them.',
  },
];

/** The three groups as cards. */
function Groups() {
  return (
    <MonoWide className="fgr-gap">
      <MonoCards>
        {groups.map((group) => (
          <MonoCard key={group.title} title={group.title} api={group.types}>
            <p className="fgr-card-text">{group.body}</p>
            <MonoVerdict>{group.verdict}</MonoVerdict>
          </MonoCard>
        ))}
      </MonoCards>
    </MonoWide>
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
    <MonoSection
      id="types"
      title="Ten supported diagram types."
      standfirst="The ten types Ferrigura draws account for most of the diagrams in its sample of public GitHub repositories."
    >
      <MonoPassage
        note={{
          figure: `~${share}%*`,
          children: 'of the sampled Mermaid diagrams are of the ten types Ferrigura draws',
        }}
      >
        <p>
          Mermaid began with the flowchart and has kept growing. It now knows more than thirty
          diagram types, some of them everywhere and some still marked beta. What people write is
          far less spread out. In public repositories on GitHub, about three of four Mermaid
          diagrams are flowcharts, and nine more types cover nearly all of the rest.
        </p>
      </MonoPassage>
      <p>Ferrigura draws those ten. They come in three groups.</p>
      <Groups />
      <p>
        Ferrigura compares parsing and drawing fixtures for each type with Mermaid{' '}
        {coverage.mermaid}. The <Link to="/diagrams/overview/">diagram reference</Link> lists
        coverage and known gaps by type. Text for another Mermaid type returns an error that names
        it and lists the ten supported types.
      </p>
      <p>
        The Node addon with all ten types is <Size of="all" />.{' '}
        <Link to="/architecture/size/">What each type adds</Link>
        {' · '}
        <Link to="/architecture/decisions/0024-a-fixed-list-of-diagram-types/">Why ten types</Link>
      </p>
      <Basis />
    </MonoSection>
  );
}
