//! The elements of the chart, each written in the reference's order and with its attributes in the
//! order the reference sets them: the excluded days, the grids, the section rows, the bars and their
//! labels, the section labels, the today marker and the title (`ganttRenderer.js:213-222`).

use std::fmt::Write as _;

use ferrigura_model::theme::{ThemeTokens, Token};
use ferrigura_model::value::NumberText;
use ferrigura_text::FontStyle;

use super::axis::{Axis, Orient};
use super::format::utc_format;
use super::style::{self, Bar};
use super::text::label;
use super::time::{Base, Interval, TickCount};
use super::{Chart, Texts, dayjs};
use crate::RenderError;
use crate::chart_label::{ChartLabel, TextAnchor};
use crate::svg::{escape, escape_into, label_text_into, number, push_number};

/// Chart titles share the same scale as XY and quadrant charts.
const TITLE_SIZE: f64 = 20.0;

/// The units of the custom tick interval, as the reference's regular expression names them.
const TICK_UNITS: [&str; 7] = [
    "millisecond",
    "second",
    "minute",
    "hour",
    "day",
    "week",
    "month",
];

/// The custom tick interval of a configuration: the count and the unit, from
/// `^([1-9]\d*)(millisecond|second|minute|hour|day|week|month)$` (`ganttRenderer.js:661`).
fn parse_tick_interval(text: &str) -> Option<(f64, &'static str)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || text.starts_with('0') {
        return None;
    }
    let unit = TICK_UNITS
        .iter()
        .copied()
        .find(|unit| *unit == &text[digits..])?;
    let every = text[..digits].parse::<f64>().ok()?;
    Some((every, unit))
}

/// `getEstimatedTickCount` (`ganttRenderer.js:627-637`): the number of ticks a custom interval gives
/// over a span.
fn estimated_ticks(min: f64, max: f64, every: f64, unit: &str) -> f64 {
    if every <= 0.0 || min > max {
        return f64::INFINITY;
    }
    let interval = every * dayjs::unit_milliseconds(unit).unwrap_or(f64::NAN);
    if interval.is_nan() || interval <= 0.0 {
        return f64::INFINITY;
    }
    ((max - min) / interval).ceil()
}

/// Pre-resolved, XML-normalized, collision-free task DOM IDs for one Gantt render pass.
struct ResolvedGanttIds {
    task_dom_ids: Vec<String>,
    element_owned: std::collections::HashSet<String>,
    remapped_fragments: std::collections::HashMap<String, String>,
}

impl ResolvedGanttIds {
    fn remap_fragment(&self, raw_link: &str) -> Option<String> {
        use crate::unified::pipeline::{
            canonical_xml_attr, format_fragment_url_for, percent_decode_fragment,
            strip_fragment_marker,
        };

        let fragment = strip_fragment_marker(raw_link)?;
        if self.element_owned.contains(fragment) {
            return None;
        }
        if fragment.contains('%')
            && let Some(decoded) = percent_decode_fragment(fragment)
        {
            if self.element_owned.contains(&decoded) {
                if !fragment.contains("ﬂ°") && !fragment.contains("¶ß") {
                    return None;
                }
                return Some(format_fragment_url_for(&decoded, &self.element_owned));
            }
            if let Some(target_id) = self.remapped_fragments.get(&format!("#{decoded}")) {
                return Some(format_fragment_url_for(target_id, &self.element_owned));
            }
            let resolved_decoded = ferrigura_syntax::url::resolve_url_entity_placeholders(&decoded);
            let resolved_target = canonical_xml_attr(resolved_decoded.as_ref());
            if self.element_owned.contains(resolved_target.as_ref()) {
                return Some(format_fragment_url_for(
                    resolved_target.as_ref(),
                    &self.element_owned,
                ));
            }
        }
        if let Some(target_id) = self.remapped_fragments.get(&format!("#{fragment}")) {
            return Some(format_fragment_url_for(target_id, &self.element_owned));
        }
        let resolved_fragment = ferrigura_syntax::url::resolve_url_entity_placeholders(fragment);
        let resolved_target = canonical_xml_attr(resolved_fragment.as_ref());
        if resolved_target.as_ref() != fragment
            && self.element_owned.contains(resolved_target.as_ref())
        {
            return Some(format_fragment_url_for(
                resolved_target.as_ref(),
                &self.element_owned,
            ));
        }
        None
    }
}

impl Chart<'_> {
    /// The tokens of the theme: the light scheme, which gives the presentation attributes.
    fn tokens(&self) -> &ThemeTokens {
        self.theme.light
    }

    /// The presentation attribute of a color token.
    fn colour(&self, name: &str, token: &Token) -> String {
        style::attribute(name, token)
    }

    /// The `excludes` rectangles (`drawExcludeDays`, `ganttRenderer.js:543-616`): one per run of
    /// excluded days, drawn in a group that is written whenever `excludes` or `includes` is given.
    /// Returns the DOM IDs emitted on the exclusion rectangles so task ID allocation can reserve
    /// them.
    pub(super) fn exclude_group(&self, out: &mut String) -> Result<Vec<String>, RenderError> {
        let model = self.model;
        if model.excludes.is_empty() && model.includes.is_empty() {
            return Ok(Vec::new());
        }
        // `minTime` and `maxTime`: the first task sets each, the others move them.
        let mut min_time: Option<f64> = None;
        let mut max_time: Option<f64> = None;
        for index in 0..self.starts.len() {
            let (start, end) = (self.starts[index], self.ends[index]);
            if min_time.is_none_or(|min| start < min) {
                min_time = Some(start);
            }
            if max_time.is_none_or(|max| end > max) {
                max_time = Some(end);
            }
        }
        let (Some(min_time), Some(max_time)) = (min_time, max_time) else {
            return Ok(Vec::new());
        };
        if !min_time.is_finite()
            || !max_time.is_finite()
            || max_time - min_time > 6.0 * 366.0 * 86_400_000.0
        {
            return Ok(Vec::new());
        }
        let years = dayjs::years_between(max_time, min_time);
        if !years.is_finite() || years > 5.0 {
            // The reference warns and draws nothing for a span of more than five years.
            return Ok(Vec::new());
        }

        let mut ranges: Vec<(f64, f64)> = Vec::new();
        let mut open: Option<(f64, f64)> = None;
        let mut day = min_time;
        while day <= max_time {
            let invalid = ferrigura_syntax::gantt::is_invalid_date(model, day)
                .map_err(RenderError::Layout)?;
            if invalid {
                open = Some(match open {
                    None => (day, day),
                    Some((start, _)) => (start, day),
                });
            } else if let Some(range) = open.take() {
                ranges.push(range);
            }
            let next = dayjs::add_days(day, 1.0);
            if !next.is_finite() || next <= day {
                break;
            }
            day = next;
        }
        // A run still open at the end of the span is not pushed (`ganttRenderer.js:580-590`): the
        // reference drops an excluded run that reaches the last day, and so does the port.

        let scale = &self.scale;
        let sp = self.conf.left_padding as f64;
        let gl = self.conf.grid_line_start_padding as f64;
        let tp = self.conf.top_padding as f64;
        let fill = self.colour("fill", &self.tokens().exclude_bkg_color);
        let mut exclude_ids = Vec::with_capacity(ranges.len());
        out.push_str("<g>");
        for (index, (start, end)) in ranges.iter().copied().enumerate() {
            let x = scale.apply(dayjs::start_of_day(start)) + sp;
            let width =
                scale.apply(dayjs::end_of_day(end)) - scale.apply(dayjs::start_of_day(start));
            let origin = scale.apply(start) + sp + 0.5 * (scale.apply(end) - scale.apply(start));
            let row = index as f64 * self.gap + 0.5 * self.h;
            let date = dayjs::format_date(start);
            exclude_ids.push(format!("{}-exclude-{date}", self.id));
            out.push_str("<rect id=\"");
            escape_into(out, self.id);
            out.push_str("-exclude-");
            escape_into(out, &date);
            out.push_str("\" x=\"");
            push_number(out, x);
            out.push_str("\" y=\"");
            push_number(out, gl);
            out.push_str("\" width=\"");
            push_number(out, width);
            out.push_str("\" height=\"");
            push_number(out, self.h - tp - gl);
            out.push_str("\" transform-origin=\"");
            push_number(out, origin);
            out.push_str("px ");
            push_number(out, row);
            out.push_str("px\" class=\"exclude-range\"");
            out.push_str(&fill);
            out.push_str("></rect>");
        }
        out.push_str("</g>");
        Ok(exclude_ids)
    }

    /// The values of an axis: the scale's ticks, or the custom interval's instants when the
    /// configuration gives one that the reference would draw (`makeGrid`, `ganttRenderer.js:657-713`).
    fn tick_values(&self, custom: Option<(f64, &str)>) -> Result<Vec<f64>, RenderError> {
        let Some((every, unit)) = custom else {
            return Ok(self.scale.ticks(TickCount::Count(10.0)));
        };
        let [min, max] = self.scale.domain();
        if estimated_ticks(min, max, every, unit) > super::MAX_TICK_COUNT {
            return Ok(self.scale.ticks(TickCount::Count(10.0)));
        }
        let base = match unit {
            "millisecond" => Base::Millisecond,
            "second" => Base::Second,
            "minute" => Base::Minute,
            "hour" => Base::Hour,
            "day" => Base::Day,
            "month" => Base::Month,
            _ => Base::Week(self.weekday_number()?),
        };
        Ok(match Interval::every(base, every) {
            Some(interval) => self.scale.ticks(TickCount::Interval(interval)),
            None => self.scale.ticks(TickCount::Count(10.0)),
        })
    }

    /// The day number of the `weekday` that weeks start on (`mapWeekdayToTimeFunction`). A name the
    /// reference does not map throws when it reads the function, so the render fails.
    fn weekday_number(&self) -> Result<u8, RenderError> {
        let name = if self.model.weekday.is_empty() {
            self.conf.weekday.as_str()
        } else {
            self.model.weekday.as_str()
        };
        match name {
            "sunday" => Ok(0),
            "monday" => Ok(1),
            "tuesday" => Ok(2),
            "wednesday" => Ok(3),
            "thursday" => Ok(4),
            "friday" => Ok(5),
            "saturday" => Ok(6),
            other => Err(RenderError::Layout(format!(
                "weekday {other} has no tick function"
            ))),
        }
    }

    /// The custom tick interval the diagram or the configuration gives (`db.getTickInterval() ||
    /// conf.tickInterval`), if it matches the reference's pattern.
    fn custom_tick(&self) -> Option<(f64, &'static str)> {
        let given = self
            .model
            .tick_interval
            .as_deref()
            .filter(|text| !text.is_empty())
            .or_else(|| {
                self.conf
                    .tick_interval
                    .as_deref()
                    .filter(|text| !text.is_empty())
            })?;
        parse_tick_interval(given)
    }

    /// The grid lines and their labels: the bottom axis, and the top one when the diagram or the
    /// configuration asks for it (`makeGrid`).
    pub(super) fn grid(&self, out: &mut String, texts: &mut Texts) -> Result<(), RenderError> {
        let model = self.model;
        let conf = self.conf;
        let axis_format = if !model.axis_format.is_empty() {
            model.axis_format.as_str()
        } else if model.date_format == "D" {
            "%d"
        } else {
            conf.axis_format.as_str()
        };
        let sp = conf.left_padding as f64;
        let tp = conf.top_padding as f64;
        let gl = conf.grid_line_start_padding as f64;
        let tick_size = -self.h + tp + gl;
        let text_fill = self.tokens().text_color.text().unwrap_or_default();
        let custom = self.custom_tick();

        let bottom_values = self.tick_values(custom)?;
        if self.lanes {
            let y = tp - 10.0;
            let month = axis_format == "%b %d"
                && bottom_values
                    .first()
                    .zip(bottom_values.last())
                    .is_some_and(|(a, b)| utc_format("%Y%m", *a) == utc_format("%Y%m", *b));
            out.push_str(
                r#"<g class="calendar" fill="var(--titleColor)" font-size="14"><path d="M0,"#,
            );
            push_number(out, y);
            out.push('H');
            push_number(out, self.w);
            out.push_str(r#"" stroke="var(--gridColor)"/>"#);
            if month {
                let weight = crate::svg::chart_emphasis(&self.regular);
                let name = utc_format("%B %Y", bottom_values[0]);
                texts.push_emphasis(&name);
                out.push_str(r#"<text x="10" y=""#);
                push_number(out, y - 13.0);
                out.push_str(r#"" font-weight=""#);
                out.push_str(weight);
                out.push_str(r#"">"#);
                label_text_into(out, &name, &self.regular);
                out.push_str("</text>");
            }
            let mut right = if month { sp - 20.0 } else { 0.0 };
            for value in bottom_values {
                let x = sp + self.scale.apply(value);
                let label = utc_format(if month { "%d" } else { axis_format }, value);
                let half = super::text::width(&self.regular, &label, 14.0)? / 2.0;
                let center = x.min(self.w - half - 4.0).max(half + 4.0);
                if center - half < right {
                    continue;
                }
                right = center + half + 10.0;
                texts.push(&label, FontStyle::Normal);
                out.push_str(r#"<path d="M"#);
                push_number(out, x);
                out.push(',');
                push_number(out, y);
                out.push('V');
                push_number(out, self.h - 8.0);
                out.push_str(r#"" stroke="var(--gridColor)"/><text x=""#);
                push_number(out, center);
                out.push_str(r#"" y=""#);
                push_number(out, y - 13.0);
                out.push_str(r#"" text-anchor="middle">"#);
                label_text_into(out, &label, &self.regular);
                out.push_str("</text>");
            }
            out.push_str("</g>");
            return Ok(());
        }
        let bottom = Axis {
            orient: Orient::Bottom,
            scale: &self.scale,
            tick_size,
            offset: super::AXIS_OFFSET,
            values: bottom_values,
            format: axis_format,
            text_fill: &text_fill,
            face: &self.regular,
        };
        out.push_str(&bottom.group(&format!(
            "translate({}, {})",
            NumberText(sp),
            NumberText(self.h - 50.0)
        )));
        for &value in &bottom.values {
            texts.push(&utc_format(axis_format, value), FontStyle::Normal);
        }

        if model.top_axis || conf.top_axis {
            let top_values = self.tick_values(custom)?;
            let top = Axis {
                orient: Orient::Top,
                scale: &self.scale,
                tick_size,
                offset: super::AXIS_OFFSET,
                values: top_values,
                format: axis_format,
                text_fill: &text_fill,
                face: &self.regular,
            };
            out.push_str(&top.group(&format!(
                "translate({}, {})",
                NumberText(sp),
                NumberText(tp)
            )));
            for &value in &top.values {
                texts.push(&utc_format(axis_format, value), FontStyle::Normal);
            }
        }
        Ok(())
    }

    /// The section rows and the task bars with their labels (`drawRects`, `ganttRenderer.js:238-388`
    /// and `391-506`). Sorts the tasks so that the vertical markers come last, as the reference does
    /// in place.
    pub(super) fn draw_rects(
        &mut self,
        out: &mut String,
        texts: &mut Texts,
        mut drawing: Option<&mut crate::animation::Drawing>,
        exclude_ids: &[String],
    ) -> Result<(), RenderError> {
        let vert = self.vert.clone();
        self.array.sort_by_key(|&index| vert[index]);
        let without: Vec<usize> = self
            .array
            .iter()
            .copied()
            .filter(|&index| !self.vert[index])
            .collect();

        // One background row per order, taken from the first task of that order.
        if !self.lanes {
            let mut seen = std::collections::HashSet::with_capacity(without.len());
            out.push_str("<g>");
            let gap = self.gap;
            let tp = self.conf.top_padding as f64;
            let rows_width = self.w - self.conf.right_padding as f64 / 2.0;
            for &index in &without {
                if !seen.insert(self.orders[index]) {
                    continue;
                }
                out.push_str("<rect x=\"0\" y=\"");
                push_number(out, self.orders[index] as f64 * gap + tp - 2.0);
                out.push_str("\" width=\"");
                push_number(out, rows_width);
                out.push_str("\" height=\"");
                push_number(out, gap);
                out.push_str("\" class=\"section section");
                let _ = write!(out, "{}", self.section_number(index));
                out.push('"');
                out.push_str(&self.section_fill_attribute(index));
                out.push_str("></rect>");
            }
            out.push_str("</g>");
        }

        // Allocate unique bar and `-text` label DOM IDs across tasks after resolving Mermaid entity
        // placeholders and XML attribute normalization. Literal task IDs keep their exact emitted
        // IDs while entity-decoded or XML-normalized IDs that collide with a literal task, a
        // renderer-owned ID, or an earlier decoded task get a numeric suffix, and same-document
        // fragment links to those tasks are remapped and percent-encoded to match.
        let resolved_ids = self.allocate_task_dom_ids(exclude_ids);
        if let Some(drawing) = drawing.as_deref_mut() {
            let mask_prefix = format!("{}-draw-mask-", self.id);
            let mut occupied_masks = Vec::new();
            for &index in &self.array {
                let dom_id = resolved_ids
                    .as_ref()
                    .map_or(self.model.tasks[index].id.as_str(), |ids| {
                        ids.task_dom_ids[index].as_str()
                    });
                let bar_id = format!("{}-{dom_id}", self.id);
                if bar_id.starts_with(&mask_prefix) {
                    occupied_masks.push(bar_id);
                }
                let text_id = format!("{}-{dom_id}-text", self.id);
                if text_id.starts_with(&mask_prefix) {
                    occupied_masks.push(text_id);
                }
            }
            if !occupied_masks.is_empty() {
                drawing.reserve_mask_ids(occupied_masks);
            }
        }

        // The bars and the labels: all rectangles first, then all texts, in the same group.
        let mut parts: Vec<(usize, String, String)> = Vec::with_capacity(self.array.len());
        for &index in &self.array {
            let dom_id = resolved_ids
                .as_ref()
                .map_or(self.model.tasks[index].id.as_str(), |ids| {
                    ids.task_dom_ids[index].as_str()
                });
            let (mut rect, bounds) = self.bar(index, dom_id);
            let mut text = self.label_element(index, dom_id, texts)?;
            if self.lanes {
                let task = &self.model.tasks[index];
                let days = (self.ends[index] - self.starts[index]) / 86_400_000.0;
                if !task.milestone && days > 0.0 && days.fract() == 0.0 {
                    let weight = crate::svg::chart_emphasis(&self.regular);
                    let duration = format!("{}d", NumberText(days));
                    if self.label_width(&duration)? + 20.0 <= bounds.width {
                        texts.push_emphasis(&duration);
                        text.push_str(
                            r#"<text class="duration" fill="var(--textColor)" font-weight=""#,
                        );
                        text.push_str(weight);
                        text.push_str(r#"" font-size=""#);
                        let _ = write!(text, "{}", self.conf.font_size);
                        text.push_str(r#"" dominant-baseline="central" text-anchor="middle" x=""#);
                        push_number(&mut text, bounds.x + bounds.width / 2.0);
                        text.push_str(r#"" y=""#);
                        push_number(&mut text, bounds.y + bounds.height / 2.0);
                        text.push_str(r#"">"#);
                        label_text_into(&mut text, &duration, &self.regular);
                        text.push_str("</text>");
                    }
                }
            }
            if let Some(drawing) = drawing.as_deref_mut() {
                let task = &self.model.tasks[index];
                let timing = if task.milestone || task.vert {
                    let timing = drawing.next(56.0)?;
                    rect = drawing.fade(&rect, timing, "milestone");
                    timing
                } else {
                    let (animated, timing) = drawing.bar(&rect, bounds, true, false)?;
                    rect = animated;
                    timing
                };
                text = drawing.fade(
                    &text,
                    crate::animation::Timing {
                        start: timing.start + timing.duration * 0.65,
                        duration: 80.0_f64.min(timing.duration * 0.35),
                    },
                    "label",
                );
            }
            parts.push((index, rect, text));
        }
        out.push_str("<g>");
        for (index, rect, _) in &parts {
            if !self.is_linked(*index) {
                out.push_str(rect);
            }
        }
        for (index, _, text) in &parts {
            if !self.is_linked(*index) {
                out.push_str(text);
            }
        }
        // A task with a link is wrapped in an anchor at the end of the group, as the sandbox
        // branch wraps it (`ganttRenderer.js:508-531`).
        for (index, rect, text) in &parts {
            if let Some(url) = self.model.links.get(&self.model.tasks[*index].id) {
                let resolved = resolved_ids
                    .as_ref()
                    .and_then(|ids| ids.remap_fragment(url))
                    .unwrap_or_else(|| {
                        ferrigura_syntax::url::resolve_url_entity_placeholders(url).into_owned()
                    });
                let guarded = ferrigura_syntax::url::guard_url(&resolved, self.loose);
                out.push_str("<a xlink:href=\"");
                crate::svg::escape_url_attr_into(out, guarded);
                out.push_str("\" target=\"_top\">");
                out.push_str(rect);
                out.push_str(text);
                out.push_str("</a>");
            }
        }
        out.push_str("</g>");
        Ok(())
    }

    /// Allocates unique bar/label DOM IDs when any task ID, SVG ID, or fragment link requires
    /// entity resolution, XML attribute normalization, or collision disambiguation.
    fn allocate_task_dom_ids(&self, exclude_ids: &[String]) -> Option<ResolvedGanttIds> {
        use crate::unified::pipeline::{
            canonical_attr_id, canonical_xml_attr, needs_id_normalization, strip_fragment_marker,
        };

        let canonical_svg_id = canonical_xml_attr(self.id);
        let has_link_normalization = self.model.links.values().any(|link| {
            strip_fragment_marker(link)
                .is_some_and(|fragment| fragment.contains('%') || needs_id_normalization(fragment))
        });
        let has_task_normalization = self
            .model
            .tasks
            .iter()
            .any(|task| needs_id_normalization(&task.id));
        if exclude_ids.is_empty()
            && self.model.acc_title.is_empty()
            && self.model.acc_descr.is_empty()
            && canonical_svg_id == self.id
            && !has_task_normalization
            && !has_link_normalization
        {
            // `renderer_owned` only contains `canonical_svg_id`, which is strictly shorter than
            // `{canonical_svg_id}-{task.id}` and `{canonical_svg_id}-{task.id}-text`.
            return None;
        }
        let mut renderer_owned = std::collections::HashSet::with_capacity(exclude_ids.len() + 3);
        renderer_owned.insert(canonical_svg_id.to_string());
        if !self.model.acc_title.is_empty() {
            renderer_owned.insert(format!("chart-title-{canonical_svg_id}"));
        }
        if !self.model.acc_descr.is_empty() {
            renderer_owned.insert(format!("chart-desc-{canonical_svg_id}"));
        }
        for ex_id in exclude_ids {
            renderer_owned.insert(canonical_xml_attr(ex_id).into_owned());
        }
        let needs_pass = canonical_svg_id != self.id
            || has_task_normalization
            || has_link_normalization
            || self.model.tasks.iter().any(|task| {
                renderer_owned.contains(&format!("{canonical_svg_id}-{}", task.id))
                    || renderer_owned.contains(&format!("{canonical_svg_id}-{}-text", task.id))
            });
        if !needs_pass {
            return None;
        }

        // Precompute XML-canonical bar and `-text` IDs in rendered task order (`self.array`) so
        // collision disambiguation agrees identically with the pinned reference.
        let mut reserved = std::collections::HashSet::with_capacity(self.model.tasks.len() * 2);
        let mut plans = Vec::with_capacity(self.array.len());
        for &index in &self.array {
            let task = &self.model.tasks[index];
            let had_placeholder = task.id.contains("ﬂ°") || task.id.contains("¶ß");
            let canonical_local = canonical_attr_id(&task.id);
            let canonical_bar = format!("{canonical_svg_id}-{canonical_local}");
            let canonical_text = format!("{canonical_bar}-text");
            let unchanged =
                !had_placeholder && canonical_local == task.id && canonical_svg_id == self.id;
            reserved.insert(canonical_bar.clone());
            reserved.insert(canonical_text.clone());
            plans.push((
                index,
                had_placeholder,
                canonical_local,
                canonical_bar,
                canonical_text,
                unchanged,
            ));
        }

        // Pass 1: preserve unchanged literal task IDs verbatim so an earlier entity-decoded task
        // cannot steal a literal task's bar or label ID (and existing repeated literal IDs such as
        // vertical markers keep their reference output unchanged).
        let mut seen = std::collections::HashSet::with_capacity(reserved.len());
        let mut element_owned = std::collections::HashSet::with_capacity(reserved.len());
        let mut claimed = vec![false; plans.len()];
        for (pos, &(_, _, _, ref canonical_bar, ref canonical_text, unchanged)) in
            plans.iter().enumerate()
        {
            if unchanged
                && !renderer_owned.contains(canonical_bar)
                && !renderer_owned.contains(canonical_text)
            {
                seen.insert(canonical_bar.clone());
                seen.insert(canonical_text.clone());
                element_owned.insert(canonical_bar.clone());
                element_owned.insert(canonical_text.clone());
                claimed[pos] = true;
            }
        }

        // Pass 2: assign decoded, normalized, and colliding task IDs.
        let mut task_dom_ids = vec![String::new(); self.model.tasks.len()];
        let mut remap_candidates: Vec<(String, String, String, String, String, bool)> = Vec::new();
        let mut next_suffix: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for (pos, (index, had_placeholder, canonical_local, canonical_bar, canonical_text, _)) in
            plans.into_iter().enumerate()
        {
            let task = &self.model.tasks[index];
            if claimed[pos] {
                task_dom_ids[index].clone_from(&task.id);
                continue;
            }
            let canonical_differs = canonical_local != task.id;
            let collided = renderer_owned.contains(&canonical_bar)
                || renderer_owned.contains(&canonical_text)
                || seen.contains(&canonical_bar)
                || seen.contains(&canonical_text);
            let final_local = if !collided {
                seen.insert(canonical_bar.clone());
                seen.insert(canonical_text.clone());
                element_owned.insert(canonical_bar.clone());
                element_owned.insert(canonical_text.clone());
                canonical_local
            } else {
                let suffix = next_suffix.entry(canonical_bar.clone()).or_insert(2);
                loop {
                    let candidate_local = format!("{canonical_local}-{}", *suffix);
                    let candidate_bar = format!("{canonical_svg_id}-{candidate_local}");
                    let candidate_text = format!("{candidate_bar}-text");
                    *suffix += 1;
                    if !renderer_owned.contains(&candidate_bar)
                        && !renderer_owned.contains(&candidate_text)
                        && !reserved.contains(&candidate_bar)
                        && !reserved.contains(&candidate_text)
                        && !seen.contains(&candidate_bar)
                        && !seen.contains(&candidate_text)
                    {
                        seen.insert(candidate_bar.clone());
                        seen.insert(candidate_text.clone());
                        element_owned.insert(candidate_bar);
                        element_owned.insert(candidate_text);
                        break candidate_local;
                    }
                }
            };
            let normalized_changed =
                had_placeholder || final_local != task.id || canonical_svg_id != self.id;
            if normalized_changed {
                let raw_prefix_differs =
                    had_placeholder || canonical_differs || canonical_svg_id != self.id;
                let target_bar = format!("{canonical_svg_id}-{final_local}");
                let target_text = format!("{target_bar}-text");
                remap_candidates.push((
                    task.id.clone(),
                    canonical_bar,
                    canonical_text,
                    target_bar,
                    target_text,
                    raw_prefix_differs,
                ));
            }
            if collided || had_placeholder || canonical_differs {
                task_dom_ids[index] = final_local;
            } else {
                task_dom_ids[index].clone_from(&task.id);
            }
        }
        // Populate fragment remaps only after `element_owned` contains every final emitted bar and
        // label ID, checking bar and label ownership independently so a renamed task's old `-text`
        // ID never shadows another task's still-existing bar ID (or vice versa).
        let mut remapped_fragments = std::collections::HashMap::new();
        for (raw_id, canonical_bar, canonical_text, target_bar, target_text, raw_prefix_differs) in
            remap_candidates
        {
            if raw_prefix_differs || !element_owned.contains(&canonical_bar) {
                remapped_fragments
                    .entry(format!("#{}-{raw_id}", self.id))
                    .or_insert(target_bar);
            }
            if raw_prefix_differs || !element_owned.contains(&canonical_text) {
                remapped_fragments
                    .entry(format!("#{}-{raw_id}-text", self.id))
                    .or_insert(target_text);
            }
        }
        Some(ResolvedGanttIds {
            task_dom_ids,
            element_owned,
            remapped_fragments,
        })
    }

    /// Whether a task has a link, which wraps it in an anchor.
    fn is_linked(&self, index: usize) -> bool {
        self.model.links.contains_key(&self.model.tasks[index].id)
    }

    /// The presentation fill of a section row (`.section0`, `.section1`, ...), if the rule names it.
    fn section_fill_attribute(&self, index: usize) -> String {
        let section = self.section_number(index);
        style::section_token(self.tokens(), section)
            .filter(|_| {
                self.section_index(&self.model.tasks[index].section)
                    .is_some()
            })
            .map(|token| self.colour("fill", token))
            .unwrap_or_default()
    }

    /// One task's bar (`rect`), with its attributes in the reference's order.
    fn bar(&self, index: usize, dom_id: &str) -> (String, crate::unified::geom::BBox) {
        let task = &self.model.tasks[index];
        let conf = self.conf;
        let scale = &self.scale;
        let sp = conf.left_padding as f64;
        let bh = conf.bar_height as f64;
        let tp = conf.top_padding as f64;
        let gl = conf.grid_line_start_padding as f64;
        let order = self.orders[index] as f64;
        let (start, end) = (
            scale.apply(self.starts[index]),
            scale.apply(self.ends[index]),
        );
        let render_end = scale.apply(self.render_ends[index]);
        let x = if task.milestone {
            start + sp + 0.5 * (end - start) - 0.5 * bh
        } else {
            start + sp
        };
        let y = if task.vert { gl } else { order * self.gap + tp };
        let width = if task.milestone {
            bh
        } else if task.vert {
            0.08 * bh
        } else {
            render_end - start
        };
        let height = if task.vert {
            self.rows as f64 * self.gap + bh * 2.0
        } else {
            bh
        };
        let origin = start + sp + 0.5 * (end - start);
        let section = self.section_number(index);
        let state = bar_state(task.active, task.done, task.crit);
        let (fill, stroke) = style::bar_tokens(self.tokens(), state, section, task.vert);
        // Each section's bars use its series color unless task colors were overridden.
        let series =
            (matches!(state, Bar::Task | Bar::Active) && !task.vert && section < 4 && self.series)
                .then(|| style::section_series(self.tone, section));
        let critical = state == Bar::ActiveCrit && self.series;
        let class = bar_class(task, section, state_classes(task));
        let accented = self.lanes && series.is_some() && !task.active;
        let radius = if accented && !task.milestone {
            "7"
        } else {
            "3"
        };
        let mut svg = String::with_capacity(224 + self.id.len() + dom_id.len() + class.len());
        svg.push_str("<rect id=\"");
        escape_into(&mut svg, self.id);
        svg.push('-');
        escape_into(&mut svg, dom_id);
        svg.push_str("\" rx=\"");
        svg.push_str(radius);
        svg.push_str("\" ry=\"");
        svg.push_str(radius);
        svg.push_str("\" x=\"");
        push_number(&mut svg, x);
        svg.push_str("\" y=\"");
        push_number(&mut svg, y);
        svg.push_str("\" width=\"");
        push_number(&mut svg, width);
        svg.push_str("\" height=\"");
        push_number(&mut svg, height);
        svg.push_str("\" transform-origin=\"");
        push_number(&mut svg, origin);
        svg.push_str("px ");
        push_number(&mut svg, order * self.gap + tp + 0.5 * bh);
        svg.push_str("px\" class=\"");
        escape_into(&mut svg, &class);
        svg.push('"');
        if let Some((tint, colour)) = series {
            svg.push_str(" fill=\"");
            svg.push_str(tint);
            svg.push_str("\" stroke=\"");
            svg.push_str(colour);
            svg.push('"');
        } else if critical {
            svg.push_str(&self.colour("fill", &self.tokens().crit_bkg_color));
            if let Some(token) = stroke {
                svg.push_str(&self.colour("stroke", token));
            }
        } else {
            if let Some(token) = fill {
                svg.push_str(&self.colour("fill", token));
            }
            if let Some(token) = stroke {
                svg.push_str(&self.colour("stroke", token));
            }
        }
        if accented {
            if task.milestone {
                let _ = write!(svg, r#" style="fill:var(--series{section});stroke:none""#);
            } else {
                svg.push_str(r#" style="stroke:none""#);
            }
        }
        svg.push_str("></rect>");
        if accented && !task.milestone {
            svg.push_str(r#"<rect x=""#);
            push_number(&mut svg, x);
            svg.push_str(r#"" y=""#);
            push_number(&mut svg, y);
            svg.push_str(r#"" width=""#);
            push_number(&mut svg, width.clamp(0.0, 4.0));
            svg.push_str(r#"" height=""#);
            push_number(&mut svg, height);
            let _ = write!(svg, r#"" rx="2" fill="var(--series{section})"/>"#);
        }
        (svg, crate::unified::geom::BBox::new(x, y, width, height))
    }

    /// One task's label (`text`), measured as the reference measures it: the width is the text's
    /// width in the sans face at the font size, before the element has its class.
    fn label_element(
        &self,
        index: usize,
        dom_id: &str,
        texts: &mut Texts,
    ) -> Result<String, RenderError> {
        let task = &self.model.tasks[index];
        let conf = self.conf;
        let scale = &self.scale;
        let sp = conf.left_padding as f64;
        let bh = conf.bar_height as f64;
        let tp = conf.top_padding as f64;
        let gl = conf.grid_line_start_padding as f64;
        let lp = conf.left_padding as f64;
        let font = conf.font_size as f64;
        let w = self.w;
        let text = label(&task.task);
        let rich =
            super::text::rich_task_label(&self.fonts, &task.task, conf, self.markdown, task)?;
        let text_width = match &rich {
            Some(rich) => rich.width(),
            None => self.label_width(&text.plain)?,
        };
        let (start, end) = (
            scale.apply(self.starts[index]),
            scale.apply(self.ends[index]),
        );
        let render_end = scale.apply(self.render_ends[index]);
        let order = self.orders[index] as f64;

        // The label's x uses the bar's end to the render end, and the start shifted for a milestone.
        let mut start_x = start;
        let mut end_x = render_end;
        if task.milestone {
            start_x += 0.5 * (end - start) - 0.5 * bh;
            end_x = start_x + bh;
        }
        let x = if task.vert {
            start + sp
        } else if text_width > end_x - start_x {
            if end_x + text_width + 1.5 * lp > w {
                start_x + sp - 5.0
            } else {
                end_x + sp + 5.0
            }
        } else {
            (end_x - start_x) / 2.0 + start_x + sp
        };
        let y = if task.vert {
            gl + self.rows as f64 * self.gap + 60.0
        } else {
            order * self.gap + bh / 2.0 + (font / 2.0 - 2.0) + tp
        };

        let x = if self.lanes { 10.0 } else { x };
        let class = self.label_class(index, text_width);
        let class = if self.lanes {
            format!("{class} lane-label")
        } else {
            class
        };
        let class_tokens: Vec<&str> = class.split_whitespace().collect();
        let fill = style::text_token(self.tokens(), &class_tokens)
            .map(|token| self.colour("fill", token))
            .unwrap_or_default();
        if let Some(rich) = rich {
            // The block is centered on the bar, as Mermaid 13 centers it (D803): its first
            // baseline is lifted by half the lines it adds. A vertical marker's label grows down.
            let first = if task.vert {
                y
            } else {
                y - rich.extra_height() / 2.0
            };
            let anchor = if class_tokens.contains(&"lane-label")
                || class_tokens.contains(&"taskTextOutsideRight")
            {
                TextAnchor::Start
            } else if class_tokens.contains(&"taskTextOutsideLeft") {
                TextAnchor::End
            } else {
                TextAnchor::Middle
            };
            let mut attributes = String::with_capacity(96 + class.len() + fill.len());
            attributes.push_str(" id=\"");
            escape_into(&mut attributes, self.id);
            attributes.push('-');
            escape_into(&mut attributes, dom_id);
            attributes.push_str("-text\" font-size=\"");
            push_number(&mut attributes, font);
            attributes.push_str("\" class=\"");
            escape_into(&mut attributes, &class);
            attributes.push('"');
            attributes.push_str(&fill);
            let mut svg = String::new();
            rich.write(&mut svg, anchor, x, first, &attributes);
            texts.push_label(rich);
            return Ok(svg);
        }
        let style = if task.milestone {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        texts.push(&text.plain, style);
        let (custom_style, face) =
            if self.regular.css_reference().is_some() && class_tokens.contains(&"clickable") {
                let face = self.fonts.face(ferrigura_text::FontWeight::Bold, style)?;
                let css = face
                    .css_reference()
                    .map_or_else(String::new, |css| format!(" style=\"font-family:{css};\""));
                texts.custom_runs.push((text.plain.clone(), face.clone()));
                (css, face)
            } else if style == FontStyle::Italic {
                (
                    String::new(),
                    self.fonts.face(ferrigura_text::FontWeight::Normal, style)?,
                )
            } else {
                (String::new(), self.regular.clone())
            };
        let mut svg = String::with_capacity(
            128 + self.id.len() + dom_id.len() + class.len() + fill.len() + text.xml.len(),
        );
        svg.push_str("<text id=\"");
        escape_into(&mut svg, self.id);
        svg.push('-');
        escape_into(&mut svg, dom_id);
        svg.push_str("-text\" font-size=\"");
        push_number(&mut svg, font);
        svg.push_str("\" x=\"");
        push_number(&mut svg, x);
        svg.push_str("\" y=\"");
        push_number(&mut svg, y);
        svg.push_str("\" class=\"");
        escape_into(&mut svg, &class);
        svg.push('"');
        svg.push_str(&fill);
        svg.push_str(&custom_style);
        svg.push('>');
        crate::missing_glyphs::label_markup_into(&mut svg, &text.plain, &face, |buf| {
            buf.push_str(&text.xml);
        });
        svg.push_str("</text>");
        Ok(svg)
    }

    /// The class of a task's label: where the text sits relative to its bar, and which state it
    /// has. The reference's values are kept, including the leading and doubled blanks that its
    /// sanitizer trims at the ends only.
    fn label_class(&self, index: usize, text_width: f64) -> String {
        let task = &self.model.tasks[index];
        let scale = &self.scale;
        let bh = self.conf.bar_height as f64;
        let start = scale.apply(self.starts[index]);
        let mut end = scale.apply(self.ends[index]);
        if task.milestone {
            end = start + bh;
        }
        let section = self.section_number(index);
        let mut task_type = String::new();
        if task.active {
            task_type = if task.crit {
                format!("activeCritText{section}")
            } else {
                format!("activeText{section}")
            };
        }
        if task.done {
            let kind = if task.crit {
                "doneCritText"
            } else {
                "doneText"
            };
            task_type = format!("{task_type} {kind}{section}");
        } else if task.crit {
            task_type = format!("{task_type} critText{section}");
        }
        if task.milestone {
            task_type.push_str(" milestoneText");
        }
        if task.vert {
            task_type.push_str(" vertText");
        }
        let classes = task.classes.join(" ");
        let width = number(text_width);
        let class = if text_width > end - start {
            if end + text_width + 1.5 * self.conf.left_padding as f64 > self.w {
                format!("{classes} taskTextOutsideLeft taskTextOutside{section} {task_type}")
            } else {
                format!(
                    "{classes} taskTextOutsideRight taskTextOutside{section} {task_type} width-{width}"
                )
            }
        } else {
            format!("{classes} taskText taskText{section} {task_type} width-{width}")
        };
        class.trim().to_owned()
    }

    /// The section labels (`vertLabels`, `ganttRenderer.js:799-848`), one per section, centered on
    /// the section's rows.
    pub(super) fn section_labels(
        &self,
        out: &mut String,
        texts: &mut Texts,
    ) -> Result<(), RenderError> {
        let gap = self.gap;
        let tp = self.conf.top_padding as f64;
        let styles = self.conf.number_section_styles.max(1) as usize;
        let font = self.conf.section_font_size as f64;
        if self.lanes {
            for (name, row) in &self.heights {
                if name.is_empty() {
                    continue;
                }
                let section = self.section_index(name).unwrap_or_default() % styles;
                let y = tp + row * gap - 8.0;
                if *row > 0.0 {
                    out.push_str(&format!(
                        r#"<path d="M0,{}H{}" stroke="var(--gridColor)"/>"#,
                        NumberText(y),
                        NumberText(self.w)
                    ));
                }
                let color = if section < 4 && self.series {
                    format!("var(--series{section})")
                } else {
                    "var(--textColor)".to_owned()
                };
                out.push_str(&format!(
                    r#"<circle cx="14" cy="{}" r="4.5" fill="{color}"/>"#,
                    NumberText(y + gap / 2.0)
                ));
                let weight = crate::svg::chart_emphasis(&self.regular);
                if let Some(mut rich) = super::text::rich_section_label(
                    &self.fonts,
                    name,
                    font,
                    self.markdown,
                    super::text::section_weight(&self.regular),
                )? {
                    // Each line takes a row, as the lines between `<br>` breaks do.
                    rich.set_pitch(gap);
                    rich.write(
                        out,
                        TextAnchor::Start,
                        27.0,
                        y + 0.5 * gap,
                        &format!(
                            r#" class="sectionTitle" fill="var(--textColor)" dominant-baseline="central" font-size="{}" font-weight="{weight}""#,
                            NumberText(font)
                        ),
                    );
                    texts.push_label(rich);
                    continue;
                }
                for (line, row) in super::text::line_breaks(name).iter().enumerate() {
                    let caption = label(row);
                    texts.push_emphasis(&caption.plain);
                    out.push_str(&format!(r#"<text class="sectionTitle" fill="var(--textColor)" x="27" y="{}" dominant-baseline="central" font-size="{}" font-weight="{weight}">{}</text>"#,NumberText(y+(line as f64+0.5)*gap),NumberText(font),crate::missing_glyphs::label_markup(&caption.plain,&self.regular,||caption.xml)));
                }
            }
            return Ok(());
        }
        let mut group = String::from("<g>");
        let mut before = 0.0;
        for (name, count) in &self.heights {
            let rows = super::text::line_breaks(name);
            let dy = -((rows.len() - 1) as f64) / 2.0;
            let y = count * gap / 2.0 + before * gap + tp;
            let rich =
                super::text::rich_section_label(&self.fonts, name, font, self.markdown, None)?;
            let class = match self.section_index(name) {
                Some(category) => format!("sectionTitle sectionTitle{}", category % styles),
                None => "sectionTitle".to_owned(),
            };
            // `.sectionTitle0` to `.sectionTitle3` color the title; a later section has no rule.
            let fill = match self.section_index(name) {
                Some(category) if category % styles < 4 => {
                    self.colour("fill", style::title_token(self.tokens()))
                }
                _ => String::new(),
            };
            if let Some(mut rich) = rich {
                // The lines are 1em apart and centered on the section's rows.
                rich.set_pitch(font);
                let first = y - rich.extra_height() / 2.0;
                rich.write(
                    &mut group,
                    TextAnchor::Start,
                    10.0,
                    first,
                    &format!(
                        r#" font-size="{}" class="{}" dominant-baseline="central"{fill}"#,
                        NumberText(font),
                        escape(&class),
                    ),
                );
                texts.push_label(rich);
                before += count;
                continue;
            }
            let mut spans = String::new();
            for (row_index, row) in rows.iter().enumerate() {
                let row_label = label(row);
                let dy_attribute = if row_index > 0 { " dy=\"1em\"" } else { "" };
                spans.push_str(&format!(
                    "<tspan alignment-baseline=\"central\" x=\"10\"{dy_attribute}>{}</tspan>",
                    crate::missing_glyphs::label_markup(&row_label.plain, &self.regular, || {
                        row_label.xml
                    })
                ));
                texts.push(&row_label.plain, FontStyle::Normal);
            }
            group.push_str(&format!(
                "<text dy=\"{}em\" x=\"10\" y=\"{}\" font-size=\"{}\" class=\"{}\"{fill}>{spans}</text>",
                NumberText(dy),
                NumberText(y),
                NumberText(font),
                escape(&class),
            ));
            before += count;
        }
        group.push_str("</g>");
        out.push_str(&group);
        Ok(())
    }

    /// The today marker (`drawToday`, `ganttRenderer.js:856-876`): a line at `now`, unless the
    /// marker is `off` or the chart has no time range.
    pub(super) fn today(&self, out: &mut String) {
        let marker = self.model.today_marker.as_str();
        if marker == "off" {
            return;
        }
        let sp = self.conf.left_padding as f64;
        let x = self.scale.apply(self.now as f64) + sp;
        if !x.is_finite() {
            return;
        }
        let title_top = self.conf.title_top_margin as f64;
        let style = if marker.is_empty() {
            String::new()
        } else {
            format!(" style=\"{}\"", escape(&marker.replace(',', ";")))
        };
        out.push_str(&format!(
            "<g class=\"today\"><line x1=\"{x}\" x2=\"{x}\" y1=\"{}\" y2=\"{}\" class=\"today\"{}{style}></line></g>",
            NumberText(title_top),
            NumberText(self.h - title_top),
            self.colour("stroke", &self.tokens().today_line_color),
            x = NumberText(x),
        ));
    }

    /// The title starts at the left inset of the task column. It is written
    /// even when the diagram has none.
    ///
    /// A title of several lines grows up from the baseline, as Mermaid 13's does (D803): the
    /// height it adds is returned, for the view box to grow by.
    pub(super) fn title(
        &self,
        out: &mut String,
        texts: &mut Texts,
        custom_color: bool,
    ) -> Result<f64, RenderError> {
        let weight = crate::svg::chart_emphasis(&self.regular);
        let fill = self.colour(
            "fill",
            if custom_color {
                style::title_token(self.tokens())
            } else {
                &self.tokens().text_color
            },
        );
        let attributes =
            format!(r#" class="titleText"{fill} font-size="{TITLE_SIZE}" font-weight="{weight}""#);
        let x = 10.0;
        let rich = ChartLabel::read(
            &self.fonts,
            &self.model.title,
            TITLE_SIZE,
            self.markdown,
            super::text::section_weight(&self.regular),
            FontStyle::Normal,
        )?;
        if let Some(rich) = rich {
            let extra = rich.extra_height();
            rich.write(
                out,
                TextAnchor::Start,
                x,
                self.conf.title_top_margin as f64 - extra,
                &attributes,
            );
            texts.push_label(rich);
            return Ok(extra);
        }
        let title = label(&self.model.title);
        texts.push_emphasis(&title.plain);
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\"{attributes}>{}</text>",
            NumberText(x),
            NumberText(self.conf.title_top_margin as f64),
            crate::missing_glyphs::label_markup(&title.plain, &self.regular, || title.xml),
        ));
        Ok(0.0)
    }
}

/// The state of a bar, from its flags, as the reference's class string takes them.
fn bar_state(active: bool, done: bool, crit: bool) -> Bar {
    if active {
        if crit { Bar::ActiveCrit } else { Bar::Active }
    } else if done {
        if crit { Bar::DoneCrit } else { Bar::Done }
    } else if crit {
        Bar::Crit
    } else {
        Bar::Task
    }
}

/// The classes a bar's state adds to its own name (`taskClass`), before the section number.
fn state_classes(task: &ferrigura_model::gantt::GanttTask) -> String {
    let mut task_class = String::new();
    if task.active {
        if task.crit {
            task_class.push_str(" activeCrit");
        } else {
            task_class = " active".to_owned();
        }
    } else if task.done {
        task_class = if task.crit {
            " doneCrit".to_owned()
        } else {
            " done".to_owned()
        };
    } else if task.crit {
        task_class.push_str(" crit");
    }
    if task_class.is_empty() {
        task_class = " task".to_owned();
    }
    if task.milestone {
        task_class = format!(" milestone {task_class}");
    }
    if task.vert {
        task_class = format!(" vert {task_class}");
    }
    task_class
}

/// The class of a bar: `task` and its state, the section number, and the diagram's classes
/// (`ganttRenderer.js:338-388`). Trimmed, as the sanitizer leaves it.
fn bar_class(task: &ferrigura_model::gantt::GanttTask, section: usize, state: String) -> String {
    format!("task{state}{section} {}", task.classes.join(" "))
        .trim()
        .to_owned()
}
