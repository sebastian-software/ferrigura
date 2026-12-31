/* eslint-disable security/detect-non-literal-fs-filename -- Paths are a fresh temporary directory and fixed files in this repository. */
// Renders every homepage diagram from the current Rust source. The generated
// files are checked against the same source.
// Coordinates may differ by 0.01 on another architecture (published-output.mjs).
import assert from 'node:assert/strict';
import { mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { format } from 'oxfmt';

import { compareOutput } from './published-output.mjs';
import { createSourceRenderer } from './source-renderer.mjs';

const check = process.argv.includes('--check');
const provenance = 'Ferrigura (repository source)';
const target = new URL('../app/data/diagram-samples.json', import.meta.url);
const svgDirectory = new URL('../app/data/diagrams/', import.meta.url);
const recorded = check ? JSON.parse(await readFile(target, 'utf8')) : undefined;
const platform = `${process.platform}-${process.arch}`;

/** The drawing beside its text at the top of the page. */
const opening = {
  id: 'release',
  label: 'Release',
  description:
    'A push builds the docs and draws the diagrams. If every link resolves, the site is published. Otherwise the author fixes the page and the docs build again.',
  source: `flowchart TD
  push([Push to main]) --> build[Build the docs]
  build --> draw[Draw the diagrams]
  draw --> links{Links resolve?}
  links -->|yes| store[(Static site)]
  links -->|no| fix[Fix the page]
  fix --> build
  store --> live([Docs are live])
`,
};

/**
 * The gallery: one everyday diagram of each of the twelve types, each with a plain description.
 * The quadrant and XY charts write their colors as attributes, so `auto` draws only their light
 * set (docs/diagrams/quadrant.md, docs/diagrams/xychart.md); they name the page's dark scheme.
 */
const gallery = [
  {
    id: 'flowchart',
    label: 'Flowchart',
    description:
      'A draft goes through review. Approval leads to publication. A request for changes sends the draft back for another review.',
    source: `flowchart LR
  draft([Draft]) --> review[Review] --> decision{Approved?}
  decision -->|Yes| publish[Publish] --> live([Live])
  decision -->|No| revise[Revise] --> review
`,
  },
  {
    id: 'sequence',
    label: 'Sequence',
    description:
      'The API checks the cache for a profile. On a miss it retries the lookup up to three times before returning the result.',
    source: `sequenceDiagram
  participant App
  participant API
  participant Cache
  App->>API: Load profile
  API->>Cache: Find profile
  alt Cache hit
    Cache-->>API: Profile
    API-->>App: Profile
  else Cache miss
    loop Up to 3 attempts
      API->>API: Fetch profile
    end
    API-->>App: Result
  end
`,
  },
  {
    id: 'class',
    label: 'Class',
    description:
      'PDFExport and SVGExport implement the same export method with different settings.',
    source: `classDiagram
  class Exporter {
    <<interface>>
    +export() File
  }
  class PDFExport {
    -String format
    -int dpi
    +export() File
  }
  class SVGExport {
    -bool optimize
    -String title
    +export() File
  }
  Exporter <|.. PDFExport
  Exporter <|.. SVGExport
`,
  },
  {
    id: 'state',
    label: 'State',
    description:
      'A page starts as a draft, goes to review, returns to draft when changes are requested, and is published, then archived.',
    source: `stateDiagram-v2
  [*] --> Draft
  state Editorial {
    Draft --> Review: submit
    Review --> Draft: request changes
  }
  Review --> Published: approve
  Published --> Archived: retire
  Archived --> [*]
`,
  },
  {
    id: 'er',
    label: 'Entity relationship',
    description:
      'A customer places orders. Each line uses the order ID and a line number as its primary key.',
    source: `erDiagram
  direction LR
  CUSTOMER ||..o{ ORDER : places
  ORDER ||--|{ LINE : contains
  CUSTOMER {
    uuid id PK
    text name
    text email UK
  }
  ORDER {
    uuid id PK
    uuid customer_id FK
    date datePlaced
    text status
  }
  LINE {
    uuid order_id PK, FK
    int number PK
    text item
    int quantity
  }
`,
  },
  {
    id: 'gantt',
    label: 'Gantt',
    description:
      'A guide is drafted and its diagrams drawn at the same time; review follows both, and the guide is published once review ends.',
    source: `gantt
  dateFormat YYYY-MM-DD
  axisFormat %b %d
  todayMarker off
  section Writing
    Draft the guide: draft, 2026-03-02, 5d
    Draw the diagrams: diagrams, 2026-03-02, 4d
  section Release
    Review: review, after draft diagrams, 3d
    Publish: milestone, after review, 0d
`,
  },
  {
    id: 'mindmap',
    label: 'Mindmap',
    description:
      'A release plan with colored branches for code, testing, documentation, and outreach. Each task appears as plain text.',
    source: `mindmap
  Release
    Code
      New shapes
      Faster layout
      Bug fixes
    Testing
      Snapshots
      Benchmarks
    Docs
      Guide
      Changelog
    Outreach
      Blog post
      Demo
      Release notes
`,
  },
  {
    id: 'json',
    label: 'JSON',
    description:
      'The settings of a documentation site. The document is one box, and its theme, its two languages and the options of its search are boxes of their own.',
    source: `json
{
  "title": "Field guide",
  "version": 2.4,
  "draft": false,
  "theme": {
    "accent": "#b5512e",
    "font": "Lexica"
  },
  "languages": [
    { "code": "en", "name": "English" },
    { "code": "fr", "name": "French" }
  ],
  "search": {
    "enabled": true,
    "limit": 20,
    "fallback": null
  }
}
`,
  },
  {
    id: 'yaml',
    label: 'YAML',
    description:
      'The settings of three services. The web server and the worker take the same defaults through an alias, so both rows share one dashed line to that box.',
    source: `yaml
defaults: &defaults
  restart: always
  timeout: 30s
web:
  image: nginx
  ports: [80, 443]
  settings: *defaults
worker:
  command: |
    ./migrate
    ./work --queue mail
  settings: *defaults
database:
  image: postgres
`,
  },
  {
    id: 'pie',
    label: 'Pie',
    description:
      'Where the diagrams of a documentation site come from: most are flowcharts, then sequence, class and state diagrams.',
    source: `pie title Diagrams in the guide
  "Flowchart" : 42
  "Sequence" : 18
  "Class" : 9
  "State" : 6
`,
  },
  {
    id: 'quadrant',
    label: 'Quadrant',
    scheme: 'dark',
    description:
      'Four pages of a guide placed by how often they are read and how out of date they are; the setup page is read most and needs an update.',
    source: `quadrantChart
  title Which pages to update first
  x-axis Rarely read --> Often read
  y-axis Up to date --> Out of date
  quadrant-1 Update now
  quadrant-2 Plan an update
  quadrant-3 Leave as is
  quadrant-4 Keep an eye on
  Setup: [0.8, 0.75]
  Themes: [0.35, 0.6]
  API reference: [0.7, 0.25]
  Changelog: [0.2, 0.15]
`,
  },
  {
    id: 'xychart',
    label: 'XY chart',
    scheme: 'dark',
    description:
      'Diagrams rendered per month in a documentation build, from January to June, as bars with a line over them; the number grows every month.',
    source: `xychart-beta
  title "Diagrams rendered per month"
  x-axis [Jan, Feb, Mar, Apr, May, Jun]
  y-axis "Diagrams" 0 --> 500
  bar [120, 180, 210, 290, 360, 430]
  line [120, 180, 210, 290, 360, 430]
`,
  },
];

/** Ferrigura's own look: three flowcharts, a state and a class diagram. */
const hierarchySamples = [
  {
    id: 'pipeline',
    label: 'Pipeline',
    description:
      'Diagram text is parsed and its labels measured. One of three layouts follows, the SVG is painted and written to a file; a syntax error is reported instead.',
    source: `flowchart LR
  text([Diagram text]) --> parse[Parse]
  parse --> measure[Measure the labels]
  measure --> flow[Lay out a flowchart]
  measure --> sequence[Lay out a sequence]
  measure --> other[Lay out another type]
  flow --> paint[Paint the SVG]
  sequence --> paint
  other --> paint
  paint --> file[(SVG file)]
  parse -. syntax error .-> report[Report the line]
`,
  },
  {
    id: 'decision',
    label: 'Decision',
    description:
      'A reader opens a page. A page in the cache is taken from there, another one is rendered first; either way the page is sent and shown.',
    source: `flowchart TD
  open([Reader opens a page]) --> cached{In the cache?}
  cached -->|yes| stored[Take the stored page]
  cached -->|no| render[Render the page]
  stored --> send[Send the page]
  render --> send
  send --> shown([Page shown])
`,
  },
  {
    id: 'review',
    label: 'Review',
    description:
      'A guide is written, reviewed, approved and published, and the release is announced. Requested changes send it back to writing, and a typo fix is published at once.',
    source: `flowchart TD
  write[Write the guide] --> review[Review it]
  review --> approve[Approve it]
  approve --> publish[Publish it]
  write -->|typo fix| publish
  review -->|changes requested| write
  publish --> announce([Announce the release])
`,
  },
  {
    id: 'state',
    label: 'States',
    description:
      'A guide starts as a draft. Submitting it puts it in review, where it is approved and published or sent back with requested changes. A published guide is archived at the end. A note says that two editors read every guide.',
    source: `stateDiagram-v2
  [*] --> Draft
  Draft --> Review : submit
  Review --> Draft : request changes
  Review --> Published : approve
  Published --> Archived : archive
  Archived --> [*]
  note right of Review
    Two editors read
    every guide.
  end note
`,
  },
  {
    id: 'classes',
    label: 'Classes',
    description:
      'Shape is an interface with an area. Circle and the abstract class Polygon realize it, and Triangle and Rectangle are polygons.',
    source: `classDiagram
  class Shape {
    <<interface>>
    +area() double
  }
  class Polygon {
    <<abstract>>
    #List~Point~ vertices
    +perimeter() double
  }
  class Circle {
    -double radius
    +area() double
  }
  class Triangle {
    +area() double
  }
  class Rectangle {
    -double width
    -double height
    +area() double
  }
  Shape <|.. Circle
  Shape <|.. Polygon
  Polygon <|-- Triangle
  Polygon <|-- Rectangle
`,
  },
];

const renderer = await createSourceRenderer();
try {
  const svgs = new Map();
  /** Renders twice, checks the contract the page describes, and keeps the file. */
  const render = (file, source, colorScheme) => {
    const options = { colorScheme, id: `homepage-${file}` };
    const svg = renderer.render(source, options);
    assert.equal(svg, renderer.render(source, options), `${file} must render the same twice`);
    if (colorScheme === 'auto')
      assert.match(svg, /light-dark\(/, `${file} does not carry both palettes`);
    assert.match(svg, /<text\b/, `${file} has no SVG text`);
    assert.match(svg, /@font-face/, `${file} embeds no font`);
    assert.doesNotMatch(svg, /<foreignObject\b|<script\b/, `${file} contains HTML or script`);
    svgs.set(`${file}.svg`, svg);
    return `${file}.svg`;
  };

  // The page's own drawings carry both palettes and take the one of the pane they stand on.
  const example = { ...opening, file: render(opening.id, opening.source, 'auto') };
  const samples = gallery.map(({ scheme = 'auto', ...sample }) => {
    const file = render(sample.id, sample.source, scheme);
    const [width, height] = /viewBox="\S+ \S+ (\S+) (\S+)"/.exec(svgs.get(file)).slice(1);
    // A drawing far wider than tall stands below its text, not beside it.
    return { ...sample, scheme, wide: width / height > 2.2, file };
  });
  // render-comparisons.mjs draws these beside the other renderers.
  const hierarchy = { samples: hierarchySamples };
  const sequence = gallery.find(({ id }) => id === 'sequence');
  const schemes = {
    source: sequence.source,
    description: sequence.description,
    light: render('scheme-light', sequence.source, 'light'),
    dark: render('scheme-dark', sequence.source, 'dark'),
  };

  // What one file carries, counted in the drawing at the top of the page.
  const svg = svgs.get(example.file);
  const fonts = [...svg.matchAll(/url\(data:font\/[a-z0-9]+;base64,([A-Za-z0-9+/=]+)\)/g)];
  // The decision node's label: each word placed at the width the default font gives it.
  const node = svg.slice(svg.indexOf('-flowchart-links-'));
  const label = /<g class="label"[^>]*>[\s\S]*?<\/text><\/g><\/g>/.exec(node)?.[0];
  assert(label, 'The drawing has no label for its decision node');
  const file = {
    sample: example.id,
    bytes: Buffer.byteLength(svg),
    fontFaces: fonts.length,
    fontBytes: fonts.reduce((total, [, data]) => total + Buffer.from(data, 'base64').length, 0),
    textElements: svg.match(/<text\b/g).length,
    htmlElements: svg.match(/<foreignObject\b/g)?.length ?? 0,
    scripts: svg.match(/<script\b/g)?.length ?? 0,
    // One label as it stands in the file, indented at each tag for reading.
    label: indent(label),
  };
  assert(file.fontFaces > 0 && file.fontBytes > 0, 'The drawing embeds no font data');

  const exact = !check || recorded.platform === platform;
  // Elsewhere the check compares against the recording; a digit more or less in
  // a coordinate may change the file's size by a few bytes.
  if (!exact) file.bytes = recorded.file.bytes;
  const data = {
    renderedWith: { ferrigura: 'repository source' },
    platform: check ? recorded.platform : platform,
    example,
    samples,
    hierarchy,
    schemes,
    file,
  };
  const formatted = await format('diagram-samples.json', JSON.stringify(data));
  assert.equal(formatted.errors.length, 0);

  if (check) {
    const json = await readFile(target, 'utf8');
    compare({ actual: json, expected: formatted.code, label: 'diagram-samples.json', exact });
    const entries = await readdir(svgDirectory);
    const committed = entries.filter((entry) => entry.endsWith('.svg'));
    assert.deepEqual(committed.toSorted(), [...svgs.keys()].toSorted(), 'The SVG files drifted');
    for (const [entry, content] of svgs) {
      const actual = await readFile(new URL(entry, svgDirectory), 'utf8');
      compare({ actual, expected: content, label: entry, exact });
    }
    console.log(
      `Verified ${svgs.size} homepage diagrams against ${provenance}${exact ? '' : ` (${platform}, numbers within 0.01 of ${recorded.platform})`}.`
    );
  } else {
    await rm(svgDirectory, { recursive: true, force: true });
    await mkdir(svgDirectory, { recursive: true });
    for (const [entry, content] of svgs) await writeFile(new URL(entry, svgDirectory), content);
    await writeFile(target, formatted.code);
    console.log(`Wrote ${svgs.size} homepage diagrams rendered by ${provenance}.`);
  }
} finally {
  await renderer.remove();
}

/** Breaks a fragment of SVG markup at its tags and indents it by depth. */
function indent(markup) {
  const lines = [];
  let depth = 0;
  let open = false;
  for (const piece of markup.split(/(?=<)/)) {
    if (piece.startsWith('</')) {
      depth--;
      // An element without child elements closes on its own line.
      if (open) lines[lines.length - 1] += piece;
      else lines.push(`${'  '.repeat(depth)}${piece}`);
      open = false;
      continue;
    }
    lines.push(`${'  '.repeat(depth)}${piece}`);
    open = !piece.endsWith('/>');
    if (open) depth++;
  }
  return lines.join('\n');
}

function compare({ actual, expected, label, exact }) {
  const message = `${label} drifted from ${provenance}; run pnpm sample:write`;
  compareOutput({ actual, expected, label, exact, message });
}
