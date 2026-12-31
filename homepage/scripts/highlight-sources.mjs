import { highlightCode } from 'ardo/vite';
import { foundryTheme, paperTheme } from 'ferramenta-family/syntax';

import diagrams from '../app/data/diagram-samples.json' with { type: 'json' };
import comparison from '../app/data/layout-comparison.json' with { type: 'json' };
import comparisons from '../app/data/renderer-comparison.json' with { type: 'json' };
import runtimes from '../app/data/runtime-examples.json' with { type: 'json' };
import charts from '../app/data/size-charts.json' with { type: 'json' };

/** The sources of the light documentation pages, highlighted once without shipping a highlighter. */
export function paperSources() {
  const sources = [
    ...comparisons.gallery,
    ...comparisons.hierarchy,
    ...comparisons.cycles,
    ...comparison.examples,
    ...charts.charts,
  ];
  return highlight(new Map(sources.map(({ source }) => [source, 'mermaid'])), paperTheme);
}

/** The sources of the homepage, in the palette of its dark ground. */
export function foundrySources() {
  const sources = [
    diagrams.example,
    ...diagrams.samples,
    ...diagrams.hierarchy.samples,
    ...comparisons.cycles,
  ];
  // The text of a JSON or a YAML diagram is such a document after its first line.
  const inputs = new Map(
    sources.map(({ id, source }) => [source, id === 'json' || id === 'yaml' ? id : 'mermaid'])
  );
  inputs.set(diagrams.file.label, 'xml');
  for (const [language, text] of Object.entries(runtimes)) inputs.set(text, language);
  return highlight(inputs, foundryTheme);
}

async function highlight(inputs, theme) {
  const output = [];
  for (const [text, language] of inputs) {
    const rendered = await highlightCode(text, language, { theme });
    const html = rendered.split('<code>')[1]?.split('</code>')[0];
    if (!html?.includes('color:')) throw new Error(`Missing syntax colors for ${language}`);
    output.push({ text, html });
  }
  return output;
}
