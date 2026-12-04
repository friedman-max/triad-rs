//! A Mermaid flowchart of the model: each aggregate's commands, the events they may emit and
//! the errors they may return, straight from the declarations.
//!
//! Paste the output into any Markdown that renders Mermaid (GitHub does), or print it with
//! `cargo triad describe --mermaid`.

use std::fmt::Write;

use crate::catalog::Catalog;

/// The flowchart, as Mermaid source.
///
/// Commands are boxes, events are rounded nodes joined by solid arrows, and errors hang off
/// dotted arrows. Each aggregate is a subgraph labelled with its persistence.
pub fn flowchart(catalog: &Catalog) -> String {
    let mut out = String::from("flowchart LR\n");
    for aggregate in &catalog.aggregates {
        let agg = node_id(&aggregate.name);
        let persistence = match aggregate.persistence {
            crate::Persistence::EventSourced => "event-sourced",
            crate::Persistence::StateStored => "state-stored",
        };
        let _ = writeln!(
            out,
            "  subgraph {agg}[\"{} ({persistence})\"]",
            escape(&aggregate.name)
        );
        let _ = writeln!(out, "    direction LR");
        for command in &aggregate.commands {
            let cmd = format!("{agg}_c_{}", node_id(&command.name));
            let _ = writeln!(out, "    {cmd}[\"{}\"]:::command", escape(&command.name));
            for event in &command.emits {
                let evt = format!("{agg}_e_{}", node_id(event));
                let _ = writeln!(out, "    {cmd} --> {evt}([\"{}\"]):::event", escape(event));
            }
            for code in &command.errors {
                let err = format!("{agg}_x_{}", node_id(code));
                let _ = writeln!(
                    out,
                    "    {cmd} -.-> {err}{{{{\"{}\"}}}}:::error",
                    escape(code)
                );
            }
        }
        let _ = writeln!(out, "  end");
    }
    for projection in &catalog.projections {
        let node = format!("p_{}", node_id(&projection.name));
        let mode = match projection.lifecycle {
            crate::Lifecycle::Inline => "inline",
            crate::Lifecycle::Background => "background",
            crate::Lifecycle::OnRequest => "on request",
        };
        let _ = writeln!(
            out,
            "  {node}[\"{} ({mode})\"]:::projection",
            escape(&projection.name)
        );
        for read in &projection.reads {
            if let Some((aggregate, event)) = read.split_once('.') {
                let source = format!("{}_e_{}", node_id(aggregate), node_id(event));
                let _ = writeln!(out, "  {source} -.-> {node}");
            }
        }
    }
    out.push_str("  classDef command fill:#e8f0fe,stroke:#3367d6\n");
    out.push_str("  classDef event fill:#e6f4ea,stroke:#188038\n");
    out.push_str("  classDef error fill:#fce8e6,stroke:#c5221f\n");
    out.push_str("  classDef projection fill:#fff8e1,stroke:#f9ab00\n");
    out
}

fn node_id(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn escape(text: &str) -> String {
    text.replace('"', "#quot;")
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    #[test]
    fn empty_app_is_a_valid_chart() {
        let chart = super::flowchart(&App::new("empty").catalog());
        assert!(chart.starts_with("flowchart LR\n"));
    }
}
