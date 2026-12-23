import { useCallback, useState } from 'ardo/react';
import { ArdoLink as Link } from 'ardo/runtime';
import { monoGhostButton, MonoRaceChart, MonoSegmented } from 'ferramenta-family/monografie';

import benchmark from '../data/benchmark.json';
import { Dialog } from './dialog';

/* Every figure comes from the render time section of docs/comparisons/README.md,
   read by scripts/write-site-data.mjs. */

type Times = { ferrigura: number; pele: number; mermaid: number };

const workloads = [
  { value: 'all', label: `All ${benchmark.inputs}` },
  { value: 'flowchart', label: 'Flowchart' },
  { value: 'sequence', label: 'Sequence' },
  { value: 'class-diagram', label: 'Class' },
  { value: 'state-diagram-v2', label: 'State' },
  { value: 'er-diagram', label: 'ER' },
];

const ms = (value: number) => `${value.toFixed(2)} ms`;

function timesOf(workload: string): Times {
  return benchmark.types.find(({ name }) => name === workload) ?? benchmark.median;
}

const rowsOf = (times: Times) => [
  {
    id: 'pele',
    label: `Pele ${benchmark.pele}`,
    sub: `${ms(times.pele)}, Node.js`,
    value: times.pele / times.ferrigura,
  },
  {
    id: 'ferrigura',
    label: 'Ferrigura',
    sub: `${ms(times.ferrigura)}, Node.js`,
    value: 1,
    own: true,
  },
  {
    id: 'mermaid',
    label: `Mermaid ${benchmark.mermaid}`,
    sub: `${ms(times.mermaid)}, Chromium`,
    value: times.mermaid / times.ferrigura,
  },
];

function TimesTable() {
  const rows = [
    { ...benchmark.median, name: 'All inputs, median', inputs: benchmark.inputs },
    { ...benchmark.p90, name: 'All inputs, 90th percentile', inputs: benchmark.inputs },
    ...benchmark.types,
  ];
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- A scrollable region needs focus.
    <div className="fgr-table" role="region" aria-label="Render times per type" tabIndex={0}>
      <table className="mono-table">
        <thead>
          <tr>
            <th scope="col">Fixture folder, ms per diagram</th>
            <th scope="col" className="mono-num">
              Inputs
            </th>
            <th scope="col" className="mono-num">
              Ferrigura
            </th>
            <th scope="col" className="mono-num">
              Pele
            </th>
            <th scope="col" className="mono-num">
              Mermaid
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.name}>
              <th scope="row">{row.name}</th>
              <td className="mono-num">{row.inputs}</td>
              <td className="mono-num">{row.ferrigura.toFixed(2)}</td>
              <td className="mono-num">{row.pele.toFixed(2)}</td>
              <td className="mono-num">{row.mermaid.toFixed(2)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Method() {
  return (
    <div className="fgr-method">
      <p>
        The benchmark renders {benchmark.inputs} checked-in diagrams of all ten types, warm. For
        each input it takes the median of {benchmark.renders} renders ({benchmark.mermaidRenders}{' '}
        for Mermaid) and then reports the median across inputs. The bars divide those medians by
        Ferrigura&rsquo;s. The table&rsquo;s hundredths of a millisecond limit how exact a ratio can
        be.
      </p>
      <p>
        Ferrigura ran at commit <code>{benchmark.commit}</code> as the Node.js addon with a reused{' '}
        <code>Renderer</code>, all types and TALA compiled in, and local font files. Pele ran in
        Node.js, Mermaid in Chromium. The time to start a browser is not part of Mermaid&rsquo;s
        figure.
      </p>
      <p>The machine was an {benchmark.machine}.</p>
      <p>
        The three do different work. Ferrigura shapes text and embeds a font subset. Mermaid lays
        out and measures in the page. Pele in Node.js estimates text widths and draws a simpler
        layout. Newer releases of Pele and Mermaid exist and were not part of this run.
      </p>
    </div>
  );
}

type DialogName = 'method' | 'table';

/** The full table and the method, mounted while closed so the static page carries them. */
function Dialogs({ open, close }: { open: DialogName | undefined; close: () => void }) {
  return (
    <>
      <Dialog
        open={open === 'table'}
        title="Render times per type"
        subtitle="Median milliseconds per diagram, after warm-up"
        onClose={close}
      >
        <TimesTable />
      </Dialog>
      <Dialog
        open={open === 'method'}
        title="How we measured"
        subtitle="Inputs, builds and limits of the comparison"
        onClose={close}
      >
        <Method />
      </Dialog>
    </>
  );
}

function DialogButton({ onClick, children }: { onClick: () => void; children: string }) {
  return (
    <button type="button" className={monoGhostButton} onClick={onClick}>
      {children}
    </button>
  );
}

/** The checked-in render times as a race, with the full table and the method in dialogs. */
export function BenchmarkRace() {
  const [workload, setWorkload] = useState('all');
  const [open, setOpen] = useState<DialogName>();
  const close = useCallback(() => {
    setOpen(undefined);
  }, []);
  const show = (dialog: DialogName) => () => {
    setOpen(dialog);
  };
  return (
    <>
      <MonoRaceChart
        title="Time per diagram, relative to Ferrigura"
        description="Median render after warm-up. Shorter is faster."
        ariaLabel="Render time relative to Ferrigura"
        rows={rowsOf(timesOf(workload))}
        controls={
          <MonoSegmented
            label="Benchmark inputs"
            value={workload}
            options={workloads}
            onChange={setWorkload}
          />
        }
        actions={
          <>
            <DialogButton onClick={show('table')}>Every type in milliseconds</DialogButton>
            <DialogButton onClick={show('method')}>How we measured</DialogButton>
          </>
        }
        reportLink={<Link to="/comparisons/overview/">Read the full comparison →</Link>}
      />
      <Dialogs open={open} close={close} />
    </>
  );
}
