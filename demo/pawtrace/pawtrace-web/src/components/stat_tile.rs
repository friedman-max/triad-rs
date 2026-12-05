//! `stat_tile`: one headline number, its change, and its trend.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

use super::charts::{SparklineProps, ValueFormat, sparkline};
use super::icon::{Icon, svg};

/// A KPI.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StatTileProps {
    /// Sentence case, no colon ("Revenue today").
    pub label: String,
    /// The number.
    pub value: f64,
    /// How it is written (compacted: 12.9K, $4.2M).
    pub format: ValueFormat,
    /// Change in percent against `period`.
    pub delta: Option<f64>,
    /// The period the delta compares with ("vs yesterday").
    pub period: String,
    /// Whether a rise is good news (revenue) or bad (refunds).
    pub up_is_good: bool,
    /// Recent points for a sparkline, oldest first.
    pub trend: Vec<f64>,
}

/// Renders the tile. The delta's colour says good or bad; its arrow and sign say up or down, so
/// colour is never the only cue.
#[must_use]
pub fn stat_tile(props: &StatTileProps) -> Markup {
    html! {
        div.stat-tile {
            p.stat-label { (props.label) }
            p.stat-value { (props.format.compact(props.value)) }
            @if let Some(delta) = props.delta {
                @let up = delta >= 0.0;
                @let good = up == props.up_is_good || delta == 0.0;
                p class=(if good { "stat-delta tone-ok" } else { "stat-delta tone-bad" }) {
                    (svg(if up { Icon::ChevronUp } else { Icon::ChevronDown }, 14))
                    span { (if up { "+" } else { "−" }) (format!("{:.1}%", delta.abs())) }
                    span.stat-period { (props.period) }
                }
            }
            @if props.trend.len() > 1 {
                (sparkline(&SparklineProps { label: format!("{}, recent trend", props.label), values: props.trend.clone() }))
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<StatTileProps> {
    Component::new("stat_tile", stat_tile)
        .group("Data")
        .notes("Label, compact value, signed delta against a named period, optional sparkline. Fades in once (no count-up).")
        .example("revenue", StatTileProps { label: "Revenue today".into(), value: 4125.0, format: ValueFormat::Money, delta: Some(6.3), period: "vs yesterday".into(), up_is_good: true, trend: vec![1840.0, 2110.0, 1975.0, 2380.0, 2610.0, 2290.0, 2850.0, 3120.0, 2980.0, 3310.0, 3590.0, 4125.0] })
        .example("bad_rise", StatTileProps { label: "Refunds this week".into(), value: 14.0, format: ValueFormat::Count, delta: Some(40.0), period: "vs last week".into(), up_is_good: false, trend: vec![] })
        .example("plain", StatTileProps { label: "Open follow-ups".into(), value: 23.0, ..StatTileProps::default() })
}
