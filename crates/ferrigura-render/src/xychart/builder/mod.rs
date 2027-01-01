//! The chart builder: `chartBuilder/` of the reference. [`build`] lays the chart out and returns the
//! elements to draw, in the order the reference's orchestrator lists its components: the title, the
//! plots, the legend, the x axis and the y axis (`orchestrator.ts` 209-217).
//!
//! The layout is the reference's arithmetic, step by step, with the same floors and the same order
//! of the calls, because the axes and the plots share state that each call changes.

pub mod axis;
pub mod interfaces;
pub mod legend;
pub mod plot;
pub mod text;
pub mod title;

use axis::{Axis, AxisPosition};
use interfaces::{ChartConfig, ChartData, Dimension, Drawable, PlotData, ThemeConfig};
use legend::ChartLegend;
use plot::Plot;
use title::ChartTitle;

use crate::RenderError;

/// Reuse the exact scales chosen by the layout for grid lines and point markers.
#[derive(Default)]
pub(super) struct Guides {
    pub bounds: interfaces::Rect,
    /// Where zero stands on the value axis, when the axis holds it: the base of the bars.
    pub zero: Option<f64>,
    /// Whether the value axis has values on both sides of zero.
    pub crosses_zero: bool,
    pub points: std::collections::HashMap<String, Vec<(f64, f64, Option<String>)>>,
}

/// `XYChartBuilder.build`: the drawable elements of the chart.
///
/// # Errors
///
/// Returns an error when the chart has no plot (the reference throws `No Plot to render`), or when
/// the default font cannot be read.
pub(super) fn build(
    config: &ChartConfig,
    data: &ChartData,
    theme: &ThemeConfig,
    guides: &mut Guides,
) -> Result<Vec<Drawable>, RenderError> {
    if data.plots.is_empty() {
        return Err(RenderError::Layout(
            "No Plot to render, please provide a plot with some data".to_owned(),
        ));
    }
    let mut orchestrator = Orchestrator::new(config, data, theme);
    orchestrator.calculate_space()?;
    let shapes = orchestrator.drawables()?;
    guides.bounds = orchestrator.plot.bounding;
    guides.zero = orchestrator.y_axis.zero();
    guides.crosses_zero = orchestrator.y_axis.crosses_zero();
    let lines = data
        .plots
        .iter()
        .filter(|p| matches!(p, PlotData::Line { .. }))
        .count();
    for (index, plot) in data.plots.iter().enumerate() {
        let PlotData::Line {
            data: values,
            point_labels,
            ..
        } = plot
        else {
            continue;
        };
        let auto = lines == 1
            && !config.show_data_label
            && point_labels.is_none()
            && data.plots.iter().all(|p| p.data() == values);
        let mut points = Vec::new();
        for point in values {
            if let (Some(x), Some(y)) = (
                orchestrator.x_axis.scale_text(&point.x),
                orchestrator.y_axis.scale_number(point.y),
            ) && x.is_finite()
                && y.is_finite()
            {
                let (x, y) = if config.horizontal { (y, x) } else { (x, y) };
                points.push((
                    x,
                    y,
                    point.y.filter(|_| auto).map(crate::common::d3::js_number),
                ));
            }
        }
        guides.points.insert(format!("line-plot-{index}"), points);
    }
    Ok(shapes)
}

/// The components of the chart and the layout that places them.
struct Orchestrator<'a> {
    config: &'a ChartConfig,
    data: &'a ChartData,
    title: ChartTitle<'a>,
    plot: Plot<'a>,
    legend: ChartLegend<'a>,
    x_axis: Axis,
    y_axis: Axis,
}

impl<'a> Orchestrator<'a> {
    fn new(config: &'a ChartConfig, data: &'a ChartData, theme: &'a ThemeConfig) -> Self {
        Self {
            config,
            data,
            title: ChartTitle::new(config, data, theme),
            plot: Plot::new(config, data),
            legend: ChartLegend::new(config, data, theme),
            x_axis: Axis::new(
                &data.x_axis,
                &config.x_axis,
                &theme.x_axis,
                config.screen_scale,
            )
            .with_fonts(config.fonts.clone())
            .with_markdown(config.markdown),
            y_axis: Axis::new(
                &data.y_axis,
                &config.y_axis,
                &theme.y_axis,
                config.screen_scale,
            )
            .with_fonts(config.fonts.clone())
            .with_markdown(config.markdown)
            .value_axis(
                data.plots
                    .iter()
                    .any(|plot| matches!(plot, PlotData::Bar { .. })),
            ),
        }
    }

    // Spend only spare space on the trailing gutter. Respect the
    // reserved plot size and keep axis-free sparklines full width.
    fn extra_plot_width(&self, available: f64) -> f64 {
        let gutter = if self.config.y_axis.show_label {
            16.0
        } else {
            0.0
        };
        (available - gutter).max(0.0)
    }

    fn has_bar(&self) -> bool {
        self.data
            .plots
            .iter()
            .any(|plot| matches!(plot, PlotData::Bar { .. }))
    }

    /// `calculateVerticalSpace`: the x axis at the bottom, the y axis at the left.
    fn calculate_vertical_space(&mut self) -> Result<(), RenderError> {
        let config = self.config;
        let mut available_width = config.width;
        let mut available_height = config.height;
        let mut chart_width =
            ((available_width * config.plot_reserved_space_percent) / 100.0).floor();
        let mut chart_height =
            ((available_height * config.plot_reserved_space_percent) / 100.0).floor();
        let used = self.plot.calculate_space(Dimension {
            width: chart_width,
            height: chart_height,
        });
        available_width -= used.width;
        available_height -= used.height;

        let used = self.title.calculate_space(Dimension {
            width: config.width,
            height: available_height,
        })?;
        let plot_y = used.height;
        available_height -= used.height;

        self.x_axis.set_axis_position(AxisPosition::Bottom);
        let used = self.x_axis.calculate_space(Dimension {
            width: available_width,
            height: available_height,
        })?;
        available_height -= used.height;

        self.y_axis.set_axis_position(AxisPosition::Left);
        let used = self.y_axis.calculate_space(Dimension {
            width: available_width,
            height: available_height,
        })?;
        let plot_x = used.width;
        available_width -= used.width;

        let legend_space = self.legend.calculate_space(Dimension {
            width: available_width,
            height: chart_height,
        })?;
        available_width -= legend_space.width;
        chart_width += self.extra_plot_width(available_width);
        if available_height > 0.0 {
            chart_height += available_height;
        }
        self.plot.calculate_space(Dimension {
            width: chart_width,
            height: chart_height,
        });

        self.place(
            plot_x,
            plot_y,
            chart_width,
            chart_height,
            legend_space,
            |orchestrator| {
                orchestrator
                    .x_axis
                    .set_range([plot_x, plot_x + chart_width]);
                orchestrator
                    .x_axis
                    .set_bounding_box_xy(plot_x, plot_y + chart_height);
                orchestrator
                    .y_axis
                    .set_range([plot_y, plot_y + chart_height]);
                orchestrator.y_axis.set_bounding_box_xy(0.0, plot_y);
            },
        );
        Ok(())
    }

    /// `calculateHorizontalSpace`: the x axis on the left, the y axis at the top.
    fn calculate_horizontal_space(&mut self) -> Result<(), RenderError> {
        let config = self.config;
        let mut available_width = config.width;
        let mut available_height = config.height;
        let mut chart_width =
            ((available_width * config.plot_reserved_space_percent) / 100.0).floor();
        let mut chart_height =
            ((available_height * config.plot_reserved_space_percent) / 100.0).floor();
        let used = self.plot.calculate_space(Dimension {
            width: chart_width,
            height: chart_height,
        });
        available_width -= used.width;
        available_height -= used.height;

        let used = self.title.calculate_space(Dimension {
            width: config.width,
            height: available_height,
        })?;
        let title_y_end = used.height;
        available_height -= used.height;

        self.x_axis.set_axis_position(AxisPosition::Left);
        let used = self.x_axis.calculate_space(Dimension {
            width: available_width,
            height: available_height,
        })?;
        available_width -= used.width;
        let plot_x = used.width;

        self.y_axis.set_axis_position(AxisPosition::Top);
        let used = self.y_axis.calculate_space(Dimension {
            width: available_width,
            height: available_height,
        })?;
        available_height -= used.height;
        let plot_y = title_y_end + used.height;

        let legend_space = self.legend.calculate_space(Dimension {
            width: available_width,
            height: chart_height,
        })?;
        available_width -= legend_space.width;
        chart_width += self.extra_plot_width(available_width);
        if available_height > 0.0 {
            chart_height += available_height;
        }
        self.plot.calculate_space(Dimension {
            width: chart_width,
            height: chart_height,
        });

        self.place(
            plot_x,
            plot_y,
            chart_width,
            chart_height,
            legend_space,
            |orchestrator| {
                orchestrator
                    .y_axis
                    .set_range([plot_x, plot_x + chart_width]);
                orchestrator.y_axis.set_bounding_box_xy(plot_x, title_y_end);
                orchestrator
                    .x_axis
                    .set_range([plot_y, plot_y + chart_height]);
                orchestrator.x_axis.set_bounding_box_xy(0.0, plot_y);
            },
        );
        Ok(())
    }

    /// The placements that both orientations share: the plot, the title, the legend, and the axes
    /// through `axes`, then the outer padding of the bars.
    fn place(
        &mut self,
        plot_x: f64,
        plot_y: f64,
        chart_width: f64,
        chart_height: f64,
        legend_space: Dimension,
        axes: impl FnOnce(&mut Self),
    ) {
        self.plot.set_bounding_box_xy(plot_x, plot_y);
        self.title.align_to(plot_x, plot_x + chart_width);
        self.legend.set_bounding_box_xy(
            plot_x + chart_width,
            plot_y + ((chart_height - legend_space.height) / 2.0).max(0.0),
        );
        axes(self);
        if self.has_bar() {
            self.x_axis.recalculate_outer_padding_to_draw_bar();
        }
    }

    fn calculate_space(&mut self) -> Result<(), RenderError> {
        if self.config.horizontal {
            self.calculate_horizontal_space()
        } else {
            self.calculate_vertical_space()
        }
    }

    /// `getDrawableElement()`: the components' elements, in the order of the component store.
    fn drawables(&mut self) -> Result<Vec<Drawable>, RenderError> {
        let mut out = Vec::new();
        out.extend(self.title.drawables());
        out.extend(self.plot.drawables(&self.x_axis, &self.y_axis));
        out.extend(self.legend.drawables());
        out.extend(self.x_axis.get_drawable_elements()?);
        out.extend(self.y_axis.get_drawable_elements()?);
        Ok(out)
    }
}
