import { ArdoLink as Link } from 'ardo/runtime';
import { MonoChapter, MonoCredit, MonoSpread } from 'ferramenta-family/monografie';
import { draft, type as lettering, light, route } from 'ferramenta-family/photography/ferrigura';

import samples from '../data/diagram-samples.json';
import { DesignSchemeSheets, DesignSheets } from './design-specimens';
import { DiagramGallery, FileContents, SchemeSheets } from './homepage-specimens';

export function Explainer() {
  return (
    <MonoChapter
      id="example"
      label="From text to SVG"
      title="Follow a draft through review."
      photo={{ ...draft, position: 'right' }}
      lead="An approved draft goes straight to publication. Follow the other branch to see how revisions return to the same reviewer."
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>Review a diagram like code</h3>
          <p>
            Mermaid describes boxes and connections in plain text. When the review process changes,
            the author can update the diagram in the same pull request. Reviewers see exactly which
            path changed.
          </p>
        </div>
        <div>
          <h3>Publish the drawing once</h3>
          <p>
            Ferrigura reads that text, measures labels and routes the lines in Rust. Your build
            writes an SVG. Readers can see it without downloading a diagram renderer. Pick a diagram
            below to compare the source and result.
          </p>
        </div>
      </MonoSpread>
      <DiagramGallery />
      <MonoCredit>
        <Link to="/guide/getting-started/">Render your first diagram</Link>
      </MonoCredit>
    </MonoChapter>
  );
}

export function Design() {
  return (
    <MonoChapter
      id="design-mode"
      label="Visual hierarchy"
      bridge="Choosing the types settles what to draw, not how a reader should follow it."
      title="Which way should the eye go?"
      photo={{ ...route, position: 'left' }}
      lead="Take a straight chain of steps. A tiny bend between two boxes can look like a turn in the process. Ferrigura aligns the boxes so the main path reads straight through."
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>Keep the decision in the middle</h3>
          <p>
            The layout engine chooses layers and ordering. Ferrigura places a decision between its
            branches and aligns the point where they meet again. Labels sit in gaps along the
            arrows.
          </p>
        </div>
        <div>
          <h3>Make the shapes carry meaning</h3>
          <p>
            Color marks a decision, a boundary or a data store. Follow the examples from a pipeline
            to a class diagram. Classes leave out empty compartments and subclasses can share an
            arrowhead.
          </p>
        </div>
      </MonoSpread>
      <DesignSheets />
      <p>
        Here is the same decision on two backgrounds. The outline, label and branch colors change
        together. You can override them with theme variables and class definitions.
      </p>
      <DesignSchemeSheets />
      <MonoCredit>
        <Link to="/architecture/decisions/0023-the-default-rendering/">
          How the default rendering works
        </Link>
      </MonoCredit>
    </MonoChapter>
  );
}

export function Text() {
  return (
    <MonoChapter
      id="text"
      label="Typography"
      bridge="Straight paths depend on boxes, and boxes depend on their labels."
      title="The font is part of the drawing."
      photo={{ ...lettering, position: 'right' }}
      lead="A longer label changes the width of its box. That can move an entire branch. The font Ferrigura uses to measure a label goes into the file with it."
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>Measure before drawing</h3>
          <p>
            Use your own registered fonts or the verified defaults, Lexica Ultralegible and Atkinson
            Hyperlegible Mono. For TrueType fonts the renderer embeds a subset containing the glyphs
            it uses. CFF and CFF2 faces are embedded whole.
          </p>
          <Link to="/guide/fonts/">Prepare fonts for offline builds</Link>
        </div>
        <div>
          <h3>Keep words selectable</h3>
          <p>
            The flowchart above contains {samples.file.htmlElements} HTML elements. Its labels are
            SVG text. Inline the drawing and a reader can select “Approved?” and copy it straight
            into a bug report.
          </p>
          <Link to="/architecture/decisions/0010-text-measurement-and-fonts/">
            How labels are measured
          </Link>
        </div>
      </MonoSpread>
      <FileContents />
    </MonoChapter>
  );
}

export function Modes() {
  return (
    <MonoChapter
      id="flowchart-mode"
      label="Compatibility"
      bridge="Ferrigura’s own look is one choice; a familiar Mermaid layout is the other."
      title="Keep a familiar layout."
      align="end"
      tone="graphite"
      lead="Your team already knows where to look on a Mermaid diagram. When migrating a manual, you may want each arrow and label to stay in its familiar place."
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>One option per render</h3>
          <p>
            Set <code>compat: true</code> or pass <code>--compat</code> on the command line.
            Ferrigura follows Mermaid’s geometry and colors for supported types. The source stays
            the same.
          </p>
          <Link to="/comparisons/default-look/">Compare default and compat</Link>
        </div>
        <div>
          <h3>Inspect the differences</h3>
          <p>
            Mermaid spreads connection points across an edge. Ferrigura’s default groups outgoing
            arrows at the center. Drag the divider on the comparison page to inspect the alignment.
          </p>
          <Link to="/comparisons/side-by-side/">Overlay the two renderers</Link>
        </div>
      </MonoSpread>
      <Link to="/architecture/decisions/0019-mermaid-geometry-with-compat/">
        What compat preserves
      </Link>
    </MonoChapter>
  );
}

export function Schemes() {
  return (
    <MonoChapter
      id="schemes"
      label="Color"
      bridge="With the shapes in place, the colors still have to suit the reader’s page."
      title="One file for day and night."
      photo={{ ...light, position: 'left' }}
      lead="Choose light or dark when you render. With the automatic scheme, one SVG carries both palettes and follows the reader’s system setting without a script."
    >
      <SchemeSheets />
      <p>
        CSS custom properties are scoped to each drawing. Put several diagrams on one page and their
        colors stay independent. Viewers without CSS variable support can read the colors on the
        elements themselves.{' '}
        <Link to="/architecture/decisions/0011-themes-as-css-variables/">How themes work</Link>
      </p>
    </MonoChapter>
  );
}
