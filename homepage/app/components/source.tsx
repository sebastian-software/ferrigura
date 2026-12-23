import syntax from '../data/source-code.json';

export type HighlightedSource = { text: string; html: string };

/** A block of repository-owned code, highlighted at build time. */
export function SourceBlock({
  sources,
  text,
  label,
}: {
  sources: readonly HighlightedSource[];
  text: string;
  label: string;
}) {
  const example = sources.find((entry) => entry.text === text);
  if (!example) throw new Error(`Missing highlighted source for ${label}`);
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- Long source lines scroll horizontally.
    <pre className="fgr-source" tabIndex={0} aria-label={label}>
      {/* oxlint-disable-next-line react/no-danger -- Only Ardo output from repository samples. */}
      <code dangerouslySetInnerHTML={{ __html: example.html }} />
    </pre>
  );
}

/** Code on a light documentation page. */
export function Source({ children, label }: { children: string; label: string }) {
  return <SourceBlock sources={syntax} text={children} label={label} />;
}
