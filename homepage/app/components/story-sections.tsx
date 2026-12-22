import { ArdoLink as Link } from 'ardo/runtime';
import { MonoChapter, MonoCredit, MonoSheet, MonoSpread } from 'ferramenta-family/monografie';
import { draft, type as lettering, light, route } from 'ferramenta-family/photography/ferrigura';

import samples from '../data/diagram-samples.json';
import decision from '../data/diagrams/hierarchy-decision.svg?raw';
import { Beside } from './beside';
import { DiagramGallery, Drawing, FileContents, SchemeSheets } from './homepage-specimens';

/** The decision sample, shown as an example of the default rendering. */
function sampleOfDecision() {
  const sample = samples.hierarchy.samples.find(({ id }) => id === 'decision');
  if (sample === undefined) throw new Error('No decision sample');
  return sample;
}
const decisionSample = sampleOfDecision();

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

export function VisualHierarchy() {
  return (
    <MonoChapter
      id="visual-hierarchy"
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
      <Beside
        figure={
          <MonoSheet label="A decision and its two branches" className="fgr-sheet-paper">
            <Drawing svg={decision} label={decisionSample.description} />
          </MonoSheet>
        }
      >
        <h3>Keep the decision in the middle</h3>
        <p>
          The layout engine chooses layers and ordering. Ferrigura places a decision between its
          branches and aligns the point where they meet again. Labels sit in gaps along the arrows.
        </p>
        <h3>Make the shapes carry meaning</h3>
        <p>
          Color marks a decision, a boundary or a data store. In class diagrams, empty compartments
          are left out and subclasses can share an arrowhead.
        </p>
        <p>
          <Link to="/comparisons/visual-hierarchy/">See the same text in other renderers</Link>
          {' · '}
          <Link to="/architecture/decisions/0023-the-default-rendering/">
            How the default rendering works
          </Link>
        </p>
      </Beside>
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
      <Beside figure={<SchemeSheets />}>
        <h3>Set your own colors</h3>
        <p>
          Theme variables and class definitions override any of these colors. CSS custom properties
          are scoped to each drawing, so several diagrams on one page keep their colors apart.
        </p>
        <h3>Know the fallbacks</h3>
        <p>
          Viewers without CSS variable support can read the colors on the elements themselves. An
          inline diagram on a page that declares no color scheme stays light.
        </p>
        <p>
          <Link to="/architecture/decisions/0011-themes-as-css-variables/">How themes work</Link>
        </p>
      </Beside>
    </MonoChapter>
  );
}
