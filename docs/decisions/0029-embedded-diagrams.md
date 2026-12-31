# 0029 Embedded diagrams

**Scope:** the `mermaid <id>["Title"] { … }` block of a flowchart or a state diagram, which draws another diagram in a node: which texts are blocks, what an embedded diagram inherits and how its drawing is set into the one around it. It does not cover the shape of the node, which the [flowchart page](../diagrams/flowchart.md#embedded-diagrams) describes, nor other diagram types, which take no blocks.

## Decision

- **An embedded diagram is a diagram of its own.** The host diagram's parser takes the block's text out before anything else reads it and keeps it in the model as written, with the line it starts on. The facade then reads and draws it as it would a text of its own, through the plugin of its type ([0020](./0020-diagram-types-as-plugins.md)), and hands the finished drawing to the host diagram's renderer. No renderer knows another one.
- **Blocks nest four deep.** The outermost block is at depth 1. A block at depth 5 is an error at its first line, folded or not.
- **The configuration comes from the host diagram.** An embedded diagram is drawn with the resolved configuration, theme, color scheme, fonts, time and layout engine of its host diagram. Its own front matter and directives can set the sections of the eleven diagram types (`sequence`, `pie`, …) and nothing else; a `theme` in such a section has no effect either. `Renderer::diagram_warnings` names what was ignored.
- **The limits of the site cover the whole text.** `maxTextSize` counts the text with its blocks, and `maxEdges` the edges of all flowcharts in it together.
- **Errors name the place in the whole text.** The line and the column of an error in a block are those of the text the user wrote. Blocks of types that this renderer does not draw are reported together, in one `Error::Unsupported`.
- **The drawing is a nested `<svg>` at its natural size,** on an opaque panel inside the node's frame. Its id is the id of the host diagram, `__` and the id of the block, in which every character other than an ASCII letter or digit is written as its code point in hexadecimal between underscores, so that no two drawings of a document share an id.
- **No rule of a host diagram reaches a diagram in it.** The panels and the drawings follow the host diagram's own content, which stands in a group with the class `host`, and the host diagram's rules select `#<id>>.host` instead of `#<id>`. A diagram without blocks has neither the group nor the longer selectors.
- **A folded block is not read.** `<id>@{ view: collapsed }` draws a small box with the title and the name of the type. Only its header is looked at, so the text can be of a type that ferrigura does not draw, or not a diagram at all.
- **Only a line that could mean nothing else opens a block.** The id starts with a letter, a digit or `_` and is one that the other statements of the host diagram can name, and the line ends in `{`. Mermaid 13 takes some more lines, which already have a meaning in one of the host diagrams.

## Why

The syntax and most of its rules are Mermaid 13's, whose users expect a block to look and to read as it does there.

A drawing as a nested document keeps each renderer as it is: it writes a root with an id that scopes its rules, as for a page with several diagrams. The one thing that does not carry over from such a page is the order of the ids, since the host diagram's id is above the drawing in it. Mermaid's rules select by the id and a class such as `.node`, and a `classDef` adds `!important`, so without the group a host diagram's `classDef node fill:red` would color the nodes of a flowchart in its block.

Weighed and not chosen: raising the specificity of the inner rules (a `!important` of the host diagram still wins); a shadow root (an SVG file cannot declare one); a `data:` image (it keeps links, text selection and fonts of the page out); merging the inner layout into the outer one (it would tie every renderer to the unified pipeline).

## Consequences

- `EmbeddedDiagram` is a part of the canonical models of the flowchart and the state diagram ([canonical-model.md](../canonical-model.md#embedded-diagrams)). A program that uses the parsers alone gets the text of a block, not its model.
- A program that registers only some plugins can embed only the types it registers.
- Every embedded diagram brings its own style sheet and font subsets, so a document grows with each block as a page with that many diagrams would.
- An embedded diagram is not animated. In an [animated](./0021-optional-svg-draw-animation.md) flowchart it appears with its node.

## Related

[0008](./0008-canonical-model-and-typed-views.md), [0011](./0011-themes-as-css-variables.md), [0020](./0020-diagram-types-as-plugins.md), [0023](./0023-the-default-rendering.md), [flowchart](../diagrams/flowchart.md#embedded-diagrams), [state](../diagrams/state.md).
