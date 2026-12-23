const fileUrls = import.meta.glob<string>('../data/diagrams/*.svg', {
  query: '?url',
  import: 'default',
  eager: true,
});

/** The address of a rendered file, for a link to the SVG on its own. */
export function urlOf(file: string) {
  const url = fileUrls[`../data/diagrams/${file}`];
  if (url === undefined) throw new Error(`No rendered file ${file}`);
  return url;
}
