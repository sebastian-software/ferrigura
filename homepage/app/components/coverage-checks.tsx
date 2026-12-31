import { useCallback, useState } from 'ardo/react';
import { monoGhostButton, MonoModal } from 'ferramenta-family/monografie';

import coverage from '../data/coverage.json';
import { grouped } from './homepage-data';

function CoverageTable() {
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- A scrollable region needs focus.
    <div className="fgr-table" role="region" aria-label="Checks per diagram type" tabIndex={0}>
      <table className="mono-table">
        <thead>
          <tr>
            <th scope="col">Type</th>
            <th scope="col">Layout</th>
            <th scope="col" className="mono-num">
              Ported specs passing
            </th>
            <th scope="col" className="mono-num">
              Read as Mermaid reads them
            </th>
          </tr>
        </thead>
        <tbody>
          {coverage.types.map((row) => (
            <tr key={row.type}>
              <th scope="row">{row.type}</th>
              <td>{row.layout.replaceAll('`', '')}</td>
              <td className="mono-num">{grouped(row.specs)}</td>
              <td className="mono-num">{row.parsed > 0 ? `${grouped(row.parsed)} inputs` : '—'}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** The parse agreement and ported specs per diagram type, from docs/diagrams/README.md. */
export function CoverageChecks() {
  const [open, setOpen] = useState(false);
  const close = useCallback(() => {
    setOpen(false);
  }, []);
  return (
    <>
      <button
        type="button"
        className={monoGhostButton}
        onClick={() => {
          setOpen(true);
        }}
      >
        See the checks for each type
      </button>
      <MonoModal
        open={open}
        title="Checks per diagram type"
        subtitle={`Against the syntax of Mermaid ${coverage.mermaid}, and of Mermaid 13 for JSON and YAML, from the diagram reference`}
        onClose={close}
      >
        <CoverageTable />
      </MonoModal>
    </>
  );
}
