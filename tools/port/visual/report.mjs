export function report({ changed, total, comparisons }) {
  // Comparison names are restricted to lowercase letters, digits, and hyphens by the input scan.
  const changedPairs = comparisons.filter((item) => item.changed > 0);
  const sections = changedPairs
    .map(
      ({ name, changed, total, baseline, candidate }) => `
    <details open>
      <summary><strong>${name}</strong> <span>${changed.toLocaleString('en-US')} of ${total.toLocaleString('en-US')} pixels changed</span></summary>
      <p>Baseline ${baseline.width} × ${baseline.height} · Candidate ${candidate.width} × ${candidate.height}</p>
      <label>View <select class="mode">
        <option value="slider">Slider</option>
        <option value="baseline">Baseline</option>
        <option value="candidate">Candidate</option>
        <option value="diff">Difference</option>
      </select></label>
      <label class="scrub">Reveal baseline <input type="range" min="0" max="100" value="50"></label>
      <div class="frame" data-mode="slider">
        <img class="candidate" src="${name}-candidate.png" alt="Candidate" loading="lazy">
        <img class="baseline" src="${name}-baseline.png" alt="Baseline" loading="lazy">
        <img class="diff" src="${name}-diff.png" alt="Changed pixels highlighted in pink" loading="lazy">
      </div>
    </details>`
    )
    .join('');

  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self' file:; base-uri 'none'">
  <title>Diagram visual comparison</title>
  <style>
    :root { color-scheme: light; font-family: system-ui, sans-serif; background: #f3f5f8; color: #172335; }
    body { max-width: 76rem; margin: 3rem auto; padding: 0 1rem; }
    h1 { margin-bottom: .5rem; }
    details { margin: .75rem 0; padding: 1rem; border: 1px solid #c5cdd9; border-radius: .5rem; background: #fff; }
    summary { cursor: pointer; }
    summary span { color: #495971; margin-inline-start: .5rem; }
    label { display: inline-flex; gap: .5rem; align-items: center; margin-inline-end: 1rem; }
    [hidden] { display: none; }
    .frame { --split: 50%; display: grid; width: fit-content; max-width: 100%; margin-top: 1rem; }
    .frame img { display: none; grid-area: 1 / 1; max-width: 100%; height: auto; }
    .frame[data-mode="slider"] :is(.baseline, .candidate),
    .frame[data-mode="baseline"] .baseline,
    .frame[data-mode="candidate"] .candidate,
    .frame[data-mode="diff"] .diff { display: block; }
    .frame[data-mode="slider"] .baseline { clip-path: inset(0 calc(100% - var(--split)) 0 0); }
    .frame[data-mode="slider"]::after {
      content: ""; grid-area: 1 / 1; border-left: 2px solid #147ce5; margin-left: var(--split);
      z-index: 1; pointer-events: none;
    }
  </style>
</head>
<body>
  <main>
    <h1>Diagram visual comparison</h1>
    <p>${changed.toLocaleString('en-US')} of ${total.toLocaleString('en-US')} pixels changed. ${changedPairs.length} of ${comparisons.length} comparisons changed.</p>
    ${sections}
  </main>
  <script>
    for (const section of document.querySelectorAll('details')) {
      const mode = section.querySelector('.mode');
      const scrub = section.querySelector('.scrub');
      const slider = scrub.querySelector('input');
      const frame = section.querySelector('.frame');
      function updateMode() {
        frame.dataset.mode = mode.value;
        scrub.hidden = mode.value !== 'slider';
      }
      function updateSplit() {
        frame.style.setProperty('--split', slider.value + '%');
      }
      mode.addEventListener('change', updateMode);
      slider.addEventListener('input', updateSplit);
      updateMode();
      updateSplit();
    }
  </script>
</body>
</html>
`;
}
