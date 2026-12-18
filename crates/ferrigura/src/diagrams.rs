//! The diagram types as plugins of a [`Renderer`](crate::Renderer).
//!
//! Each function of this module returns the [`Plugin`] of one diagram type: the kind its detector
//! reports, with the parser and the renderer of that kind. A renderer made with
//! [`Renderer::new`](crate::Renderer::new) registers [`all`] of them. One made with
//! [`Renderer::builder`](crate::Renderer::builder) registers only the plugins it is given, and the
//! parsers, renderers and layout engines of the others are never referenced, so a program that
//! names only the types it draws links only those (decision 0020). The same holds for the
//! configuration: each plugin reads the sections its renderer takes, and only those are typed.

use std::fmt;

use ferrigura_model::config::{MermaidConfig, typed_section};
use ferrigura_model::value::Value;

use ferrigura_render::RenderError;
use ferrigura_render::context::Context;
use ferrigura_render::flowchart;
use ferrigura_render::mindmap::MindmapSection;
use ferrigura_render::pie::render_with_design as render_pie_diagram;
use ferrigura_render::unified::Section;
use ferrigura_render::{
    class as class_render, er as er_render, gantt as gantt_render, mindmap as mindmap_render,
    quadrant_chart as quadrant_chart_render, sequence as sequence_render, state as state_render,
    xychart as xychart_render,
};
use ferrigura_syntax::{
    DiagramType, class, er, gantt, mindmap, pie, quadrant_chart, sequence, state, xychart,
};

use crate::{Prepared, RenderOptions, sequence_wrap, with_flowchart};

/// The parse-and-render step of one diagram type.
type RenderFn = fn(&Prepared<'_>, &RenderOptions) -> Result<String, RenderError>;

/// Reads the sections of the configuration that one diagram type's renderer takes into a
/// configuration whose other sections keep their defaults.
type ReadFn = fn(&Value, &mut MermaidConfig);

/// One diagram type that a [`Renderer`](crate::Renderer) draws: the kind its detector reports, with
/// the parser and the renderer of that kind. The functions of this module make them, and
/// [`RendererBuilder::with`](crate::RendererBuilder::with) registers them.
#[derive(Clone, Copy)]
pub struct Plugin {
    kind: DiagramType,
    read: ReadFn,
    render: RenderFn,
}

impl Plugin {
    /// The diagram type this plugin draws.
    #[must_use]
    pub fn kind(&self) -> DiagramType {
        self.kind
    }

    /// Reads the sections of `value` that this plugin's renderer takes into `config`; the other
    /// sections of `config` are left as they are.
    pub(crate) fn read(&self, value: &Value, config: &mut MermaidConfig) {
        (self.read)(value, config);
    }

    /// Parses the prepared source as a diagram of this plugin's kind and renders it.
    pub(crate) fn render(
        &self,
        prepared: &Prepared<'_>,
        options: &RenderOptions,
    ) -> Result<String, RenderError> {
        ferrigura_text::measure::render_scope(|| (self.render)(prepared, options))
    }
}

impl fmt::Debug for Plugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plugin")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Every diagram type, which is what [`Renderer::new`](crate::Renderer::new) registers: one plugin
/// for each kind of [`DiagramType::ALL`].
#[must_use]
pub fn all() -> Vec<Plugin> {
    vec![
        pie(),
        flowchart(),
        er(),
        class(),
        sequence(),
        state(),
        gantt(),
        mindmap(),
        xy_chart(),
        quadrant_chart(),
    ]
}

/// The pie diagram.
#[must_use]
pub fn pie() -> Plugin {
    Plugin {
        kind: DiagramType::Pie,
        read: read_pie,
        render: render_pie,
    }
}

fn read_pie(value: &Value, config: &mut MermaidConfig) {
    config.pie = typed_section(value, "pie").expect("lenient schema matches PieDiagramConfig");
}

fn render_pie(prepared: &Prepared<'_>, options: &RenderOptions) -> Result<String, RenderError> {
    let typed_config = &prepared.view.config;
    let id = prepared.id.as_str();
    render_pie_diagram(
        &Context {
            fonts: prepared.fonts,
            diagram: &pie::parse_prepared(&prepared.source)?,
            section: &typed_config.pie,
            globals: &prepared.view.globals,
            theme: prepared.theme(),
            id,
        },
        options.animation,
        prepared.design.is_some()
            && ![prepared.site.settings(), &prepared.directive]
                .iter()
                .any(|settings| {
                    settings.get("pie").is_some_and(|pie| {
                        pie.get("donutHole").is_some() || pie.get("textPosition").is_some()
                    })
                }),
    )
}

/// The flowchart, written `flowchart` or `graph`.
#[must_use]
pub fn flowchart() -> Plugin {
    Plugin {
        kind: DiagramType::Flowchart,
        read: read_flowchart,
        render: render_flowchart,
    }
}

fn read_flowchart(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
}

fn render_flowchart(
    prepared: &Prepared<'_>,
    options: &RenderOptions,
) -> Result<String, RenderError> {
    let overrides = prepared.site.user_theme_variables(&prepared.directive);
    with_flowchart(prepared, |input| {
        flowchart::render_with_overrides(input, options.animation, &|name| {
            overrides.get(name).is_some()
        })
    })
}

/// The ER diagram, written `erDiagram`.
#[must_use]
pub fn er() -> Plugin {
    Plugin {
        kind: DiagramType::Er,
        read: read_er,
        render: render_er,
    }
}

fn read_er(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
}

fn render_er(prepared: &Prepared<'_>, _options: &RenderOptions) -> Result<String, RenderError> {
    let id = prepared.id.as_str();
    let mut section = Section::of(&prepared.view.config);
    section.design = prepared.design;
    er_render::render(&Context {
        fonts: prepared.fonts,
        diagram: &er::parse_prepared(&prepared.source)?,
        section: &section,
        globals: &prepared.view.globals,
        theme: prepared.theme(),
        id,
    })
}

/// The class diagram, written `classDiagram` or `classDiagram-v2`.
#[must_use]
pub fn class() -> Plugin {
    Plugin {
        kind: DiagramType::Class,
        read: read_class,
        render: render_class,
    }
}

fn read_class(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
}

fn render_class(prepared: &Prepared<'_>, _options: &RenderOptions) -> Result<String, RenderError> {
    let id = prepared.id.as_str();
    let mut section = Section::of(&prepared.view.config);
    section.design = prepared.design;
    section.roles = ferrigura_render::design::Roles::Class;
    class_render::render(&Context {
        fonts: prepared.fonts,
        diagram: &class::parse_prepared(
            &prepared.source,
            class::Options::from_config(&prepared.view.effective),
        )?,
        section: &section,
        globals: &prepared.view.globals,
        theme: prepared.theme(),
        id,
    })
}

/// The sequence diagram, written `sequenceDiagram`.
#[must_use]
pub fn sequence() -> Plugin {
    Plugin {
        kind: DiagramType::Sequence,
        read: read_sequence,
        render: render_sequence,
    }
}

fn read_sequence(value: &Value, config: &mut MermaidConfig) {
    config.sequence =
        typed_section(value, "sequence").expect("lenient schema matches SequenceDiagramConfig");
}

fn render_sequence(
    prepared: &Prepared<'_>,
    _options: &RenderOptions,
) -> Result<String, RenderError> {
    let typed_config = &prepared.view.config;
    let id = prepared.id.as_str();
    let settings = [prepared.site.settings(), &prepared.directive];
    let colors = prepared.site.user_theme_variables(&prepared.directive);
    sequence_render::render_with_overrides(
        &Context {
            fonts: prepared.fonts,
            diagram: &sequence::parse_prepared(
                &prepared.source,
                sequence::Options {
                    wrap: sequence_wrap(&prepared.view.effective),
                },
            )?,
            section: &typed_config.sequence,
            globals: &prepared.view.globals,
            theme: prepared.theme(),
            id,
        },
        prepared.design,
        &|key| match key {
            "fontSize" => settings.iter().any(|config| config.get(key).is_some()),
            "boxMargin" | "mirrorActors" | "actorFontWeight" | "messageFontWeight" => {
                settings.iter().any(|config| {
                    config
                        .get("sequence")
                        .and_then(|section| section.get(key))
                        .is_some()
                })
            }
            _ => colors.get(key).is_some(),
        },
    )
}

/// The state diagram, written `stateDiagram` or `stateDiagram-v2`.
#[must_use]
pub fn state() -> Plugin {
    Plugin {
        kind: DiagramType::State,
        read: read_state,
        render: render_state,
    }
}

fn read_state(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
}

fn render_state(prepared: &Prepared<'_>, _options: &RenderOptions) -> Result<String, RenderError> {
    let id = prepared.id.as_str();
    let mut section = Section::of(&prepared.view.config);
    section.design = prepared.design;
    section.roles = ferrigura_render::design::Roles::State;
    state_render::render(&Context {
        fonts: prepared.fonts,
        diagram: &state::parse_prepared(&prepared.source)?,
        section: &section,
        globals: &prepared.view.globals,
        theme: prepared.theme(),
        id,
    })
}

/// The gantt diagram.
#[must_use]
pub fn gantt() -> Plugin {
    Plugin {
        kind: DiagramType::Gantt,
        read: read_gantt,
        render: render_gantt,
    }
}

fn read_gantt(value: &Value, config: &mut MermaidConfig) {
    config.gantt =
        typed_section(value, "gantt").expect("lenient schema matches GanttDiagramConfig");
}

fn render_gantt(prepared: &Prepared<'_>, options: &RenderOptions) -> Result<String, RenderError> {
    let typed_config = &prepared.view.config;
    let id = prepared.id.as_str();
    let now = options.now.unwrap_or_else(|| gantt::Options::default().now);
    gantt_render::render_with_animation(
        &Context {
            fonts: prepared.fonts,
            diagram: &gantt::parse_prepared_with_security(
                &prepared.source,
                gantt::Options { now },
                ferrigura_syntax::url::SecurityLevel::from_config(
                    &prepared.view.globals.security_level,
                ),
            )?,
            section: &gantt_render::GanttSection {
                config: &typed_config.gantt,
                now,
                design: prepared.design,
            },
            globals: &prepared.view.globals,
            theme: prepared.theme(),
            id,
        },
        options.animation,
    )
}

/// The mindmap, written `mindmap`.
#[must_use]
pub fn mindmap() -> Plugin {
    Plugin {
        kind: DiagramType::Mindmap,
        read: read_mindmap,
        render: render_mindmap,
    }
}

fn read_mindmap(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
    config.mindmap =
        typed_section(value, "mindmap").expect("lenient schema matches MindmapDiagramConfig");
}

fn render_mindmap(prepared: &Prepared<'_>, options: &RenderOptions) -> Result<String, RenderError> {
    let typed_config = &prepared.view.config;
    let id = prepared.id.as_str();
    let mut section = Section::of(&prepared.view.config);
    section.design = prepared.design;
    // Keep an explicit engine local to this render. The view is shared across calls.
    let mut globals = std::borrow::Cow::Borrowed(&prepared.view.globals);
    if prepared.engine == Some(crate::LayoutEngine::Elk) {
        globals.to_mut().layout = "elk".to_owned();
    }
    let overrides = prepared.site.user_theme_variables(&prepared.directive);
    mindmap_render::render_with_overrides(
        &Context {
            fonts: prepared.fonts,
            diagram: &mindmap::parse_prepared(&prepared.source, &prepared.directive)?,
            section: &MindmapSection {
                mindmap: &typed_config.mindmap,
                unified: section,
                look: prepared.design,
            },
            globals: &globals,
            theme: prepared.theme(),
            id,
        },
        options.animation,
        &|name| overrides.get(name).is_some(),
    )
}

/// The xychart, written `xychart`.
#[must_use]
pub fn xy_chart() -> Plugin {
    Plugin {
        kind: DiagramType::XyChart,
        read: read_xy_chart,
        render: render_xy_chart,
    }
}

fn read_xy_chart(value: &Value, config: &mut MermaidConfig) {
    config.xy_chart =
        typed_section(value, "xyChart").expect("lenient schema matches XYChartConfig");
}

fn render_xy_chart(
    prepared: &Prepared<'_>,
    options: &RenderOptions,
) -> Result<String, RenderError> {
    let section = &prepared.view.config.xy_chart;
    let theme = prepared.theme();
    // Mermaid assigns plot colors as it parses, from the configured theme. The default look uses
    // its design palette with the same site and diagram overrides.
    let plot_theme = if prepared.design.is_some() {
        theme.light
    } else {
        &prepared.view.configured_tokens
    };
    let palette = plot_theme
        .xy_chart
        .as_ref()
        .and_then(|xy| xy.plot_color_palette.value())
        .and_then(Value::as_str);
    let orientation = section.chart_orientation.as_ref().and_then(Value::as_str);
    let diagram = xychart::parse_prepared_with_config(&prepared.source, orientation, palette)?;
    xychart_render::render_with_design(
        &Context {
            fonts: prepared.fonts,
            diagram: &diagram,
            section,
            globals: &prepared.view.globals,
            theme,
            id: &prepared.id,
        },
        options.animation,
        prepared.design,
    )
}

/// The quadrant chart, written `quadrantChart`.
#[must_use]
pub fn quadrant_chart() -> Plugin {
    Plugin {
        kind: DiagramType::QuadrantChart,
        read: read_quadrant_chart,
        render: render_quadrant_chart,
    }
}

fn read_quadrant_chart(value: &Value, config: &mut MermaidConfig) {
    config.quadrant_chart =
        typed_section(value, "quadrantChart").expect("lenient schema matches QuadrantChartConfig");
}

fn render_quadrant_chart(
    prepared: &Prepared<'_>,
    _options: &RenderOptions,
) -> Result<String, RenderError> {
    let typed_config = &prepared.view.config;
    let id = prepared.id.as_str();
    quadrant_chart_render::render_with_design(
        &Context {
            fonts: prepared.fonts,
            diagram: &quadrant_chart::parse_prepared(&prepared.source)?,
            section: &typed_config.quadrant_chart,
            globals: &prepared.view.globals,
            theme: prepared.theme(),
            id,
        },
        prepared.design.is_some(),
    )
}

/// Reads the sections that the unified renderer takes (`unified::Section`): `flowchart`, `elk`,
/// `class`, `er` and `state`.
fn read_unified(value: &Value, config: &mut MermaidConfig) {
    config.flowchart =
        typed_section(value, "flowchart").expect("lenient schema matches FlowchartDiagramConfig");
    config.elk = typed_section(value, "elk").expect("lenient schema matches ElkConfig");
    config.class =
        typed_section(value, "class").expect("lenient schema matches ClassDiagramConfig");
    config.er = typed_section(value, "er").expect("lenient schema matches ErDiagramConfig");
    config.state =
        typed_section(value, "state").expect("lenient schema matches StateDiagramConfig");
}
