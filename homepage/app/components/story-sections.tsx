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
      lead={
        <>
          <p>
            A diagram saved as an image falls behind the process it describes. When the review steps
            change, someone has to open a drawing tool and export a new picture, so the update tends
            to wait.
          </p>
          <p>
            With Mermaid, the diagram is text that changes in the same pull request as the code.
            Ferrigura turns that text into an SVG while your build runs. The flowchart below follows
            a draft through review: an approved draft goes to publication, and a revision returns to
            the same reviewer.
          </p>
        </>
      }
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>Review a diagram like code</h3>
          <p>
            Mermaid describes boxes and connections in plain text, one line per arrow. A reviewer
            reads the diff and sees exactly which path changed, without comparing two images side by
            side.
          </p>
        </div>
        <div>
          <h3>Publish the drawing once</h3>
          <p>
            Ferrigura reads that text, measures the labels and routes the lines in Rust. Readers get
            a finished SVG and download no diagram renderer. Choose Overview to see all ten types,
            then pick a drawing to read its source.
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
      lead={
        <>
          <p>
            Readers take small details in a diagram as meaning. In a straight chain of steps, a tiny
            bend between two boxes can look like a turn in the process. A decision placed off to one
            side can make one branch look more important than the other.
          </p>
          <p>
            Ferrigura&rsquo;s default rendering changes what the layout engine is given, not the
            engine itself: node sizes, spacing and padding. It aligns the boxes so the main path
            reads straight through, and gives shapes with a conventional meaning, such as decisions
            and data stores, a color of their own.
          </p>
        </>
      }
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
      lead={
        <>
          <p>
            Every box in a diagram is sized around its label. A longer label widens its box, and
            that can move an entire branch. If a viewer later shows the label in another font, the
            text no longer fits the box it was measured for.
          </p>
          <p>
            Ferrigura measures each label with a real font file and embeds the glyphs it used in the
            SVG, so the viewer draws the label in the font it was measured with. If your pages
            already load the same fonts, you can leave the font data out.
          </p>
        </>
      }
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>Measure before drawing</h3>
          <p>
            Use your own registered fonts or the verified defaults, Lexica Ultralegible and Atkinson
            Hyperlegible Mono. The SVG embeds a subset of each face with only the glyphs its labels
            use. The command line and Node.js download the defaults on first use and verify them;
            the Rust library reads local fonts only.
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
      tone="steel"
      lead={
        <>
          <p>
            Your team already knows where to look on a Mermaid diagram. When you move a manual from
            Mermaid to Ferrigura, you may want each arrow and label to stay where readers expect it,
            and change the look later, or not at all.
          </p>
          <p>
            The <code>compat</code> option draws Mermaid&rsquo;s geometry and colors instead of
            Ferrigura&rsquo;s own look, for each supported type. The diagram text stays the same. A
            few paint corrections, to fonts, fills and shadows, apply in both renderings, so compat
            follows Mermaid&rsquo;s geometry rather than every detail of its paint.
          </p>
        </>
      }
    >
      <MonoSpread layout="balanced">
        <div>
          <h3>One option per render</h3>
          <p>
            Set <code>compat: true</code> in Rust or Node.js, or pass <code>--compat</code> on the
            command line. Front matter and init directives cannot switch it, so the choice stays
            with whoever runs the render.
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
      lead={
        <>
          <p>
            A diagram drawn for a white page glares on a dark one. Rendering two files and swapping
            them means extra markup for every diagram, and a site with its own theme switch has to
            keep both in step.
          </p>
          <p>
            Choose light or dark when you render, or choose the automatic scheme. Then one SVG
            carries both palettes as CSS <code>light-dark()</code> colors, without a script. Inline
            in a page, it follows the page&rsquo;s <code>color-scheme</code>, so a theme toggle
            recolors it too. Opened on its own, it follows the reader&rsquo;s system setting.
          </p>
        </>
      }
    >
      <SchemeSheets />
      <p>
        CSS custom properties are scoped to each drawing. Put several diagrams on one page and their
        colors stay independent. Viewers without CSS variable support can read the colors on the
        elements themselves. An inline diagram on a page that declares no color scheme stays light.{' '}
        <Link to="/architecture/decisions/0011-themes-as-css-variables/">How themes work</Link>
      </p>
    </MonoChapter>
  );
}
