//! A component gallery for development, in the spirit of Storybook but rendered by the server.
//!
//! A component is a plain function from a typed props struct to [`Markup`]. Its named examples
//! are declared next to it with a [`Component`] builder, and a [`Gallery`] lists the components:
//!
//! ```
//! use schemars::JsonSchema;
//! use serde::{Deserialize, Serialize};
//! use triad_web::gallery::{Component, Gallery};
//! use triad_web::maud::{Markup, html};
//!
//! #[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
//! pub struct BadgeProps {
//!     pub label: String,
//!     pub tone: Tone,
//! }
//!
//! #[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema)]
//! #[serde(rename_all = "snake_case")]
//! pub enum Tone {
//!     #[default]
//!     Neutral,
//!     Ok,
//!     Bad,
//! }
//!
//! pub fn badge(props: &BadgeProps) -> Markup {
//!     html! { span class=(format!("badge badge-{:?}", props.tone).to_lowercase()) { (props.label) } }
//! }
//!
//! pub fn component() -> Component<BadgeProps> {
//!     Component::new("badge", badge)
//!         .group("Base")
//!         .notes("A short status label.")
//!         .example("neutral", BadgeProps { label: "Draft".into(), tone: Tone::Neutral })
//!         .example("ok", BadgeProps { label: "In stock".into(), tone: Tone::Ok })
//! }
//!
//! let gallery = Gallery::new().component(component());
//! let rendered = gallery.examples();
//! assert_eq!(rendered.len(), 2);
//! assert!(rendered[1].html.contains("In stock"));
//! ```
//!
//! [`WebApp::gallery`](crate::WebApp::gallery) serves it at `/_triad/components` in debug
//! builds. Release builds mount nothing, so the example code is never called and the linker
//! drops it. Each component page shows every example in its own `<iframe>` (real media queries,
//! no style leaks), a props panel whose controls come from the props' JSON Schema, a light/dark
//! switch, mobile/tablet/desktop widths, a Rust usage snippet and the notes.
//!
//! The same declarations drive tests: [`Gallery::examples`] renders every example for snapshot
//! tests, and [`Gallery::frame_html`] gives the exact document a browser loads, for page-weight
//! and accessibility checks.

// The page renderers below are reached only from the debug-only routes; release builds keep the
// public API (examples, snapshots, page weight) and drop the rest.
#![cfg_attr(not(debug_assertions), allow(dead_code))]

use std::collections::BTreeSet;
use std::fmt::Debug;
use std::sync::Arc;

use maud::{DOCTYPE, Markup, html};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::assets::{BASE_CSS_PATH, DATASTAR_PATH, stylesheet_path};
use crate::forms::{self, Kind};

/// Where the gallery is served.
pub const GALLERY_PATH: &str = "/_triad/components";

/// The bound every props type meets. Derive `Clone, Debug, Serialize, Deserialize, JsonSchema`.
pub trait Props:
    Serialize + DeserializeOwned + JsonSchema + Debug + Clone + Send + Sync + 'static
{
}

impl<T> Props for T where
    T: Serialize + DeserializeOwned + JsonSchema + Debug + Clone + Send + Sync + 'static
{
}

/// How an example sits in its frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// Padding around the component (buttons, badges, cards).
    #[default]
    Padded,
    /// Centred in a taller frame (dialogs, toasts, empty states).
    Centered,
    /// Edge to edge (navigation, page headers, shells). The frame adds no `main` landmark, so
    /// a shell can bring its own.
    Fullscreen,
}

type Render<P> = Arc<dyn Fn(&P) -> Markup + Send + Sync>;

/// One component and its named examples.
pub struct Component<P: Props> {
    name: &'static str,
    group: &'static str,
    notes: &'static str,
    usage: Option<&'static str>,
    layout: Layout,
    render: Render<P>,
    examples: Vec<(&'static str, P)>,
}

impl<P: Props> Component<P> {
    /// A component called `name` (snake_case, the function's name), drawn by `render`.
    #[must_use]
    pub fn new<F>(name: &'static str, render: F) -> Self
    where
        F: Fn(&P) -> Markup + Send + Sync + 'static,
    {
        Self {
            name,
            group: "Components",
            notes: "",
            usage: None,
            layout: Layout::Padded,
            render: Arc::new(render),
            examples: Vec::new(),
        }
    }

    /// The heading it is listed under (`"Base"`, `"Charts"`, `"Shop"`).
    #[must_use]
    pub fn group(mut self, group: &'static str) -> Self {
        self.group = group;
        self
    }

    /// A few sentences on when and how to use it. Shown on its page.
    #[must_use]
    pub fn notes(mut self, notes: &'static str) -> Self {
        self.notes = notes;
        self
    }

    /// Replaces the generated usage snippet (`name(&Props { .. })` from the example's `Debug`).
    #[must_use]
    pub fn usage(mut self, usage: &'static str) -> Self {
        self.usage = Some(usage);
        self
    }

    /// How examples sit in their frame. The default is [`Layout::Padded`].
    #[must_use]
    pub fn layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self
    }

    /// A named example: one state worth seeing and snapshotting (`"primary"`, `"disabled"`).
    #[must_use]
    pub fn example(mut self, name: &'static str, props: P) -> Self {
        self.examples.push((name, props));
        self
    }

    /// The component's name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Renders one example, or `None` when there is no example with that name.
    #[must_use]
    pub fn render(&self, example: &str) -> Option<Markup> {
        self.examples
            .iter()
            .find(|(name, _)| *name == example)
            .map(|(_, props)| (self.render)(props))
    }
}

/// The type-erased side of a [`Component`], so one gallery holds many props types.
trait Entry: Send + Sync {
    fn name(&self) -> &'static str;
    fn group(&self) -> &'static str;
    fn notes(&self) -> &'static str;
    fn layout(&self) -> Layout;
    fn example_names(&self) -> Vec<&'static str>;
    fn render_example(&self, example: &str) -> Option<Markup>;
    fn example_json(&self, example: &str) -> Option<Map<String, Value>>;
    fn render_json(&self, value: Value) -> Result<Markup, String>;
    fn usage(&self, example: &str) -> String;
    fn schema(&self) -> Value;
}

impl<P: Props> Entry for Component<P> {
    fn name(&self) -> &'static str {
        self.name
    }
    fn group(&self) -> &'static str {
        self.group
    }
    fn notes(&self) -> &'static str {
        self.notes
    }
    fn layout(&self) -> Layout {
        self.layout
    }
    fn example_names(&self) -> Vec<&'static str> {
        self.examples.iter().map(|(name, _)| *name).collect()
    }
    fn render_example(&self, example: &str) -> Option<Markup> {
        self.render(example)
    }
    fn example_json(&self, example: &str) -> Option<Map<String, Value>> {
        let (_, props) = self.examples.iter().find(|(name, _)| *name == example)?;
        match serde_json::to_value(props) {
            Ok(Value::Object(map)) => Some(map),
            _ => None,
        }
    }
    fn render_json(&self, value: Value) -> Result<Markup, String> {
        let props: P = serde_json::from_value(value).map_err(|error| error.to_string())?;
        Ok((self.render)(&props))
    }
    fn usage(&self, example: &str) -> String {
        if let Some(usage) = self.usage {
            return usage.to_owned();
        }
        self.examples
            .iter()
            .find(|(name, _)| *name == example)
            .map(|(_, props)| format!("{}(&{props:#?})", self.name))
            .unwrap_or_default()
    }
    fn schema(&self) -> Value {
        serde_json::to_value(schemars::schema_for!(P)).unwrap_or(Value::Null)
    }
}

/// Every component the gallery shows, in the order added.
#[derive(Clone, Default)]
pub struct Gallery {
    entries: Vec<Arc<dyn Entry>>,
    brands: Vec<(&'static str, &'static str)>,
}

/// One rendered example, for snapshot tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// The component's name.
    pub component: &'static str,
    /// The component's group.
    pub group: &'static str,
    /// The example's name.
    pub example: &'static str,
    /// The markup, as rendered.
    pub html: String,
}

impl Rendered {
    /// `component__example`: a stable snapshot name.
    #[must_use]
    pub fn snapshot_name(&self) -> String {
        format!("{}__{}", self.component, self.example)
    }

    /// The markup with one tag per line, so a snapshot diff points at the change.
    #[must_use]
    pub fn pretty(&self) -> String {
        pretty_html(&self.html)
    }
}

impl Gallery {
    /// An empty gallery.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a component.
    ///
    /// # Panics
    /// When the name is already taken, the component has no examples, or two examples share a
    /// name. These are mistakes in the declarations; the first test that builds the gallery
    /// reports them.
    #[must_use]
    pub fn component<P: Props>(mut self, component: Component<P>) -> Self {
        assert!(
            !self.entries.iter().any(|e| e.name() == component.name),
            "the gallery already has a component called `{}`",
            component.name
        );
        assert!(
            !component.examples.is_empty(),
            "component `{}` has no examples; add one with `.example(name, props)`",
            component.name
        );
        let mut seen = BTreeSet::new();
        for (name, _) in &component.examples {
            assert!(
                seen.insert(*name),
                "component `{}` has two examples called `{name}`",
                component.name
            );
        }
        self.entries.push(Arc::new(component));
        self
    }

    /// Adds a brand: a class put on the frame's `<html>` so one set of components can be seen in
    /// several looks (a shop and a back office). With brands, the toolbar shows a picker; the
    /// first is the default.
    #[must_use]
    pub fn brand(mut self, label: &'static str, class: &'static str) -> Self {
        self.brands.push((label, class));
        self
    }

    /// Component names, in order.
    #[must_use]
    pub fn component_names(&self) -> Vec<&'static str> {
        self.entries.iter().map(|e| e.name()).collect()
    }

    /// Every example of every component, rendered. Snapshot these.
    #[must_use]
    pub fn examples(&self) -> Vec<Rendered> {
        self.entries
            .iter()
            .flat_map(|entry| {
                entry.example_names().into_iter().filter_map(|example| {
                    entry.render_example(example).map(|markup| Rendered {
                        component: entry.name(),
                        group: entry.group(),
                        example,
                        html: markup.into_string(),
                    })
                })
            })
            .collect()
    }

    /// The full document a browser loads for one example's frame, with no prop overrides.
    #[must_use]
    pub fn frame_html(&self, component: &str, example: &str, theme: Theme) -> Option<String> {
        let entry = self.entry(component)?;
        let markup = entry.render_example(example)?;
        let brand = self.brands.first().map_or("", |(_, class)| *class);
        Some(frame_document(entry.as_ref(), &markup, theme, brand).into_string())
    }

    fn entry(&self, name: &str) -> Option<&Arc<dyn Entry>> {
        self.entries.iter().find(|e| e.name() == name)
    }
}

/// The colour scheme a frame renders in: `data-theme` on its `<html>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    /// `data-theme="light"`.
    #[default]
    Light,
    /// `data-theme="dark"`.
    Dark,
}

impl Theme {
    fn parse(raw: Option<&str>) -> Self {
        if raw == Some("dark") {
            Self::Dark
        } else {
            Self::Light
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// Breaks markup into one tag per line, indented by depth. Text stays on its tag's line.
///
/// ```
/// let pretty = triad_web::gallery::pretty_html("<p class=\"a\">Hi <b>there</b></p><br>");
/// assert_eq!(pretty, "<p class=\"a\">\n  Hi\n  <b>\n    there\n  </b>\n</p>\n<br>\n");
/// ```
#[must_use]
pub fn pretty_html(html: &str) -> String {
    const VOID: [&str; 14] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source",
        "track", "wbr", "!doctype",
    ];
    let mut out = String::new();
    let mut depth = 0usize;
    let mut rest = html;
    let push = |out: &mut String, depth: usize, text: &str| {
        out.push_str(&"  ".repeat(depth));
        out.push_str(text);
        out.push('\n');
    };
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix('<') {
            let end = tag_end(stripped).map_or(rest.len(), |i| i + 2);
            let tag = &rest[..end];
            rest = &rest[end..];
            let name: String = tag
                .trim_start_matches(['<', '/'])
                .chars()
                .take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/')
                .collect::<String>()
                .to_ascii_lowercase();
            if tag.starts_with("</") {
                depth = depth.saturating_sub(1);
                push(&mut out, depth, tag);
            } else {
                push(&mut out, depth, tag);
                if !VOID.contains(&name.as_str()) && !tag.ends_with("/>") {
                    depth += 1;
                }
            }
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = rest[..end].trim();
            if !text.is_empty() {
                push(&mut out, depth, text);
            }
            rest = &rest[end..];
        }
    }
    out
}

/// Index of the `>` that closes a tag, skipping `>` inside quoted attribute values.
fn tag_end(after_lt: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in after_lt.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

// ---------------------------------------------------------------------------------- controls

/// One editable prop in the props panel.
struct Control {
    field: String,
    kind: Kind,
    nullable: bool,
}

impl Control {
    fn signal(&self) -> String {
        signal_name(&self.field)
    }
}

fn signal_name(field: &str) -> String {
    format!("p_{field}")
}

fn controls(schema: &Value) -> Vec<Control> {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    properties
        .iter()
        .map(|(name, prop)| {
            let field = forms::field(schema, prop);
            Control {
                field: name.clone(),
                kind: field.kind,
                nullable: field.nullable,
            }
        })
        .collect()
}

/// Applies `p.<field>` query values over an example's JSON, using the schema to turn text into
/// numbers, booleans and enum variants (the same rules as command forms).
fn apply_overrides(
    component: &str,
    schema: &Value,
    mut base: Map<String, Value>,
    pairs: &[(String, String)],
) -> Result<Value, String> {
    let controls = controls(schema);
    for (key, raw) in pairs {
        let Some(field) = key.strip_prefix("p.") else {
            continue;
        };
        let Some(control) = controls.iter().find(|c| c.field == field) else {
            return Err(format!("`{component}` has no prop `{field}`"));
        };
        if matches!(control.kind, Kind::Unsupported(_)) {
            continue;
        }
        let shape = forms::Field {
            kind: control.kind.clone(),
            nullable: control.nullable,
        };
        let value = forms::coerce(component, field, &shape, raw).map_err(|e| e.to_string())?;
        base.insert(field.to_owned(), value);
    }
    Ok(Value::Object(base))
}

// ------------------------------------------------------------------------------------ pages

fn layout_class(layout: Layout) -> &'static str {
    match layout {
        Layout::Padded => "triad-frame-padded",
        Layout::Centered => "triad-frame-centered",
        Layout::Fullscreen => "triad-frame-fullscreen",
    }
}

/// One example on its own page: the app's styles, Datastar, and the frame-sizing script.
fn frame_document(entry: &dyn Entry, body: &Markup, theme: Theme, brand: &str) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" data-theme=(theme.as_str()) class=(brand) {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                link rel="icon" href="data:,";
                title { (entry.name()) " · gallery" }
                link rel="stylesheet" href=(BASE_CSS_PATH);
                @if let Some(path) = stylesheet_path() {
                    link rel="stylesheet" href=(path);
                }
                link rel="stylesheet" href=(format!("{GALLERY_PATH}/frame.css"));
                script type="module" src=(DATASTAR_PATH) {}
                script type="module" src=(format!("{GALLERY_PATH}/frame.js")) {}
            }
            body class=(layout_class(entry.layout())) {
                // A full-screen example is a whole page shell with its own landmarks (a
                // `header`, a `nav`, its own `main`), so the frame adds none around it.
                @if entry.layout() == Layout::Fullscreen {
                    div class="triad-frame" { (body) }
                } @else {
                    main class="triad-frame" { (body) }
                }
            }
        }
    }
}

/// The gallery's own pages: its chrome stylesheet only, so the app's CSS cannot restyle it.
fn chrome_document(title: &str, body: &Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                link rel="icon" href="data:,";
                title { (title) " · triad components" }
                link rel="stylesheet" href=(format!("{GALLERY_PATH}/gallery.css"));
                script type="module" src=(DATASTAR_PATH) {}
                @if cfg!(debug_assertions) {
                    script type="module" src=(crate::assets::RELOAD_SCRIPT_PATH) {}
                }
            }
            body { (body) }
        }
    }
}

fn sidebar(gallery: &Gallery, current: Option<&str>) -> Markup {
    let mut groups: Vec<&'static str> = Vec::new();
    for entry in &gallery.entries {
        if !groups.contains(&entry.group()) {
            groups.push(entry.group());
        }
    }
    html! {
        nav class="g-side" aria-label="Components" {
            a class="g-brand" href=(GALLERY_PATH) { "triad " span { "components" } }
            label class="g-search" {
                span class="g-sr" { "Filter components" }
                input type="search" placeholder="Filter" data-bind="q" autocomplete="off";
            }
            @for group in &groups {
                h2 { (group) }
                ul {
                    @for entry in gallery.entries.iter().filter(|e| e.group() == *group) {
                        li data-show=(format!("$q == '' || '{}'.includes($q.toLowerCase())", entry.name())) {
                            a href=(format!("{GALLERY_PATH}/{}", entry.name()))
                                aria-current=[(current == Some(entry.name())).then_some("page")] {
                                (entry.name())
                                span class="g-count" { (entry.example_names().len()) }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn index_page(gallery: &Gallery) -> Markup {
    let examples: usize = gallery
        .entries
        .iter()
        .map(|e| e.example_names().len())
        .sum();
    chrome_document(
        "Components",
        &html! {
            div class="g-shell" data-signals="{q: ''}" {
                (sidebar(gallery, None))
                main class="g-main" {
                    h1 { "Components" }
                    p class="g-lead" {
                        (gallery.entries.len()) " components, " (examples) " examples. "
                        "Every example is a snapshot test, an accessibility check and a page-weight check."
                    }
                    @if gallery.entries.is_empty() {
                        p { "No components yet. Run " code { "cargo triad add component button" } "." }
                    }
                    div class="g-cards" {
                        @for entry in &gallery.entries {
                            a class="g-card" href=(format!("{GALLERY_PATH}/{}", entry.name()))
                                data-show=(format!("$q == '' || '{}'.includes($q.toLowerCase())", entry.name())) {
                                strong { (entry.name()) }
                                span { (entry.group()) " · " (entry.example_names().len()) " examples" }
                                @if !entry.notes().is_empty() { p { (entry.notes()) } }
                            }
                        }
                    }
                }
            }
        },
    )
}

/// A JavaScript string literal (JSON is valid JS), for Datastar expressions.
fn js(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "''".to_owned())
}

/// `'/_triad/components/x/frame?example=' + encodeURIComponent($ex) + …`: the frame URL as a
/// Datastar expression over the toolbar's signals and, for the playground, every prop.
fn frame_src(name: &str, example: Option<&str>, controls: &[Control]) -> String {
    let mut parts = vec![js(&format!("{GALLERY_PATH}/{name}/frame?example="))];
    parts.push(match example {
        Some(example) => js(example),
        None => "encodeURIComponent($ex)".to_owned(),
    });
    parts.push("'&theme=' + $theme + '&brand=' + encodeURIComponent($brand)".to_owned());
    if example.is_none() {
        for control in controls {
            if matches!(control.kind, Kind::Unsupported(_)) {
                continue;
            }
            parts.push(format!(
                "{} + encodeURIComponent(String(${} ?? ''))",
                js(&format!("&p.{}=", control.field)),
                control.signal()
            ));
        }
    }
    parts.join(" + ")
}

/// Datastar statements that load an example's values into the playground's signals.
fn load_example(example: &str, values: &Map<String, Value>, controls: &[Control]) -> String {
    example_assignments(example, values, controls).join("; ")
}

/// `$ex = …` and one `$p_… = …` per editable prop.
fn example_assignments(
    example: &str,
    values: &Map<String, Value>,
    controls: &[Control],
) -> Vec<String> {
    let mut statements = vec![format!("$ex = {}", js(example))];
    for control in controls {
        if matches!(control.kind, Kind::Unsupported(_)) {
            continue;
        }
        let value = values.get(&control.field).cloned().unwrap_or(Value::Null);
        statements.push(format!("${} = {}", control.signal(), value));
    }
    statements
}

/// One Datastar expression for the "Start from" select: loads the chosen example's values.
fn pick_example(entry: &dyn Entry, examples: &[&str], controls: &[Control]) -> String {
    let mut branches = String::new();
    for example in examples {
        let values = entry.example_json(example).unwrap_or_default();
        let assignments = example_assignments(example, &values, controls).join(", ");
        branches.push_str(&format!(
            "el.value === {} ? ({assignments}) : ",
            js(example)
        ));
    }
    branches.push_str("null");
    branches
}

fn component_page(gallery: &Gallery, entry: &dyn Entry) -> Markup {
    let name = entry.name();
    let schema = entry.schema();
    let controls = controls(&schema);
    let examples = entry.example_names();
    let first = examples.first().copied().unwrap_or_default();
    let first_values = entry.example_json(first).unwrap_or_default();
    let mut signals = Map::new();
    signals.insert("q".into(), Value::String(String::new()));
    signals.insert("theme".into(), Value::String("light".into()));
    signals.insert(
        "brand".into(),
        Value::String(gallery.brands.first().map_or("", |(_, c)| *c).into()),
    );
    signals.insert("vw".into(), Value::from(0));
    signals.insert("ex".into(), Value::String(first.into()));
    for control in &controls {
        if matches!(control.kind, Kind::Unsupported(_)) {
            continue;
        }
        let value = first_values
            .get(&control.field)
            .cloned()
            .unwrap_or(Value::Null);
        signals.insert(control.signal(), value);
    }
    let signals = Value::Object(signals).to_string();
    let width = "$vw ? 'width: ' + $vw + 'px' : 'width: 100%'";
    let body = html! {
        div class="g-shell" data-signals=(signals) {
            (sidebar(gallery, Some(name)))
            main class="g-main" {
                header class="g-head" {
                    p class="g-crumb" { (entry.group()) }
                    h1 { (name) }
                    @if !entry.notes().is_empty() { p class="g-lead" { (entry.notes()) } }
                }
                div class="g-toolbar" role="toolbar" aria-label="Preview settings" {
                    div class="g-seg" role="group" aria-label="Theme" {
                        @for (value, label) in [("light", "Light"), ("dark", "Dark")] {
                            button type="button" data-on:click=(format!("$theme = '{value}'"))
                                data-attr:aria-pressed=(format!("$theme == '{value}'")) { (label) }
                        }
                    }
                    div class="g-seg" role="group" aria-label="Viewport width" {
                        @for (px, label) in [(390, "Mobile"), (768, "Tablet"), (1280, "Desktop"), (0, "Fill")] {
                            button type="button" data-on:click=(format!("$vw = {px}"))
                                data-attr:aria-pressed=(format!("$vw == {px}")) {
                                (label)
                                @if px > 0 { span class="g-px" { " " (px) } }
                            }
                        }
                    }
                    @if gallery.brands.len() > 1 {
                        label class="g-select" {
                            "Brand "
                            select data-bind="brand" {
                                @for (label, class) in &gallery.brands {
                                    option value=(class) { (label) }
                                }
                            }
                        }
                    }
                }

                section class="g-play" aria-labelledby="play-h" {
                    h2 id="play-h" { "Playground" }
                    div class="g-play-grid" {
                        div class="g-stage" {
                            div class="g-frame-wrap" data-attr:style=(width) {
                                iframe class="g-frame" title=(format!("{name} playground"))
                                    src=(format!("{GALLERY_PATH}/{name}/frame?example={first}"))
                                    data-attr:src=(frame_src(name, None, &controls)) {}
                            }
                        }
                        form class="g-props" aria-label="Props" data-on:submit__prevent="el.reportValidity()" {
                            label class="g-field" {
                                span { "Start from" }
                                select data-bind="ex" data-on:change=(pick_example(entry, &examples, &controls)) {
                                    @for example in &examples { option value=(example) { (example) } }
                                }
                            }
                            @for control in &controls {
                                (control_input(control, &first_values))
                            }
                        }
                    }
                }

                section aria-labelledby="ex-h" {
                    h2 id="ex-h" { "Examples" }
                    div class="g-examples" {
                        @for example in &examples {
                            @let values = entry.example_json(example).unwrap_or_default();
                            article class="g-example" aria-labelledby=(format!("ex-{example}")) {
                                header {
                                    h3 id=(format!("ex-{example}")) { (example) }
                                    button type="button" class="g-link"
                                        data-on:click=(load_example(example, &values, &controls)) {
                                        "Edit in playground"
                                    }
                                }
                                div class="g-frame-wrap" data-attr:style=(width) {
                                    iframe class="g-frame" title=(format!("{name}: {example}")) loading="lazy"
                                        src=(format!("{GALLERY_PATH}/{name}/frame?example={example}"))
                                        data-attr:src=(frame_src(name, Some(example), &controls)) {}
                                }
                                details class="g-usage" {
                                    summary { "Rust" }
                                    pre { code { (entry.usage(example)) } }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    chrome_document(name, &body)
}

fn control_input(control: &Control, values: &Map<String, Value>) -> Markup {
    let signal = control.signal();
    let id = format!("prop-{}", control.field);
    html! {
        @match &control.kind {
            Kind::Boolean => {
                label class="g-field g-check" for=(id) {
                    input id=(id) type="checkbox" data-bind=(signal);
                    span { (control.field) }
                }
            }
            Kind::Choice(options) => {
                label class="g-field" for=(id) {
                    span { (control.field) }
                    select id=(id) data-bind=(signal) {
                        @if control.nullable { option value="" { "(none)" } }
                        @for option in options { option value=(option) { (option) } }
                    }
                }
            }
            Kind::Integer | Kind::Number => {
                label class="g-field" for=(id) {
                    span { (control.field) }
                    input id=(id) type="number" step=(if control.kind == Kind::Integer { "1" } else { "any" }) data-bind=(signal);
                }
            }
            Kind::String => {
                label class="g-field" for=(id) {
                    span { (control.field) }
                    input id=(id) type="text" data-bind=(signal);
                }
            }
            Kind::Unsupported(what) => {
                label class="g-field" for=(id) {
                    span { (control.field) " " small { "(" (what) ", from the example)" } }
                    textarea id=(id) readonly rows="3" {
                        (values.get(&control.field).map(Value::to_string).unwrap_or_default())
                    }
                }
            }
        }
    }
}

fn frame_page(gallery: &Gallery, entry: &dyn Entry, pairs: &[(String, String)]) -> Markup {
    let get = |key: &str| {
        pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let theme = Theme::parse(get("theme"));
    let brand = get("brand")
        .filter(|b| gallery.brands.iter().any(|(_, class)| class == b))
        .or_else(|| gallery.brands.first().map(|(_, class)| *class))
        .unwrap_or("");
    let examples = entry.example_names();
    let example = get("example")
        .filter(|e| examples.contains(e))
        .or_else(|| examples.first().copied())
        .unwrap_or_default();
    let base = entry.example_json(example).unwrap_or_default();
    let body = apply_overrides(entry.name(), &entry.schema(), base, pairs)
        .and_then(|value| entry.render_json(value))
        .unwrap_or_else(|error| {
            html! {
                div role="alert" class="triad-frame-error" {
                    strong { "These props do not render" }
                    pre { (error) }
                }
            }
        });
    frame_document(entry, &body, theme, brand)
}

/// The gallery routes. Debug builds only: [`WebApp::gallery`](crate::WebApp::gallery) does not
/// call this in release builds.
#[cfg(debug_assertions)]
pub(crate) fn routes(gallery: Gallery) -> axum::Router {
    use axum::extract::{Path, RawQuery, State};
    use axum::http::{HeaderValue, StatusCode, header};
    use axum::response::{IntoResponse, Response};
    use axum::routing::get;

    // The gallery frames its own pages (and `/_triad` frames the gallery), so these responses
    // allow same-origin framing; the app keeps `frame-ancestors 'none'`.
    const GALLERY_CSP: &str = crate::FRAMEABLE_CONTENT_SECURITY_POLICY;

    fn html_response(markup: &Markup) -> Response {
        let mut response = (
            [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))],
            markup.clone(),
        )
            .into_response();
        response.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(GALLERY_CSP),
        );
        response
    }

    fn not_found(name: &str) -> Response {
        (
            StatusCode::NOT_FOUND,
            html_response(&chrome_document(
                "Not found",
                &html! { main class="g-main" { h1 { "No component called " code { (name) } } p { a href=(GALLERY_PATH) { "All components" } } } },
            )),
        )
            .into_response()
    }

    fn file(body: &'static str, content_type: &'static str) -> Response {
        (
            [
                (header::CONTENT_TYPE, content_type),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            body,
        )
            .into_response()
    }

    let shared = Arc::new(gallery);
    axum::Router::new()
        .route(
            GALLERY_PATH,
            get(|State(g): State<Arc<Gallery>>| async move { html_response(&index_page(&g)) }),
        )
        .route(
            &format!("{GALLERY_PATH}/gallery.css"),
            get(|| async { file(GALLERY_CSS, "text/css; charset=utf-8") }),
        )
        .route(
            &format!("{GALLERY_PATH}/frame.css"),
            get(|| async { file(FRAME_CSS, "text/css; charset=utf-8") }),
        )
        .route(
            &format!("{GALLERY_PATH}/frame.js"),
            get(|| async { file(FRAME_JS, "text/javascript; charset=utf-8") }),
        )
        .route(
            &format!("{GALLERY_PATH}/{{name}}"),
            get(
                |State(g): State<Arc<Gallery>>, Path(name): Path<String>| async move {
                    match g.entry(&name) {
                        Some(entry) => html_response(&component_page(&g, entry.as_ref())),
                        None => not_found(&name),
                    }
                },
            ),
        )
        .route(
            &format!("{GALLERY_PATH}/{{name}}/frame"),
            get(
                |State(g): State<Arc<Gallery>>,
                 Path(name): Path<String>,
                 RawQuery(query): RawQuery| async move {
                    let pairs: Vec<(String, String)> =
                        serde_urlencoded::from_str(query.as_deref().unwrap_or_default())
                            .unwrap_or_default();
                    match g.entry(&name) {
                        Some(entry) => html_response(&frame_page(&g, entry.as_ref(), &pairs)),
                        None => not_found(&name),
                    }
                },
            ),
        )
        .with_state(shared)
}

#[cfg(debug_assertions)]
const GALLERY_CSS: &str = include_str!("../assets/gallery.css");
#[cfg(debug_assertions)]
const FRAME_CSS: &str = include_str!("../assets/gallery-frame.css");
#[cfg(debug_assertions)]
const FRAME_JS: &str = include_str!("../assets/gallery-frame.js");

#[cfg(test)]
mod tests {
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
    struct ButtonProps {
        label: String,
        variant: Variant,
        disabled: bool,
        count: Option<u32>,
        tags: Vec<String>,
    }

    #[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
    #[serde(rename_all = "snake_case")]
    enum Variant {
        #[default]
        Primary,
        Danger,
    }

    fn button(p: &ButtonProps) -> Markup {
        html! {
            button class=(format!("{:?}", p.variant)) disabled[p.disabled] {
                (p.label) @if let Some(n) = p.count { " (" (n) ")" }
            }
        }
    }

    fn gallery() -> Gallery {
        Gallery::new().brand("Shop", "brand-shop").component(
            Component::new("button", button)
                .group("Base")
                .example(
                    "primary",
                    ButtonProps {
                        label: "Save".into(),
                        ..Default::default()
                    },
                )
                .example(
                    "danger",
                    ButtonProps {
                        label: "Delete".into(),
                        variant: Variant::Danger,
                        disabled: true,
                        ..Default::default()
                    },
                ),
        )
    }

    #[test]
    fn examples_render_in_order_with_stable_names() {
        let rendered = gallery().examples();
        let names: Vec<String> = rendered.iter().map(Rendered::snapshot_name).collect();
        assert_eq!(names, ["button__primary", "button__danger"]);
        assert!(rendered[1].html.contains("disabled"));
    }

    #[test]
    fn controls_come_from_the_schema() {
        let entry = gallery().entries[0].clone();
        let kinds: Vec<(String, Kind, bool)> = controls(&entry.schema())
            .into_iter()
            .map(|c| (c.field, c.kind, c.nullable))
            .collect();
        assert!(kinds.contains(&("label".into(), Kind::String, false)));
        assert!(kinds.contains(&("disabled".into(), Kind::Boolean, false)));
        assert!(kinds.contains(&("count".into(), Kind::Integer, true)));
        assert!(
            kinds.contains(&(
                "variant".into(),
                Kind::Choice(vec!["primary".into(), "danger".into()]),
                false
            )),
            "{kinds:?}"
        );
        assert!(
            kinds
                .iter()
                .any(|(f, k, _)| f == "tags" && matches!(k, Kind::Unsupported(_)))
        );
    }

    #[test]
    fn overrides_are_typed_by_the_schema() {
        let g = gallery();
        let entry = g.entries[0].as_ref();
        let pairs = vec![
            ("example".to_owned(), "primary".to_owned()),
            ("p.label".to_owned(), "Go".to_owned()),
            ("p.variant".to_owned(), "danger".to_owned()),
            ("p.disabled".to_owned(), "true".to_owned()),
            ("p.count".to_owned(), "3".to_owned()),
        ];
        let html = frame_page(&g, entry, &pairs).into_string();
        assert!(
            html.contains(r#"<button class="Danger" disabled>Go (3)</button>"#),
            "{html}"
        );
        assert!(
            html.contains(r#"data-theme="light" class="brand-shop""#),
            "{html}"
        );

        let bad = vec![("p.count".to_owned(), "lots".to_owned())];
        let html = frame_page(&g, entry, &bad).into_string();
        assert!(html.contains("must be a whole number"), "{html}");
        let unknown = vec![("p.colour".to_owned(), "red".to_owned())];
        assert!(
            frame_page(&g, entry, &unknown)
                .into_string()
                .contains("has no prop `colour`")
        );
    }

    #[test]
    fn the_page_wires_signals_to_the_playground() {
        let g = gallery();
        let html = component_page(&g, g.entries[0].as_ref()).into_string();
        assert!(html.contains("data-bind=\"p_label\""), "{html}");
        assert!(
            html.contains("encodeURIComponent(String($p_label ?? &#39;&#39;))")
                || html.contains("encodeURIComponent(String($p_label ?? ''))"),
            "{html}"
        );
        assert!(html.contains("Edit in playground"));
        assert!(!html.contains("p_tags"), "lists are not editable: {html}");
        assert!(
            html.contains("data-on:change=\"el.value === &quot;"),
            "choosing an example loads its values: {html}"
        );
        // Datastar stops at an attribute with no expression, and nothing after it binds.
        for chunk in html.split(" data-").skip(1) {
            let attribute = chunk.split([' ', '>']).next().unwrap_or_default();
            assert!(
                !attribute.ends_with("=\"\""),
                "an empty Datastar expression: data-{attribute}"
            );
        }
    }

    #[test]
    fn usage_is_generated_from_debug() {
        let g = gallery();
        let usage = g.entries[0].usage("primary");
        assert!(usage.starts_with("button(&ButtonProps {"), "{usage}");
        assert!(usage.contains("label: \"Save\""), "{usage}");
    }

    #[test]
    #[should_panic(expected = "two examples called `a`")]
    fn duplicate_examples_are_refused() {
        let _ = Gallery::new().component(
            Component::new("x", button)
                .example("a", ButtonProps::default())
                .example("a", ButtonProps::default()),
        );
    }

    #[test]
    #[should_panic(expected = "has no examples")]
    fn a_component_needs_an_example() {
        let _ = Gallery::new().component(Component::<ButtonProps>::new("x", button));
    }
}
