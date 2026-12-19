import { highlightCode } from 'ardo/vite';
import { paperTheme } from 'ferramenta-family/syntax';

import diagrams from '../app/data/diagram-samples.json' with { type: 'json' };
import comparison from '../app/data/layout-comparison.json' with { type: 'json' };
import comparisons from '../app/data/renderer-comparison.json' with { type: 'json' };
import runtimes from '../app/data/runtime-examples.json' with { type: 'json' };
import charts from '../app/data/size-charts.json' with { type: 'json' };

/** Generate the gallery and runtime source once, without shipping a highlighter. */
export async function highlightedSources() {
  const sources = [
    ...diagrams.samples,
    ...diagrams.hierarchy.samples,
    ...comparison.examples,
    ...comparisons.cycles,
    ...charts.charts,
  ];
  const inputs = new Map(sources.map(({ source }) => [source, 'mermaid']));
  inputs.set(diagrams.file.label, 'xml');
  for (const [language, text] of Object.entries(runtimes)) inputs.set(text, language);
  const output = [];
  for (const [text, language] of inputs) {
    const rendered = await highlightCode(text, language, { theme: paperTheme });
    const html = rendered.split('<code>')[1]?.split('</code>')[0];
    if (!html?.includes('color:')) throw new Error(`Missing syntax colors for ${language}`);
    output.push({ text, html });
  }
  return output;
}
