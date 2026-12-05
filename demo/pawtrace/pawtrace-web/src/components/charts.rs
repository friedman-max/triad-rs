//! Charts, drawn on the server as SVG. No chart library and no script: hover uses SVG `<title>`
//! tooltips and CSS, and every chart carries a table view in a `<details>` so no value hides
//! behind the pointer.
//!
//! The rules follow the dataviz method: one y axis, thin marks (2px lines, bars at most 24px
//! with a 4px rounded end), a hairline grid, labels in text colours (never the series colour),
//! selective direct labels (the last point, a bar's tip), a legend only for two or more series,
//! and series colours from `--chart-1..5` in fixed order.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use triad_web::gallery::Component;
use triad_web::maud::{Markup, PreEscaped, html};

/// How values are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ValueFormat {
    /// 1,284
    #[default]
    Count,
    /// $1,284 (values are whole dollars or cents divided by 100 by the caller)
    Money,
    /// 42%
    Percent,
}

impl ValueFormat {
    /// The value in full: `1,284`, `$1,284.50`, `42%`.
    #[must_use]
    pub fn full(self, value: f64) -> String {
        match self {
            ValueFormat::Count => group(value.round() as i64),
            ValueFormat::Money => {
                let cents = (value * 100.0).round() as i64;
                let (whole, frac) = (cents / 100, (cents % 100).abs());
                if frac == 0 {
                    format!("${}", group(whole))
                } else {
                    format!("${}.{frac:02}", group(whole))
                }
            }
            ValueFormat::Percent => format!("{}%", trim(value)),
        }
    }

    /// The value compacted for an axis or a tile: `1,284`, `12.9K`, `$4.2M`.
    #[must_use]
    pub fn compact(self, value: f64) -> String {
        let prefix = if self == ValueFormat::Money { "$" } else { "" };
        if self == ValueFormat::Percent {
            return self.full(value);
        }
        let abs = value.abs();
        if abs >= 1_000_000.0 {
            format!("{prefix}{}M", trim(value / 1_000_000.0))
        } else if abs >= 10_000.0 {
            format!("{prefix}{}K", trim(value / 1_000.0))
        } else {
            format!("{prefix}{}", group(value.round() as i64))
        }
    }
}

/// `1234567` as `1,234,567`.
#[must_use]
pub fn group(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_string)
}

/// The smallest round number at or above `max` (1, 2, 2.5 or 5 times a power of ten).
fn nice_ceil(max: f64) -> f64 {
    if max <= 0.0 {
        return 1.0;
    }
    let magnitude = 10f64.powf(max.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|step| step * magnitude)
        .find(|candidate| *candidate >= max)
        .unwrap_or(10.0 * magnitude)
}

fn color(slot: usize) -> String {
    format!("var(--chart-{})", slot % 5 + 1)
}

/// One line of a line chart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Series {
    /// Legend name.
    pub name: String,
    /// One value per label.
    pub values: Vec<f64>,
}

/// A table of the same numbers, for keyboards, screen readers and anyone who wants exact values.
fn table_view(caption: &str, labels: &[String], series: &[Series], format: ValueFormat) -> Markup {
    html! {
        details.chart-table {
            summary { "Show as a table" }
            div.table-scroll {
                table.table.table-compact {
                    caption.sr-only { (caption) }
                    thead { tr {
                        th scope="col" { "" }
                        @for s in series { th scope="col" .num { (s.name) } }
                    } }
                    tbody {
                        @for (i, label) in labels.iter().enumerate() {
                            tr {
                                th scope="row" { (label) }
                                @for s in series {
                                    td.num { (s.values.get(i).map_or_else(String::new, |v| format.full(*v))) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn legend(series: &[Series], line: bool) -> Markup {
    html! {
        @if series.len() > 1 {
            ul.chart-legend {
                @for (i, s) in series.iter().enumerate() {
                    li {
                        span class=(if line { "key key-line" } else { "key" }) style=(format!("--key: {}", color(i))) {}
                        (s.name)
                    }
                }
            }
        }
    }
}

/* ---------- sparkline ---------- */

/// A tiny trend line with the latest point marked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SparklineProps {
    /// Accessible description ("Revenue, last 12 days, rising").
    pub label: String,
    /// The points, oldest first.
    pub values: Vec<f64>,
}

/// Renders a sparkline (`role="img"`, named by `label`).
#[must_use]
pub fn sparkline(props: &SparklineProps) -> Markup {
    let (w, h, pad) = (120.0, 32.0, 4.0);
    let max = props.values.iter().copied().fold(f64::MIN, f64::max);
    let min = props.values.iter().copied().fold(f64::MAX, f64::min);
    let span = if (max - min).abs() < f64::EPSILON {
        1.0
    } else {
        max - min
    };
    let n = props.values.len().max(2) - 1;
    let pts: Vec<(f64, f64)> = props
        .values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            (
                pad + (w - 2.0 * pad) * i as f64 / n as f64,
                h - pad - (h - 2.0 * pad) * (v - min) / span,
            )
        })
        .collect();
    let mut d = String::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        let _ = write!(d, "{}{x:.1} {y:.1}", if i == 0 { "M" } else { " L" });
    }
    html! {
        svg.sparkline role="img" aria-label=(props.label) viewBox=(format!("0 0 {w} {h}")) {
            path.spark-line d=(d) {}
            @if let Some((x, y)) = pts.last() {
                circle.spark-dot cx=(format!("{x:.1}")) cy=(format!("{y:.1}")) r="3" {}
            }
        }
    }
}

/* ---------- line chart ---------- */

/// A trend over time: one or more series on one y axis.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LineChartProps {
    /// What it shows; names the image and the table.
    pub title: String,
    /// X labels, oldest first.
    pub labels: Vec<String>,
    /// Lines. One series fills its area; two or more get a legend.
    pub series: Vec<Series>,
    /// How values are written.
    pub format: ValueFormat,
}

/// Renders a line chart with a hover column per x (a hairline and a tooltip listing every
/// series) and a table view.
#[must_use]
pub fn line_chart(props: &LineChartProps) -> Markup {
    let (w, h) = (640.0, 240.0);
    let (left, right, top, bottom) = (52.0, 56.0, 12.0, 28.0);
    let plot_w = w - left - right;
    let plot_h = h - top - bottom;
    let max = props
        .series
        .iter()
        .flat_map(|s| s.values.iter().copied())
        .fold(0.0, f64::max);
    let ceil = nice_ceil(max);
    let n = props.labels.len().max(2) - 1;
    let x = |i: usize| left + plot_w * i as f64 / n as f64;
    let y = |v: f64| top + plot_h - plot_h * v / ceil;
    let ticks: Vec<f64> = (0..=4).map(|i| ceil * f64::from(i) / 4.0).collect();
    let every = props.labels.len().div_ceil(6).max(1);
    let single = props.series.len() == 1;
    let col_w = plot_w / n as f64;
    html! {
        figure.chart {
            svg.chart-svg role="img" aria-label=(props.title) viewBox=(format!("0 0 {w} {h}")) {
                g.chart-grid {
                    @for t in &ticks {
                        line x1=(left) x2=(w - right) y1=(format!("{:.1}", y(*t))) y2=(format!("{:.1}", y(*t))) {}
                        text.chart-tick x=(left - 8.0) y=(format!("{:.1}", y(*t) + 4.0)) text-anchor="end" { (props.format.compact(*t)) }
                    }
                }
                @for (i, label) in props.labels.iter().enumerate() {
                    // Counted from the end, so the latest day always has its label.
                    @if (props.labels.len() - 1 - i) % every == 0 {
                        text.chart-tick x=(format!("{:.1}", x(i))) y=(h - 8.0) text-anchor="middle" { (label) }
                    }
                }
                @for (si, s) in props.series.iter().enumerate() {
                    @let d = s.values.iter().enumerate().map(|(i, v)| format!("{}{:.1} {:.1}", if i == 0 { "M" } else { "L" }, x(i), y(*v))).collect::<Vec<_>>().join(" ");
                    @if single && !s.values.is_empty() {
                        path.chart-area style=(format!("fill: {}", color(si)))
                            d=(format!("{d} L{:.1} {:.1} L{:.1} {:.1} Z", x(s.values.len() - 1), y(0.0), x(0), y(0.0))) {}
                    }
                    path.chart-line style=(format!("stroke: {}", color(si))) d=(d) pathLength="1" {}
                    @if let Some(last) = s.values.last() {
                        @let lx = x(s.values.len() - 1);
                        circle.chart-dot cx=(format!("{lx:.1}")) cy=(format!("{:.1}", y(*last))) r="4" style=(format!("fill: {}", color(si))) {}
                        text.chart-end x=(format!("{:.1}", lx + 8.0)) y=(format!("{:.1}", y(*last) + 4.0)) { (props.format.compact(*last)) }
                    }
                }
                @for (i, label) in props.labels.iter().enumerate() {
                    g.chart-col {
                        title {
                            (label)
                            @for s in &props.series {
                                "\n" (s.name) ": " (s.values.get(i).map_or_else(String::new, |v| props.format.full(*v)))
                            }
                        }
                        rect x=(format!("{:.1}", (x(i) - col_w / 2.0).max(left))) y=(top) width=(format!("{:.1}", col_w)) height=(plot_h) {}
                        line x1=(format!("{:.1}", x(i))) x2=(format!("{:.1}", x(i))) y1=(top) y2=(top + plot_h) {}
                    }
                }
            }
            (legend(&props.series, true))
            (table_view(&props.title, &props.labels, &props.series, props.format))
        }
    }
}

/* ---------- horizontal bar chart ---------- */

/// One bar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Bar {
    /// Row label.
    pub label: String,
    /// Length.
    pub value: f64,
    /// Extra text for the tooltip and the table ("62% of the step before").
    pub note: Option<String>,
}

/// Ranked or ordered categories as horizontal bars.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BarChartProps {
    /// What it shows.
    pub title: String,
    /// Bars, top first.
    pub bars: Vec<Bar>,
    /// How values are written.
    pub format: ValueFormat,
    /// A funnel: each bar is a step, and its note is the conversion from the step before.
    pub funnel: bool,
}

/// Renders horizontal bars: label column, bar from one baseline, value at the tip.
#[must_use]
pub fn bar_chart(props: &BarChartProps) -> Markup {
    let row = 36.0;
    let (w, label_w, value_w) = (640.0, 168.0, 72.0);
    let h = row * props.bars.len().max(1) as f64;
    let plot_w = w - label_w - value_w;
    let max = props
        .bars
        .iter()
        .map(|b| b.value)
        .fold(0.0, f64::max)
        .max(f64::EPSILON);
    let thickness = 20.0;
    let labels: Vec<String> = props.bars.iter().map(|b| b.label.clone()).collect();
    let notes: Vec<String> = props
        .bars
        .iter()
        .map(|b| b.note.clone().unwrap_or_default())
        .collect();
    html! {
        figure.chart.chart-bars.chart-funnel[props.funnel] {
            svg.chart-svg role="img" aria-label=(props.title) viewBox=(format!("0 0 {w} {h}")) {
                @for (i, bar) in props.bars.iter().enumerate() {
                    @let top = row * i as f64 + (row - thickness) / 2.0;
                    @let len = (plot_w * bar.value / max).max(if bar.value > 0.0 { 6.0 } else { 0.0 });
                    g.chart-bar {
                        title { (bar.label) ": " (props.format.full(bar.value)) @if let Some(note) = &bar.note { " (" (note) ")" } }
                        rect.chart-hit x="0" y=(row * i as f64) width=(w) height=(row) {}
                        text.chart-label x="0" y=(format!("{:.1}", top + thickness / 2.0 + 4.0)) { (bar.label) }
                        @if len > 0.0 {
                            path.chart-mark style=(format!("fill: {}", color(0)))
                                d=(PreEscaped(rounded_bar(label_w, top, len, thickness))) {}
                        }
                        text.chart-value x=(format!("{:.1}", label_w + len + 8.0)) y=(format!("{:.1}", top + thickness / 2.0 + 4.0)) { (props.format.compact(bar.value)) }
                    }
                }
            }
            details.chart-table {
                summary { "Show as a table" }
                div.table-scroll {
                    table.table.table-compact {
                        caption.sr-only { (props.title) }
                        thead { tr { th scope="col" { "" } th scope="col" .num { "Value" } @if notes.iter().any(|n| !n.is_empty()) { th scope="col" { "Note" } } } }
                        tbody {
                            @for (i, label) in labels.iter().enumerate() {
                                tr {
                                    th scope="row" { (label) }
                                    td.num { (props.format.full(props.bars[i].value)) }
                                    @if notes.iter().any(|n| !n.is_empty()) { td { (notes[i]) } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A bar from `x` with a 4px rounded right end and a square baseline end.
fn rounded_bar(x: f64, y: f64, len: f64, t: f64) -> String {
    let r = 4f64.min(len / 2.0);
    format!(
        "M{x:.1} {y:.1} H{:.1} Q{:.1} {y:.1} {:.1} {:.1} V{:.1} Q{:.1} {:.1} {:.1} {:.1} H{x:.1} Z",
        x + len - r,
        x + len,
        x + len,
        y + r,
        y + t - r,
        x + len,
        y + t,
        x + len - r,
        y + t
    )
}

/* ---------- share bar ---------- */

/// One part of a whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    /// Legend name.
    pub label: String,
    /// Amount.
    pub value: f64,
}

/// One whole split into parts: a tall segmented bar with a legend (instead of a donut).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShareBarProps {
    /// What it shows.
    pub title: String,
    /// Parts in order (at most five; fold the rest into "Other").
    pub parts: Vec<Part>,
    /// How amounts are written.
    pub format: ValueFormat,
}

/// Renders the share bar. Each block prints its share when it is wide enough.
#[must_use]
pub fn share_bar(props: &ShareBarProps) -> Markup {
    let total: f64 = props
        .parts
        .iter()
        .map(|p| p.value)
        .sum::<f64>()
        .max(f64::EPSILON);
    let (w, h, gap) = (640.0, 28.0, 2.0);
    let visible: Vec<(usize, &Part)> = props
        .parts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.value > 0.0)
        .collect();
    let usable = w - gap * (visible.len().saturating_sub(1)) as f64;
    let mut cursor = 0.0;
    let blocks: Vec<(usize, &Part, f64, f64)> = visible
        .iter()
        .map(|(slot, part)| {
            let width = usable * part.value / total;
            let x = cursor;
            cursor += width + gap;
            (*slot, *part, x, width)
        })
        .collect();
    let series: Vec<Series> = props
        .parts
        .iter()
        .map(|p| Series {
            name: p.label.clone(),
            values: vec![],
        })
        .collect();
    html! {
        figure.chart.chart-share {
            svg.chart-svg role="img" aria-label=(format!("{}: {}", props.title, props.parts.iter().map(|p| format!("{} {}%", p.label, (p.value / total * 100.0).round())).collect::<Vec<_>>().join(", "))) viewBox=(format!("0 0 {w} {h}")) {
                @for (slot, part, x, width) in blocks {
                    @let share = (part.value / total * 100.0).round();
                    g.chart-bar {
                        title { (part.label) ": " (props.format.full(part.value)) " (" (share) "%)" }
                        rect.chart-mark x=(format!("{x:.1}")) y="0" width=(format!("{width:.1}")) height=(h) rx="4" style=(format!("fill: {}", color(slot))) {}
                        @if width > 44.0 {
                            text.chart-inside x=(format!("{:.1}", x + 8.0)) y="18" style=(format!("fill: var(--chart-ink-{})", slot % 5 + 1)) { (share) "%" }
                        }
                    }
                }
            }
            ul.chart-legend {
                @for (i, s) in series.iter().enumerate() {
                    li { span.key style=(format!("--key: {}", color(i))) {} (s.name) }
                }
            }
            (table_view(&props.title, &props.parts.iter().map(|p| p.label.clone()).collect::<Vec<_>>(), &[Series { name: "Amount".into(), values: props.parts.iter().map(|p| p.value).collect() }], props.format))
        }
    }
}

/* ---------- gallery ---------- */

fn days(n: usize) -> Vec<String> {
    (1..=n).map(|d| format!("Nov {d}")).collect()
}

const REVENUE: [f64; 14] = [
    1840.0, 2110.0, 1975.0, 2380.0, 2610.0, 2290.0, 2850.0, 3120.0, 2980.0, 3310.0, 3590.0, 3420.0,
    3880.0, 4125.0,
];

/// Gallery entry for the sparkline.
#[must_use]
pub fn sparkline_component() -> Component<SparklineProps> {
    Component::new("sparkline", sparkline)
        .group("Charts")
        .notes("A trend without axes, for stat tiles. The latest point is marked in the accent; the line is the de-emphasis hue.")
        .example("rising", SparklineProps { label: "Revenue, last 14 days, rising".into(), values: REVENUE.to_vec() })
        .example("flat", SparklineProps { label: "Refunds, last 7 days, flat".into(), values: vec![3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0] })
}

/// Gallery entry for the line chart.
#[must_use]
pub fn line_chart_component() -> Component<LineChartProps> {
    Component::new("line_chart", line_chart)
        .group("Charts")
        .notes("Change over time. One y axis, always. Hover a day for every series' value; the table view has the same numbers.")
        .example("revenue", LineChartProps { title: "Revenue by day".into(), labels: days(14), series: vec![Series { name: "Revenue".into(), values: REVENUE.to_vec() }], format: ValueFormat::Money })
        .example("two_series", LineChartProps {
            title: "Orders by channel".into(), labels: days(7), format: ValueFormat::Count,
            series: vec![
                Series { name: "Web".into(), values: vec![42.0, 48.0, 45.0, 52.0, 58.0, 61.0, 66.0] },
                Series { name: "Repeat delivery".into(), values: vec![18.0, 19.0, 21.0, 20.0, 24.0, 26.0, 25.0] },
            ],
        })
}

/// Gallery entry for the bar chart.
#[must_use]
pub fn bar_chart_component() -> Component<BarChartProps> {
    let bar = |label: &str, value: f64, note: Option<&str>| Bar {
        label: label.into(),
        value,
        note: note.map(Into::into),
    };
    Component::new("bar_chart", bar_chart)
        .group("Charts")
        .notes("Ranked categories, or the steps of a funnel. One number at each bar's tip; anything else goes in the tooltip and the table.")
        .example("best_sellers", BarChartProps {
            title: "Best sellers, units this week".into(), format: ValueFormat::Count, funnel: false,
            bars: vec![bar("Salmon kibble 12 kg", 184.0, None), bar("Catnip mouse trio", 141.0, None), bar("Orthopedic bed M", 97.0, None), bar("Hemp rope toy", 76.0, None), bar("Seed mix 2 kg", 42.0, None)],
        })
        .example("funnel", BarChartProps {
            title: "Checkout funnel, last 7 days".into(), format: ValueFormat::Count, funnel: true,
            bars: vec![bar("Added to cart", 1240.0, None), bar("Started checkout", 610.0, Some("49% of the step before")), bar("Paid", 472.0, Some("77% of the step before")), bar("Shipped", 455.0, Some("96% of the step before"))],
        })
}

/// Gallery entry for the share bar.
#[must_use]
pub fn share_bar_component() -> Component<ShareBarProps> {
    let part = |label: &str, value: f64| Part {
        label: label.into(),
        value,
    };
    Component::new("share_bar", share_bar)
        .group("Charts")
        .notes("Parts of one whole, used instead of a donut: lengths compare better than angles. Five parts at most.")
        .example("revenue_by_category", ShareBarProps {
            title: "Revenue by category".into(), format: ValueFormat::Money,
            parts: vec![part("Dog", 18_420.0), part("Cat", 12_960.0), part("Fish", 4_110.0), part("Bird", 2_380.0), part("Small pets", 1_570.0)],
        })
}
