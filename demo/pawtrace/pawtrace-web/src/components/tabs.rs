//! `tabs`: route tabs (links) or in-page panels switched with a Datastar signal.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::Component;
use triad_web::maud::{Markup, html};

/// Links to other pages, or panels on this page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum TabsKind {
    /// Each tab is a page: links with `aria-current`.
    #[default]
    Links,
    /// Each tab shows a panel on this page: toggle buttons with `aria-pressed`, panels with
    /// `data-show`. No server round trip.
    Panels,
}

/// One tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tab {
    /// Key (panel id suffix, signal value).
    pub key: String,
    /// Visible text.
    pub label: String,
    /// Link target for route tabs.
    pub href: Option<String>,
    /// Panel text, for the gallery.
    pub body: String,
}

/// A tab bar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TabsProps {
    /// Accessible name of the bar.
    pub label: String,
    /// Unique prefix for the signal and the panel ids.
    pub id: String,
    /// Tabs, in order.
    pub tabs: Vec<Tab>,
    /// The selected key.
    pub selected: String,
    /// Links or panels.
    pub kind: TabsKind,
}

/// The bar, plus one panel per tab from `panels` (in tab order) for in-page tabs.
#[must_use]
pub fn tabs_with(props: &TabsProps, panels: Vec<Markup>) -> Markup {
    let signal = format!("_tab_{}", props.id.replace('-', "_"));
    match props.kind {
        TabsKind::Links => html! {
            nav.tabs aria-label=(props.label) {
                @for tab in &props.tabs {
                    a.tab href=(tab.href.as_deref().unwrap_or("#"))
                        aria-current=[(tab.key == props.selected).then_some("page")] { (tab.label) }
                }
            }
        },
        TabsKind::Panels => html! {
            div.tabs-panels data-signals=(format!("{{{signal}: '{}'}}", props.selected)) {
                div.tabs role="group" aria-label=(props.label) {
                    @for tab in &props.tabs {
                        button.tab type="button" aria-controls=(format!("{}-{}", props.id, tab.key))
                            aria-pressed=(if tab.key == props.selected { "true" } else { "false" })
                            data-attr:aria-pressed=(format!("${signal} === '{}'", tab.key))
                            data-on:click=(format!("${signal} = '{}'", tab.key)) { (tab.label) }
                    }
                }
                @for (tab, panel) in props.tabs.iter().zip(panels) {
                    div.tab-panel id=(format!("{}-{}", props.id, tab.key))
                        style=[(tab.key != props.selected).then_some("display: none")]
                        data-show=(format!("${signal} === '{}'", tab.key)) { (panel) }
                }
            }
        },
    }
}

/// Renders the tabs with each tab's body text as its panel.
#[must_use]
pub fn tabs(props: &TabsProps) -> Markup {
    let panels = props
        .tabs
        .iter()
        .map(|t| html! { p.muted { (t.body) } })
        .collect();
    tabs_with(props, panels)
}

fn tab(key: &str, label: &str, href: Option<&str>, body: &str) -> Tab {
    Tab {
        key: key.into(),
        label: label.into(),
        href: href.map(Into::into),
        body: body.into(),
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<TabsProps> {
    Component::new("tabs", tabs)
        .group("Navigation")
        .notes("Route tabs are links in a labelled `nav`. Panel tabs are toggle buttons (`aria-pressed`) that show one panel each with `data-show`; the first paint already shows the selected panel.")
        .example("links", TabsProps {
            label: "Order sections".into(), id: "order".into(), selected: "events".into(), kind: TabsKind::Links,
            tabs: vec![tab("summary", "Summary", Some("/orders/1"), ""), tab("events", "Events", Some("/orders/1/events"), ""), tab("replay", "Replay", Some("/orders/1/replay"), "")],
        })
        .example("panels", TabsProps {
            label: "Product details".into(), id: "product".into(), selected: "about".into(), kind: TabsKind::Panels,
            tabs: vec![
                tab("about", "About", None, "Wild-caught salmon is the first ingredient."),
                tab("feeding", "Feeding guide", None, "A 20 kg adult dog eats about 300 g a day."),
                tab("reviews", "Reviews", None, "4.8 out of 5 from 312 reviews."),
            ],
        })
}
