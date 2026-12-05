//! `icon`: inline SVG icons. Paths come from the design files; the rest follow the same 24px
//! grid and 1.8 stroke.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, PreEscaped, html};

/// Every icon the app draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[allow(missing_docs)]
pub enum Icon {
    #[default]
    Paw,
    Search,
    Cart,
    ArrowRight,
    ArrowLeft,
    Bone,
    Yarn,
    Fish,
    Bird,
    Small,
    Bed,
    Bag,
    Drop,
    Overview,
    Finance,
    Erp,
    Crm,
    Analytics,
    Check,
    Close,
    ChevronUp,
    ChevronDown,
    Layers,
    Help,
    Bell,
    Export,
    Plus,
    Minus,
    Trash,
    Truck,
    Card,
    Box,
    User,
    Clock,
    Sun,
    Moon,
    Alert,
    Info,
    Store,
    Note,
    Clipboard,
}

impl Icon {
    /// Every icon, for the gallery.
    pub const ALL: [Icon; 41] = [
        Icon::Paw,
        Icon::Search,
        Icon::Cart,
        Icon::ArrowRight,
        Icon::ArrowLeft,
        Icon::Bone,
        Icon::Yarn,
        Icon::Fish,
        Icon::Bird,
        Icon::Small,
        Icon::Bed,
        Icon::Bag,
        Icon::Drop,
        Icon::Overview,
        Icon::Finance,
        Icon::Erp,
        Icon::Crm,
        Icon::Analytics,
        Icon::Check,
        Icon::Close,
        Icon::ChevronUp,
        Icon::ChevronDown,
        Icon::Layers,
        Icon::Help,
        Icon::Bell,
        Icon::Export,
        Icon::Plus,
        Icon::Minus,
        Icon::Trash,
        Icon::Truck,
        Icon::Card,
        Icon::Box,
        Icon::User,
        Icon::Clock,
        Icon::Sun,
        Icon::Moon,
        Icon::Alert,
        Icon::Info,
        Icon::Store,
        Icon::Note,
        Icon::Clipboard,
    ];

    /// The SVG body (paths and circles) on a 24px grid.
    #[must_use]
    pub fn body(self) -> &'static str {
        match self {
            Icon::Paw => {
                r#"<circle cx="5.5" cy="10" r="2"/><circle cx="9.5" cy="5.5" r="2"/><circle cx="14.5" cy="5.5" r="2"/><circle cx="18.5" cy="10" r="2"/><path d="M12 12c-3 0-6 3.5-6 6a2.5 2.5 0 0 0 3.5 2.3c.9-.4 1.6-.6 2.5-.6s1.6.2 2.5.6A2.5 2.5 0 0 0 18 18c0-2.5-3-6-6-6z"/>"#
            }
            Icon::Search => r#"<circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/>"#,
            Icon::Cart => {
                r#"<circle cx="9" cy="20" r="1.5"/><circle cx="18" cy="20" r="1.5"/><path d="M2 3h3l2.7 12.4a1.5 1.5 0 0 0 1.5 1.1h8.6a1.5 1.5 0 0 0 1.5-1.1L21 7H6"/>"#
            }
            Icon::ArrowRight => r#"<path d="M5 12h14M13 6l6 6-6 6"/>"#,
            Icon::ArrowLeft => r#"<path d="M19 12H5M11 6l-6 6 6 6"/>"#,
            Icon::Bone => {
                r#"<path d="M17 10c.7-.7 1.69 0 2.5 0a2.5 2.5 0 1 0 0-5 .5.5 0 0 1-.5-.5 2.5 2.5 0 1 0-5 0c0 .81.7 1.8 0 2.5l-7 7c-.7.7-1.69 0-2.5 0a2.5 2.5 0 0 0 0 5c.28 0 .5.22.5.5a2.5 2.5 0 1 0 5 0c0-.81-.7-1.8 0-2.5z"/>"#
            }
            Icon::Yarn => {
                r#"<path d="M12 4a8 8 0 1 0 0 16a8 8 0 1 0 0-16zM6 8c4 0 9 3 11 9M5 14c4-1 8 0 10 4M9 4.5c1 4 5 8 10 9"/>"#
            }
            Icon::Fish => r#"<path d="M3 12c3-5 9-6 13-3l5-3v12l-5-3c-4 3-10 2-13-3zM8 11h.01"/>"#,
            Icon::Bird => {
                r#"<path d="M16 7h.01M3.4 18H12a8 8 0 0 0 8-8V7a4 4 0 0 0-7.3-2.3L2 20M20 7l2 .5-2 .5M10 18v3M14 17.7V21"/>"#
            }
            Icon::Small => {
                r#"<path d="M12 8a6 6 0 1 0 0 12a6 6 0 1 0 0-12zM8 4a2 2 0 1 0 0 4a2 2 0 1 0 0-4zM16 4a2 2 0 1 0 0 4a2 2 0 1 0 0-4zM10 13h.01M14 13h.01"/>"#
            }
            Icon::Bed => {
                r#"<path d="M3 18v-6a3 3 0 0 1 3-3h12a3 3 0 0 1 3 3v6M3 18h18M6 9V7a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v2"/>"#
            }
            Icon::Bag => r#"<path d="M6 7h12l1 13H5zM9 7a3 3 0 0 1 6 0"/>"#,
            Icon::Drop => r#"<path d="M12 3s6 6.5 6 11a6 6 0 0 1-12 0c0-4.5 6-11 6-11z"/>"#,
            Icon::Overview => r#"<path d="M3 3h7v9H3zM14 3h7v5h-7zM14 12h7v9h-7zM3 16h7v5H3z"/>"#,
            Icon::Finance => {
                r#"<path d="M12 2v20M17 5H9.5a3.5 3.5 0 0 0 0 7h5a3.5 3.5 0 0 1 0 7H6"/>"#
            }
            Icon::Erp => r#"<path d="M21 8l-9-5-9 5v8l9 5 9-5zM3 8l9 5 9-5M12 13v8"/>"#,
            Icon::Crm => {
                r#"<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M9 3a4 4 0 1 0 0 8a4 4 0 1 0 0-8zM22 21v-2a4 4 0 0 0-3-3.9M16 3.1a4 4 0 0 1 0 7.8"/>"#
            }
            Icon::Analytics => r#"<path d="M3 3v18h18M7 15l4-4 3 3 6-6"/>"#,
            Icon::Check => r#"<path d="M20 6 9 17l-5-5"/>"#,
            Icon::Close => r#"<path d="M18 6 6 18M6 6l12 12"/>"#,
            Icon::ChevronUp => r#"<path d="M6 15l6-6 6 6"/>"#,
            Icon::ChevronDown => r#"<path d="m6 9 6 6 6-6"/>"#,
            Icon::Layers => {
                r#"<path d="M12 2 2 7l10 5 10-5-10-5zM2 17l10 5 10-5M2 12l10 5 10-5"/>"#
            }
            Icon::Help => {
                r#"<circle cx="12" cy="12" r="9"/><path d="M9.5 9a2.5 2.5 0 0 1 4.9.8c0 1.7-2.4 2.2-2.4 3.7M12 17h.01"/>"#
            }
            Icon::Bell => {
                r#"<path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9M10.3 21a1.9 1.9 0 0 0 3.4 0"/>"#
            }
            Icon::Export => r#"<path d="M12 3v12M7 8l5-5 5 5M5 21h14"/>"#,
            Icon::Plus => r#"<path d="M12 5v14M5 12h14"/>"#,
            Icon::Minus => r#"<path d="M5 12h14"/>"#,
            Icon::Trash => r#"<path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14"/>"#,
            Icon::Truck => {
                r#"<path d="M3 6h11v10H3zM14 9h4l3 3v4h-7z"/><circle cx="7" cy="18" r="1.8"/><circle cx="17" cy="18" r="1.8"/>"#
            }
            Icon::Card => r#"<path d="M3 6h18v12H3zM3 10h18M7 15h3"/>"#,
            Icon::Box => r#"<path d="M21 8l-9-5-9 5 9 5 9-5zM3 8v8l9 5 9-5V8M12 13v8"/>"#,
            Icon::User => r#"<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>"#,
            Icon::Clock => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#,
            Icon::Sun => {
                r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#
            }
            Icon::Moon => r#"<path d="M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z"/>"#,
            Icon::Alert => r#"<path d="M12 3 2 21h20L12 3zM12 10v5M12 18h.01"/>"#,
            Icon::Info => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7h.01"/>"#,
            Icon::Store => r#"<path d="M3 9l2-5h14l2 5M3 9v11h18V9M3 9h18M9 20v-6h6v6"/>"#,
            Icon::Note => r#"<path d="M5 3h10l4 4v14H5zM15 3v4h4M8 12h8M8 16h5"/>"#,
            Icon::Clipboard => r#"<path d="M9 4h6v3H9zM9 5.5H6v15.5h12V5.5h-3M9 12h6M9 16h4"/>"#,
        }
    }
}

/// An icon at a size. Icons are decoration: the control around them carries the label.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IconProps {
    /// Which icon.
    pub icon: Icon,
    /// Width and height in px.
    pub size: u16,
    /// Stroke width.
    pub stroke: f32,
}

impl Default for IconProps {
    fn default() -> Self {
        Self {
            icon: Icon::Paw,
            size: 20,
            stroke: 1.8,
        }
    }
}

/// `icon(Icon::Cart, 20)`: the common case.
#[must_use]
pub fn svg(icon: Icon, size: u16) -> Markup {
    icon_view(&IconProps {
        icon,
        size,
        stroke: 1.8,
    })
}

/// Renders an icon with `aria-hidden`, drawn in `currentColor`.
#[must_use]
pub fn icon_view(props: &IconProps) -> Markup {
    html! {
        svg.icon aria-hidden="true" width=(props.size) height=(props.size) viewBox="0 0 24 24"
            fill="none" stroke="currentColor" stroke-width=(props.stroke)
            stroke-linecap="round" stroke-linejoin="round" {
            (PreEscaped(props.icon.body()))
        }
    }
}

fn sheet(props: &IconProps) -> Markup {
    html! {
        ul.icon-sheet {
            @for icon in Icon::ALL {
                li {
                    (icon_view(&IconProps { icon, ..*props }))
                    span { (format!("{icon:?}")) }
                }
            }
        }
    }
}

/// The gallery entry: one icon, and the whole set.
#[must_use]
pub fn component() -> Component<IconProps> {
    Component::new("icon", icon_view)
        .group("Base")
        .layout(Layout::Centered)
        .notes(
            "Inline SVG, `aria-hidden`, drawn in `currentColor` so it takes the text colour. \
             Always put a visible label or an `aria-label` on the control that holds it.",
        )
        .usage("svg(Icon::Cart, 20)")
        .example(
            "paw",
            IconProps {
                size: 48,
                ..IconProps::default()
            },
        )
        .example(
            "cart",
            IconProps {
                icon: Icon::Cart,
                size: 32,
                ..IconProps::default()
            },
        )
}

/// Every icon on one sheet.
#[must_use]
pub fn sheet_component() -> Component<IconProps> {
    Component::new("icon_sheet", sheet)
        .group("Base")
        .notes("Every icon in the set, by name.")
        .usage("svg(Icon::Truck, 24)")
        .example(
            "all",
            IconProps {
                size: 24,
                ..IconProps::default()
            },
        )
}
