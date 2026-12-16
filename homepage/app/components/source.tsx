import syntax from '../data/source-code.json';

export function Source({ children, label }: { children: string; label: string }) {
  const example = syntax.find((entry) => entry.text === children);
  if (!example) throw new Error(`Missing highlighted source for ${label}`);
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- Long source lines scroll horizontally.
    <pre className="fgr-source" tabIndex={0} aria-label={label}>
      {/* oxlint-disable-next-line react/no-danger -- Only Ardo output from repository samples. */}
      <code dangerouslySetInnerHTML={{ __html: example.html }} />
    </pre>
  );
}
