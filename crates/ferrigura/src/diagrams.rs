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

use ferrigura_model::class::ClassDiagram;
use ferrigura_model::config::{MermaidConfig, typed_section};
use ferrigura_model::er::ErDiagram;
use ferrigura_model::gantt::GanttDiagram;
use ferrigura_model::json::JsonDiagram;
use ferrigura_model::mindmap::MindmapDiagram;
use ferrigura_model::pie::PieDiagram;
use ferrigura_model::quadrant_chart::QuadrantChartDiagram;
use ferrigura_model::sequence::SequenceDiagram;
use ferrigura_model::state::StateDiagram;
use ferrigura_model::value::Value;
use ferrigura_model::xychart::{Plot, XyChartDiagram, YAxis};

use ferrigura_render::RenderError;
use ferrigura_render::context::Context;
use ferrigura_render::flowchart;
use ferrigura_render::mindmap::MindmapSection;
use ferrigura_render::pie::render_with_ring as render_pie_diagram;
use ferrigura_render::unified::Section;
use ferrigura_render::{
    class as class_render, er as er_render, gantt as gantt_render, json as json_render,
    mindmap as mindmap_render, quadrant_chart as quadrant_chart_render,
    sequence as sequence_render, state as state_render, xychart as xychart_render,
};
use ferrigura_syntax::{
    DiagramType, class, er, gantt, json, mindmap, pie, quadrant_chart, sequence, state, xychart,
};

use crate::warnings::Warnings;
use crate::{Prepared, RenderOptions, parse_flowchart, sequence_wrap, with_flowchart};

/// The parse-and-render step of one diagram type.
type RenderFn = fn(&Prepared<'_>, &RenderOptions) -> Result<String, RenderError>;

/// Parses a diagram of one type and lists what its text sets without an effect on the drawing.
type WarningsFn = fn(&Prepared<'_>, &mut Warnings) -> Result<(), RenderError>;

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
    warnings: WarningsFn,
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

    /// Parses the prepared source and lists what it sets without an effect on the drawing.
    pub(crate) fn warnings(
        &self,
        prepared: &Prepared<'_>,
        found: &mut Warnings,
    ) -> Result<(), RenderError> {
        (self.warnings)(prepared, found)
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
        json(),
        yaml(),
    ]
}

/// The pie diagram.
#[must_use]
pub fn pie() -> Plugin {
    Plugin {
        kind: DiagramType::Pie,
        read: read_pie,
        render: render_pie,
        warnings: |prepared, _| parse_pie(prepared).map(drop),
    }
}

fn read_pie(value: &Value, config: &mut MermaidConfig) {
    config.pie = typed_section(value, "pie").expect("lenient schema matches PieDiagramConfig");
}

fn parse_pie(prepared: &Prepared<'_>) -> Result<PieDiagram, RenderError> {
    Ok(pie::parse_prepared(&prepared.source)?)
}

fn render_pie(prepared: &Prepared<'_>, options: &RenderOptions) -> Result<String, RenderError> {
    let typed_config = &prepared.view.config;
    let id = prepared.id.as_str();
    render_pie_diagram(
        &Context {
            fonts: prepared.fonts,
            diagram: &parse_pie(prepared)?,
            section: &typed_config.pie,
            globals: &prepared.view.globals,
            theme: prepared.theme(),
            id,
        },
        options.animation,
        ![prepared.site.settings(), &prepared.directive]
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
        warnings: |prepared, found| {
            let (diagram, parsed) = parse_flowchart(prepared)?;
            found.flowchart(&diagram, parsed);
            prepared.block_warnings(&diagram.blocks, found)
        },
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
        warnings: |prepared, found| parse_er(prepared).map(|diagram| found.er(&diagram)),
    }
}

fn read_er(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
}

fn parse_er(prepared: &Prepared<'_>) -> Result<ErDiagram, RenderError> {
    Ok(er::parse_prepared(&prepared.source)?)
}

fn render_er(prepared: &Prepared<'_>, _options: &RenderOptions) -> Result<String, RenderError> {
    let id = prepared.id.as_str();
    let mut section = Section::of(&prepared.view.config);
    section.tone = prepared.tone;
    er_render::render(&Context {
        fonts: prepared.fonts,
        diagram: &parse_er(prepared)?,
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
        warnings: |prepared, found| parse_class(prepared).map(|(_, parsed)| found.parsed(parsed)),
    }
}

fn read_class(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
}

fn parse_class(prepared: &Prepared<'_>) -> Result<(ClassDiagram, Vec<String>), RenderError> {
    Ok(class::parse_prepared_with_warnings(
        &prepared.source,
        class::Options::from_config(&prepared.view.effective),
    )?)
}

fn render_class(prepared: &Prepared<'_>, _options: &RenderOptions) -> Result<String, RenderError> {
    let id = prepared.id.as_str();
    let mut section = Section::of(&prepared.view.config);
    section.tone = prepared.tone;
    section.roles = ferrigura_render::style::Roles::Class;
    let (diagram, _) = parse_class(prepared)?;
    class_render::render(&Context {
        fonts: prepared.fonts,
        diagram: &diagram,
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
        warnings: |prepared, found| {
            let security_level = &prepared.view.globals.security_level;
            parse_sequence(prepared).map(|diagram| found.sequence(&diagram, security_level))
        },
    }
}

fn read_sequence(value: &Value, config: &mut MermaidConfig) {
    config.sequence =
        typed_section(value, "sequence").expect("lenient schema matches SequenceDiagramConfig");
}

fn parse_sequence(prepared: &Prepared<'_>) -> Result<SequenceDiagram, RenderError> {
    Ok(sequence::parse_prepared(
        &prepared.source,
        sequence::Options {
            wrap: sequence_wrap(&prepared.view.effective),
        },
    )?)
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
            diagram: &parse_sequence(prepared)?,
            section: &typed_config.sequence,
            globals: &prepared.view.globals,
            theme: prepared.theme(),
            id,
        },
        prepared.tone,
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
        warnings: |prepared, found| {
            let (diagram, parsed) = parse_state(prepared)?;
            found.parsed(parsed);
            prepared.block_warnings(&diagram.blocks, found)
        },
    }
}

fn read_state(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
}

fn parse_state(prepared: &Prepared<'_>) -> Result<(StateDiagram, Vec<String>), RenderError> {
    Ok(state::parse_prepared_with_warnings(&prepared.source)?)
}

fn render_state(prepared: &Prepared<'_>, _options: &RenderOptions) -> Result<String, RenderError> {
    let id = prepared.id.as_str();
    let mut section = Section::of(&prepared.view.config);
    section.tone = prepared.tone;
    section.roles = ferrigura_render::style::Roles::State;
    let (diagram, _) = parse_state(prepared)?;
    section.blocks = prepared.blocks(&diagram.blocks)?;
    state_render::render(&Context {
        fonts: prepared.fonts,
        diagram: &diagram,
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
        warnings: |prepared, found| {
            parse_gantt(prepared, gantt::Options::default()).map(|(_, parsed)| found.parsed(parsed))
        },
    }
}

fn read_gantt(value: &Value, config: &mut MermaidConfig) {
    config.gantt =
        typed_section(value, "gantt").expect("lenient schema matches GanttDiagramConfig");
}

fn parse_gantt(
    prepared: &Prepared<'_>,
    options: gantt::Options,
) -> Result<(GanttDiagram, Vec<String>), RenderError> {
    Ok(gantt::parse_prepared_with_warnings_and_security(
        &prepared.source,
        options,
        ferrigura_syntax::url::SecurityLevel::from_config(&prepared.view.globals.security_level),
    )?)
}

fn render_gantt(prepared: &Prepared<'_>, options: &RenderOptions) -> Result<String, RenderError> {
    let typed_config = &prepared.view.config;
    let id = prepared.id.as_str();
    let now = options.now.unwrap_or_else(|| gantt::Options::default().now);
    let (diagram, _) = parse_gantt(prepared, gantt::Options { now })?;
    gantt_render::render_with_animation(
        &Context {
            fonts: prepared.fonts,
            diagram: &diagram,
            section: &gantt_render::GanttSection {
                config: &typed_config.gantt,
                now,
                tone: prepared.tone,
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
        warnings: |prepared, found| parse_mindmap(prepared).map(|diagram| found.mindmap(&diagram)),
    }
}

fn read_mindmap(value: &Value, config: &mut MermaidConfig) {
    read_unified(value, config);
    config.mindmap =
        typed_section(value, "mindmap").expect("lenient schema matches MindmapDiagramConfig");
}

fn parse_mindmap(prepared: &Prepared<'_>) -> Result<MindmapDiagram, RenderError> {
    Ok(mindmap::parse_prepared(
        &prepared.source,
        &prepared.directive,
    )?)
}

fn render_mindmap(prepared: &Prepared<'_>, options: &RenderOptions) -> Result<String, RenderError> {
    let typed_config = &prepared.view.config;
    let id = prepared.id.as_str();
    let mut section = Section::of(&prepared.view.config);
    section.tone = prepared.tone;
    // Keep an explicit engine local to this render. The view is shared across calls.
    let mut globals = std::borrow::Cow::Borrowed(&prepared.view.globals);
    if prepared.engine == Some(crate::LayoutEngine::Elk) {
        globals.to_mut().layout = "elk".to_owned();
    }
    let overrides = prepared.site.user_theme_variables(&prepared.directive);
    mindmap_render::render_with_overrides(
        &Context {
            fonts: prepared.fonts,
            diagram: &parse_mindmap(prepared)?,
            section: &MindmapSection {
                mindmap: &typed_config.mindmap,
                unified: section,
                tone: prepared.tone,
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
        warnings: |prepared, _| parse_xy_chart(prepared).map(drop),
    }
}

fn read_xy_chart(value: &Value, config: &mut MermaidConfig) {
    config.xy_chart =
        typed_section(value, "xyChart").expect("lenient schema matches XYChartConfig");
}

fn parse_xy_chart(prepared: &Prepared<'_>) -> Result<XyChartDiagram, RenderError> {
    let palette = prepared
        .theme()
        .light
        .xy_chart
        .as_ref()
        .and_then(|xy| xy.plot_color_palette.value())
        .and_then(Value::as_str);
    let orientation = prepared
        .view
        .config
        .xy_chart
        .chart_orientation
        .as_ref()
        .and_then(Value::as_str);
    let (mut diagram, declared) =
        xychart::parse_prepared_with_range(&prepared.source, orientation, palette)?;
    // Bars encode magnitude by length. Include zero in their shared scale, even
    // when a line is the first series. An explicit range always wins.
    if !declared
        && diagram
            .plots
            .iter()
            .any(|plot| matches!(plot, Plot::Bar { .. }))
    {
        let YAxis::Linear { min, max, .. } = &mut diagram.y_axis;
        if min.is_finite() && max.is_finite() {
            *min = min.min(0.0);
            *max = max.max(0.0);
        }
    }
    Ok(diagram)
}

fn render_xy_chart(
    prepared: &Prepared<'_>,
    options: &RenderOptions,
) -> Result<String, RenderError> {
    xychart_render::render_with_tone(
        &Context {
            fonts: prepared.fonts,
            diagram: &parse_xy_chart(prepared)?,
            section: &prepared.view.config.xy_chart,
            globals: &prepared.view.globals,
            theme: prepared.theme(),
            id: &prepared.id,
        },
        options.animation,
        prepared.tone,
    )
}

/// The quadrant chart, written `quadrantChart`.
#[must_use]
pub fn quadrant_chart() -> Plugin {
    Plugin {
        kind: DiagramType::QuadrantChart,
        read: read_quadrant_chart,
        render: render_quadrant_chart,
        warnings: |prepared, _| parse_quadrant_chart(prepared).map(drop),
    }
}

fn read_quadrant_chart(value: &Value, config: &mut MermaidConfig) {
    config.quadrant_chart =
        typed_section(value, "quadrantChart").expect("lenient schema matches QuadrantChartConfig");
}

fn parse_quadrant_chart(prepared: &Prepared<'_>) -> Result<QuadrantChartDiagram, RenderError> {
    Ok(quadrant_chart::parse_prepared(&prepared.source)?)
}

fn render_quadrant_chart(
    prepared: &Prepared<'_>,
    _options: &RenderOptions,
) -> Result<String, RenderError> {
    let mut section = prepared.view.config.quadrant_chart.clone();
    if ![prepared.site.settings(), &prepared.directive]
        .iter()
        .any(|layer| {
            layer
                .get("quadrantChart")
                .and_then(|chart| chart.get("pointLabelFontSize"))
                .is_some()
        })
    {
        section.point_label_font_size = 14.0;
    }
    let id = prepared.id.as_str();
    quadrant_chart_render::render(&Context {
        fonts: prepared.fonts,
        diagram: &parse_quadrant_chart(prepared)?,
        section: &section,
        globals: &prepared.view.globals,
        theme: prepared.theme(),
        id,
    })
}

/// The JSON diagram.
#[must_use]
pub fn json() -> Plugin {
    Plugin {
        kind: DiagramType::Json,
        read: read_json,
        render: render_json,
        warnings: |prepared, found| parse_json(prepared).map(|(_, parsed)| found.parsed(parsed)),
    }
}

fn read_json(value: &Value, config: &mut MermaidConfig) {
    config.json = typed_section(value, "json").expect("lenient schema matches JsonDiagramConfig");
}

fn parse_json(prepared: &Prepared<'_>) -> Result<(JsonDiagram, Vec<String>), RenderError> {
    Ok(json::parse_prepared_with_warnings(&prepared.source)?)
}

fn render_json(prepared: &Prepared<'_>, _: &RenderOptions) -> Result<String, RenderError> {
    let (diagram, _) = parse_json(prepared)?;
    render_document(prepared, &diagram, "json")
}

/// The YAML diagram. It has the settings of the JSON diagram.
#[must_use]
pub fn yaml() -> Plugin {
    Plugin {
        kind: DiagramType::Yaml,
        read: read_json,
        render: render_yaml,
        warnings: |prepared, found| parse_yaml(prepared).map(|(_, parsed)| found.parsed(parsed)),
    }
}

fn parse_yaml(prepared: &Prepared<'_>) -> Result<(JsonDiagram, Vec<String>), RenderError> {
    Ok(json::yaml::parse_prepared_with_warnings(&prepared.source)?)
}

fn render_yaml(prepared: &Prepared<'_>, _: &RenderOptions) -> Result<String, RenderError> {
    let (diagram, _) = parse_yaml(prepared)?;
    render_document(prepared, &diagram, "yaml")
}

fn render_document(
    prepared: &Prepared<'_>,
    diagram: &JsonDiagram,
    name: &str,
) -> Result<String, RenderError> {
    json_render::render(&Context {
        fonts: prepared.fonts,
        diagram,
        section: &json_render::JsonSection {
            config: &prepared.view.config.json,
            tone: prepared.tone,
            name,
        },
        globals: &prepared.view.globals,
        theme: prepared.theme(),
        id: prepared.id.as_str(),
    })
}

/// Reads the sections that the unified renderer takes (`unified::Section`): `flowchart`, `elk`,
/// `class`, `er`, `state` and `tala`, and the top-level `lineHops`.
fn read_unified(value: &Value, config: &mut MermaidConfig) {
    config.flowchart =
        typed_section(value, "flowchart").expect("lenient schema matches FlowchartDiagramConfig");
    config.elk = typed_section(value, "elk").expect("lenient schema matches ElkConfig");
    config.class =
        typed_section(value, "class").expect("lenient schema matches ClassDiagramConfig");
    config.er = typed_section(value, "er").expect("lenient schema matches ErDiagramConfig");
    config.state =
        typed_section(value, "state").expect("lenient schema matches StateDiagramConfig");
    config.line_hops = value
        .get("lineHops")
        .filter(|hops| {
            matches!(hops, Value::Bool(_)) || matches!(hops.as_str(), Some("arc" | "gap"))
        })
        .cloned();
    config.tala = value
        .get("tala")
        .map(|_| typed_section(value, "tala").expect("lenient schema matches MermaidConfigTala"));
}
