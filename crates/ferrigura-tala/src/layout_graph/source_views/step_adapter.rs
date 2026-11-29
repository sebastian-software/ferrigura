// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter.go.

use serde::Deserialize;

use super::{GraphArena, SequenceEdgeFacts, ViewId, cluster_optimization::source_mul_add};
use crate::Error;
use crate::layout_graph::{geometry::go_max, source_sequences::StepPaint};
use crate::limits::Cancellation;
use crate::ovg_seed::D2ShapeKind;

/// The renderer decodes CSS into this alpha channel before layout. Unknown
/// solid colors retain the normal opaque default, including theme paint keys.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub(crate) enum StepPaintAlpha {
    #[default]
    OpaqueDefault,
    Solid(u8),
    Gradient(Vec<u8>),
    InvalidGradient,
}

impl StepPaintAlpha {
    pub(crate) fn bounds(&self) -> [u8; 2] {
        match self {
            Self::OpaqueDefault => [255, 255],
            Self::Solid(alpha) => [*alpha, *alpha],
            Self::Gradient(stops) => [
                stops.iter().copied().min().unwrap_or(u8::MAX),
                stops.iter().copied().max().unwrap_or_default(),
            ],
            Self::InvalidGradient => [0, 255],
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub(crate) enum StepOpacity {
    Parsed(f64),
    Invalid,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct StepTheme {
    pub(crate) container_dots: bool,
    pub(crate) all_paper: bool,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StepStrokeWidth {
    pub(crate) integer: i64,
    pub(crate) tween_offset: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AuthoredStepNode {
    pub(crate) step: bool,
    pub(crate) order: i64,
    pub(crate) z_index: i64,
    pub(crate) has_icon: bool,
    pub(crate) has_authored_text: Option<bool>,
    pub(crate) opacity: Option<StepOpacity>,
    pub(crate) fill: StepPaintAlpha,
    pub(crate) stroke: StepPaintAlpha,
    pub(crate) stroke_width: Option<StepStrokeWidth>,
    pub(crate) fill_pattern: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AuthoredStepEdge {
    pub(crate) tooltip: bool,
    pub(crate) link: bool,
    pub(crate) icon: bool,
    pub(crate) classes: bool,
    pub(crate) arrowhead_attributes: [bool; 2],
    pub(crate) z_index: i64,
    pub(crate) styled: bool,
    pub(crate) opacity: Option<StepOpacity>,
    pub(crate) stroke: Option<String>,
}

impl AuthoredStepNode {
    fn unpainted(&self, theme: StepTheme, container: bool) -> bool {
        let [_, high] = self.fill.bounds();
        let invisible_outline = self
            .stroke_width
            .is_some_and(|width| width.integer as f64 + width.tween_offset <= 0.0)
            || self.stroke.bounds()[1] == 0;
        let has_pattern = self.fill_pattern.as_deref().map_or_else(
            || {
                if theme.container_dots {
                    container
                } else {
                    theme.all_paper
                }
            },
            |pattern| !pattern.is_empty() && !pattern.eq_ignore_ascii_case("none"),
        );
        high == 0 && invisible_outline && !has_pattern
    }

    fn invisible(&self, unpainted: bool, label_blank: bool) -> bool {
        matches!(self.opacity, Some(StepOpacity::Parsed(0.0)))
            || label_blank && !self.has_icon && unpainted
    }

    fn paint(&self) -> Option<StepPaint> {
        self.step.then(|| {
            let opacity = match self.opacity {
                None => 1.0,
                Some(StepOpacity::Parsed(value)) => value,
                Some(StepOpacity::Invalid) => 0.0,
            };
            let [low, _] = self.fill.bounds();
            StepPaint {
                order: self.order,
                z_index: self.z_index,
                opaque: source_mul_add(-f64::from(low), opacity, 255.0) <= 3.0,
            }
        })
    }
}

impl GraphArena {
    /// Installs authored Step paint and transition facts before Prescale and
    /// AddSequences. Caption dimensions and endpoint bindings already belong
    /// to the measured arena. Side-decoration spacing uses those live records.
    pub(crate) fn apply_source_step_metadata(
        &mut self,
        view: ViewId,
        nodes: &[(usize, AuthoredStepNode)],
        edges: &[(usize, AuthoredStepEdge)],
        theme: StepTheme,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        check(cancellation)?;
        let graph = self.view(view);
        if nodes.len() != graph.nodes.len()
            || edges.len() != graph.edges.len()
            || !graph
                .nodes
                .iter()
                .zip(nodes)
                .all(|(expected, (slot, _))| expected == slot)
            || !graph
                .edges
                .iter()
                .zip(edges)
                .all(|(expected, (slot, _))| expected == slot)
        {
            return Err(Error::InvalidGraph);
        }

        let mut unpainted = vec![false; self.node_state.len()];
        let mut step = vec![false; self.node_state.len()];
        let mut node_updates = Vec::with_capacity(nodes.len());
        for (slot, authored) in nodes {
            check(cancellation)?;
            let body = &self.ordered_graph.nodes[*slot];
            let body_unpainted = authored.unpainted(theme, self.node_state[*slot].is_container);
            unpainted[*slot] = body_unpainted;
            step[*slot] = authored.step;
            let label_blank = authored.has_authored_text.map_or_else(
                || {
                    body.label
                        .as_ref()
                        .is_none_or(|label| label.text.is_empty())
                },
                |has_text| !has_text,
            );
            let invisible = authored.invisible(body_unpainted, label_blank);
            node_updates.push((*slot, invisible, authored.paint()));
        }

        let mut edge_updates = Vec::with_capacity(edges.len());
        for (slot, authored) in edges {
            check(cancellation)?;
            let record = &self.ordered_graph.edges[*slot];
            let both_steps = step[record.from] && step[record.to];
            let between_unpainted_steps =
                both_steps && (unpainted[record.from] || unpainted[record.to]);
            let keep_explicit = authored.tooltip
                || authored.link
                || authored.icon
                || authored.classes
                || authored
                    .arrowhead_attributes
                    .into_iter()
                    .any(|present| present)
                || authored.z_index != 0
                || between_unpainted_steps;
            let opacity_zero = matches!(authored.opacity, Some(StepOpacity::Parsed(0.0)));
            let invisible = opacity_zero
                || authored
                    .stroke
                    .as_deref()
                    .is_some_and(|stroke| stroke.eq_ignore_ascii_case("transparent"));
            let facts = SequenceEdgeFacts {
                keep_explicit,
                invisible,
                table_column: self
                    .edge_columns
                    .get(slot)
                    .is_some_and(|columns| columns.iter().any(Option::is_some)),
                arrow_captioned: self
                    .edge_endpoint_labels
                    .get(slot)
                    .is_some_and(|labels| labels.size.iter().any(Option::is_some)),
                styled: authored.styled,
                nonstandard_arrowhead: self.edge_arrowheads.get(slot).is_some_and(|heads| {
                    heads
                        .iter()
                        .any(|head| !matches!(head.as_str(), "" | "none" | "triangle"))
                }),
            };
            let (mut width, mut height) = (record.min_width, record.min_height);
            if opacity_zero {
                width = 0.0;
                height = 0.0;
            } else if both_steps {
                width = go_max(
                    width,
                    self.source_step_decoration_gap(record.from, record.to),
                );
            }
            edge_updates.push((*slot, facts, width, height));
        }
        check(cancellation)?;

        for (slot, invisible, paint) in node_updates {
            let node = &mut self.node_state[slot];
            node.invisible = invisible;
            node.step_paint = paint;
            node.is_sequence_step = step[slot];
            if node.is_sequence_step {
                node.source_shape = Some(D2ShapeKind::Step);
                node.source_shape_is_unset = false;
            }
        }
        for (slot, facts, width, height) in edge_updates {
            let edge = &mut self.ordered_graph.edges[slot];
            edge.min_width = width;
            edge.min_height = height;
            self.sequence_edge_facts.insert(slot, facts);
        }
        Ok(())
    }
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_step_default_solid_gradient_and_patterns_determine_paint() {
        let mut step = AuthoredStepNode {
            step: true,
            order: 2,
            z_index: 3,
            fill: StepPaintAlpha::Gradient(vec![0, 128, 255]),
            stroke: StepPaintAlpha::Solid(0),
            ..Default::default()
        };
        assert!(!step.unpainted(StepTheme::default(), false));
        assert!(!step.paint().unwrap().opaque);
        step.fill = StepPaintAlpha::Gradient(vec![0, 0]);
        assert!(step.unpainted(StepTheme::default(), false));
        assert!(step.invisible(true, true));
        assert!(!step.invisible(true, false));
        step.fill_pattern = Some("dots".into());
        assert!(!step.unpainted(StepTheme::default(), false));
        step.fill_pattern = Some("NONE".into());
        assert!(step.unpainted(
            StepTheme {
                all_paper: true,
                ..StepTheme::default()
            },
            false
        ));
        step.fill_pattern = None;
        assert!(!step.unpainted(
            StepTheme {
                all_paper: true,
                ..StepTheme::default()
            },
            false
        ));
        assert!(step.unpainted(
            StepTheme {
                container_dots: true,
                ..StepTheme::default()
            },
            false
        ));
        assert!(!step.unpainted(
            StepTheme {
                container_dots: true,
                ..StepTheme::default()
            },
            true
        ));

        step.fill = StepPaintAlpha::OpaqueDefault;
        step.opacity = Some(StepOpacity::Parsed(0.99));
        let paint = step.paint().unwrap();
        assert_eq!([paint.order, paint.z_index], [2, 3]);
        assert!(paint.opaque);
        step.opacity = Some(StepOpacity::Parsed(0.5));
        assert!(!step.paint().unwrap().opaque);
        step.opacity = Some(StepOpacity::Invalid);
        assert!(!step.paint().unwrap().opaque);
        assert!(!step.invisible(false, false));
    }

    #[test]
    fn source_step_visible_subpixel_outline_prevents_unpainted_transition() {
        let mut step = AuthoredStepNode {
            step: true,
            fill: StepPaintAlpha::Solid(0),
            stroke: StepPaintAlpha::Solid(255),
            stroke_width: Some(StepStrokeWidth {
                integer: 0,
                tween_offset: 0.0,
            }),
            ..Default::default()
        };
        assert!(step.unpainted(StepTheme::default(), false));
        for (integer, tween_offset) in [(0, 0.25), (0, 0.5), (1, -0.25)] {
            step.stroke_width = Some(StepStrokeWidth {
                integer,
                tween_offset,
            });
            assert!(!step.unpainted(StepTheme::default(), false));
        }
    }
}
