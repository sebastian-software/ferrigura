import type { ReactNode } from 'ardo/react';

/** Text with a small drawing beside it: the drawing shows the look, nobody has to read it. */
export function Beside({ children, figure }: { children: ReactNode; figure: ReactNode }) {
  return (
    <div className="mono-wide fgr-beside">
      <div>{children}</div>
      {figure}
    </div>
  );
}
