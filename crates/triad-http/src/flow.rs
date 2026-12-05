//! The flow of data through a triad-rs app, drawn as SVG.
//!
//! One picture explains the framework: a request becomes a command, `decide` turns the
//! command into events, the events are appended to the log, and from the log they reach
//! processes (which send more commands) and the projection runner (which folds them into read
//! tables that queries and live pages read). [`svg`] draws it with chosen [`Stage`]s
//! highlighted, so a page can say "this step happens here".
//!
//! The SVG has presentation attributes, so it is legible on its own, and classes, so a page
//! can restyle it: put [`CSS`] in the page's stylesheet and set the `--flow-*` variables for
//! dark mode. It has a `<title>` and a `<desc>` listing the highlighted steps.

use std::fmt::Write as _;

use crate::code::escape_html;

/// A step in the flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// An HTTP request or a form post.
    Request,
    /// The typed command, authorized.
    Command,
    /// `decide(state, command)`: events or a domain error, no IO.
    Decide,
    /// The event log: events appended at the stream's expected version.
    Log,
    /// Processes: react to events by sending commands.
    Process,
    /// The projection runner: folds events into rows.
    Projection,
    /// Read tables: the rows, keyed.
    Read,
    /// Queries: `GET` routes over read tables.
    Query,
    /// Live pages: rows pushed over server-sent events as they change.
    Live,
}

impl Stage {
    /// Every stage, in the order data meets them.
    pub const ALL: [Stage; 9] = [
        Stage::Request,
        Stage::Command,
        Stage::Decide,
        Stage::Log,
        Stage::Process,
        Stage::Projection,
        Stage::Read,
        Stage::Query,
        Stage::Live,
    ];

    /// The stage's id, used in URLs and as `data-stage`: `request`, `command`, `decide`,
    /// `log`, `process`, `projection`, `read`, `query`, `live`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Stage::Request => "request",
            Stage::Command => "command",
            Stage::Decide => "decide",
            Stage::Log => "log",
            Stage::Process => "process",
            Stage::Projection => "projection",
            Stage::Read => "read",
            Stage::Query => "query",
            Stage::Live => "live",
        }
    }

    /// The stage named `id`.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|stage| stage.id() == id)
    }

    /// Box title.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Stage::Request => "Request",
            Stage::Command => "Command",
            Stage::Decide => "decide",
            Stage::Log => "Event log",
            Stage::Process => "Processes",
            Stage::Projection => "Projection runner",
            Stage::Read => "Read tables",
            Stage::Query => "Queries",
            Stage::Live => "Live pages",
        }
    }

    /// One line under the title.
    #[must_use]
    pub fn caption(self) -> &'static str {
        match self {
            Stage::Request => "HTTP POST or a form",
            Stage::Command => "typed input, authorized",
            Stage::Decide => "state + command → events",
            Stage::Log => "append, in order, forever",
            Stage::Process => "event → next command",
            Stage::Projection => "fold events into rows",
            Stage::Read => "rows by key",
            Stage::Query => "GET /q/…",
            Stage::Live => "rows pushed over SSE",
        }
    }

    /// A sentence for people new to the framework.
    #[must_use]
    pub fn explain(self) -> &'static str {
        match self {
            Stage::Request => {
                "Something asks for a change: a JSON POST to /{aggregate}/{id}/commands, or a form on a page. Forms post commands too; nothing writes state directly."
            }
            Stage::Command => {
                "The body is parsed into the aggregate's command type, so a malformed or unknown command never reaches your code. An authorize hook can refuse it."
            }
            Stage::Decide => {
                "The aggregate's current state is rebuilt from its events, then decide(state, command) returns the new events or a domain error. It is a pure function: no database, no clock, no network. That is why scenarios can test it without a server."
            }
            Stage::Log => {
                "The events are appended to the global log at the stream's expected version. If another writer got there first, the append is refused instead of overwriting it; forms then run the command again on the new state. Events are never updated or deleted."
            }
            Stage::Process => {
                "A process watches the log and reacts: an order was placed, so ask for payment. It sends ordinary commands, which go through decide like any other, and records which event caused them."
            }
            Stage::Projection => {
                "The projection runner reads the log in order and folds each event into rows. Each projection keeps its own checkpoint, so it can be rebuilt from the start at any time."
            }
            Stage::Read => {
                "Rows are shaped for reading: one per product, one per order. They can always be thrown away and rebuilt from the log."
            }
            Stage::Query => {
                "A query is a declared GET route over one projection's rows, with scenarios of its own. Pages read through queries, never the log."
            }
            Stage::Live => {
                "A live query pushes its row again whenever it changes, over server-sent events, so an open page updates without polling."
            }
        }
    }

    /// Top-left corner of the stage's box.
    fn at(self) -> (u32, u32) {
        match self {
            Stage::Request => (10, 16),
            Stage::Command => (205, 16),
            Stage::Decide => (400, 16),
            Stage::Log => (595, 16),
            Stage::Process => (400, 121),
            Stage::Projection => (595, 226),
            Stage::Read => (400, 226),
            Stage::Query => (205, 226),
            Stage::Live => (10, 226),
        }
    }
}

const BOX_W: u32 = 170;
const BOX_H: u32 = 58;

/// The arrows: from, to, path.
const ARROWS: &[(Stage, Stage, &str)] = &[
    (Stage::Request, Stage::Command, "M180 45H203"),
    (Stage::Command, Stage::Decide, "M375 45H398"),
    (Stage::Decide, Stage::Log, "M570 45H593"),
    (Stage::Log, Stage::Process, "M640 74V150H572"),
    (Stage::Process, Stage::Command, "M400 150H290V76"),
    (Stage::Log, Stage::Projection, "M720 74V224"),
    (Stage::Projection, Stage::Read, "M595 255H572"),
    (Stage::Read, Stage::Query, "M400 255H377"),
    (Stage::Query, Stage::Live, "M205 255H182"),
];

/// Styles for the diagram's classes, with `--flow-*` variables for a page's own colors.
pub const CSS: &str = "\
.flow{max-width:100%;height:auto;font-family:inherit}\
.flow-box{fill:var(--flow-box,#f4f4f5);stroke:var(--flow-line,#a1a1aa);stroke-width:1.5}\
.flow-title{fill:var(--flow-ink,#18181b);font-size:15px;font-weight:600}\
.flow-caption{fill:var(--flow-muted,#52525b);font-size:12px}\
.flow-arrow{fill:none;stroke:var(--flow-line,#a1a1aa);stroke-width:1.5}\
.flow-head{fill:var(--flow-line,#a1a1aa)}\
.flow-head-on{fill:var(--flow-accent,#2563eb)}\
.flow-dim{opacity:.45}\
.flow-on .flow-box{fill:var(--flow-on,#dbeafe);stroke:var(--flow-accent,#2563eb);stroke-width:2.5}\
.flow-arrow.flow-on{stroke:var(--flow-accent,#2563eb);stroke-width:2.5;opacity:1}";

/// The diagram as an `<svg>` element, with `on` highlighted and the rest dimmed. With `on`
/// empty nothing is dimmed.
///
/// ```
/// use triad_http::flow::{Stage, svg};
/// let picture = svg(&[Stage::Decide, Stage::Log]);
/// assert!(picture.starts_with("<svg"));
/// assert!(picture.contains("data-stage=\"decide\" class=\"flow-stage flow-on\""));
/// assert!(picture.contains("data-stage=\"query\" class=\"flow-stage flow-dim\""));
/// ```
#[must_use]
pub fn svg(on: &[Stage]) -> String {
    svg_with_id("flow", on)
}

/// [`svg`] with its element ids starting `{prefix}-`, for a page that shows the diagram more
/// than once. `prefix` should be a plain HTML id.
#[must_use]
pub fn svg_with_id(prefix: &str, on: &[Stage]) -> String {
    let prefix = escape_html(prefix);
    let lit = |stage: Stage| on.contains(&stage);
    let state = |lit: bool| {
        if lit {
            " flow-on"
        } else if on.is_empty() {
            ""
        } else {
            " flow-dim"
        }
    };
    let mut out = String::new();
    let description = if on.is_empty() {
        Stage::ALL
            .iter()
            .map(|stage| stage.title())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        format!(
            "Highlighted: {}",
            on.iter()
                .map(|stage| stage.title())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let _ = write!(
        out,
        "<svg class=\"flow\" viewBox=\"0 0 780 300\" role=\"img\" aria-labelledby=\"{prefix}-t {prefix}-d\" \
         xmlns=\"http://www.w3.org/2000/svg\"><title id=\"{prefix}-t\">How data flows through a \
         triad-rs app</title><desc id=\"{prefix}-d\">Request, command, decide, event log; from the \
         log to processes, which send commands, and to the projection runner, read tables, \
         queries and live pages. {description}</desc><defs><marker id=\"{prefix}-head\" viewBox=\"0 0 10 10\" \
         refX=\"9\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto-start-reverse\">\
         <path class=\"flow-head\" d=\"M0 0L10 5L0 10z\" fill=\"#a1a1aa\"/></marker><marker \
         id=\"{prefix}-on\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" \
         markerHeight=\"6\" orient=\"auto-start-reverse\"><path class=\"flow-head-on\" \
         d=\"M0 0L10 5L0 10z\" fill=\"#2563eb\"/></marker></defs>",
        description = escape_html(&description)
    );
    for (from, to, path) in ARROWS {
        let both = lit(*from) && lit(*to);
        let (stroke, head) = if both {
            ("#2563eb", "on")
        } else {
            ("#a1a1aa", "head")
        };
        let _ = write!(
            out,
            "<path class=\"flow-arrow{}\" d=\"{path}\" stroke=\"{stroke}\" fill=\"none\" \
             marker-end=\"url(#{prefix}-{head})\"/>",
            state(both)
        );
    }
    for stage in Stage::ALL {
        let (x, y) = stage.at();
        let _ = write!(
            out,
            "<g data-stage=\"{id}\" class=\"flow-stage{state}\"><rect class=\"flow-box\" x=\"{x}\" \
             y=\"{y}\" width=\"{BOX_W}\" height=\"{BOX_H}\" rx=\"10\" fill=\"#f4f4f5\" \
             stroke=\"#a1a1aa\"/><text class=\"flow-title\" x=\"{tx}\" y=\"{ty}\" \
             text-anchor=\"middle\">{title}</text><text class=\"flow-caption\" x=\"{tx}\" \
             y=\"{cy}\" text-anchor=\"middle\">{caption}</text></g>",
            id = stage.id(),
            state = state(lit(stage)),
            tx = x + BOX_W / 2,
            ty = y + 25,
            cy = y + 44,
            title = escape_html(stage.title()),
            caption = escape_html(stage.caption()),
        );
    }
    out.push_str("</svg>");
    out
}

/// Parses a comma-separated list of stage ids, skipping unknown ones: `decide,log`.
#[must_use]
pub fn parse_stages(list: &str) -> Vec<Stage> {
    list.split(',')
        .filter_map(|id| Stage::from_id(id.trim()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stage_is_drawn_once_with_its_caption() {
        let picture = svg(&[]);
        for stage in Stage::ALL {
            assert_eq!(
                picture
                    .matches(&format!("data-stage=\"{}\"", stage.id()))
                    .count(),
                1
            );
            assert!(picture.contains(&escape_html(stage.caption())));
            assert_eq!(Stage::from_id(stage.id()), Some(stage));
        }
        assert!(!picture.contains("flow-dim"));
        assert_eq!(
            picture.matches("<path class=\"flow-arrow").count(),
            ARROWS.len()
        );
    }

    #[test]
    fn an_arrow_lights_up_when_both_ends_do() {
        let picture = svg(&parse_stages("decide, log,nope"));
        assert!(picture.contains("flow-arrow flow-on\" d=\"M570 45H593\""));
        assert!(picture.contains("flow-arrow flow-dim\" d=\"M375 45H398\""));
        assert!(picture.contains("Highlighted: decide, Event log"));
    }

    #[test]
    fn boxes_do_not_overlap() {
        for a in Stage::ALL {
            for b in Stage::ALL {
                if a == b {
                    continue;
                }
                let ((ax, ay), (bx, by)) = (a.at(), b.at());
                let apart =
                    ax + BOX_W <= bx || bx + BOX_W <= ax || ay + BOX_H <= by || by + BOX_H <= ay;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
    }
}
