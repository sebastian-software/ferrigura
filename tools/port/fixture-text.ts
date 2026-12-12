/**
 * The fixture text as the e2e viewer hands it to Mermaid: `mermaid.run` reads the element's HTML
 * and decodes its character references with `entityDecode`. Protect raw diagram syntax such as
 * `<br>` from HTML parsing so the only change to the text is reference decoding.
 */
export function decodeFixtureText(text: string, dom: Document = document): string {
  if (!text.includes('&')) return text;
  const decoder = dom.createElement('div');
  decoder.innerHTML = escape(text).replace(/%26/g, '&').replace(/%23/g, '#').replace(/%3B/g, ';');
  return unescape(decoder.textContent ?? '');
}
