//! `theme_toggle`: light, dark or follow the system. Stored in a cookie so the server renders
//! the right theme on the next page; no form and no round trip.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::icon::{Icon, svg};

/// A theme choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ThemeChoice {
    /// Always light.
    Light,
    /// Always dark.
    Dark,
    /// Follow the operating system.
    #[default]
    System,
}

impl ThemeChoice {
    /// The `data-theme` value and cookie value.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
            ThemeChoice::System => "system",
        }
    }

    /// Parses a cookie value; anything else is `System`.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "light" => ThemeChoice::Light,
            "dark" => ThemeChoice::Dark,
            _ => ThemeChoice::System,
        }
    }
}

/// The name of the cookie that holds the choice.
pub const COOKIE: &str = "pt_theme";

/// The toggle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThemeToggleProps {
    /// The current choice.
    pub current: ThemeChoice,
}

/// Renders three toggle buttons. A click sets the cookie and the `data-theme` of the closest
/// `.app` wrapper.
#[must_use]
pub fn theme_toggle(props: &ThemeToggleProps) -> Markup {
    let choices = [
        (ThemeChoice::Light, Icon::Sun, "Light theme"),
        (ThemeChoice::Dark, Icon::Moon, "Dark theme"),
        (ThemeChoice::System, Icon::Overview, "Use the system theme"),
    ];
    html! {
        div.theme-toggle role="group" aria-label="Theme" data-signals=(format!("{{_theme: '{}'}}", props.current.as_str())) {
            @for (choice, icon, label) in choices {
                @let value = choice.as_str();
                button.icon-button type="button" aria-label=(label)
                    aria-pressed=(if choice == props.current { "true" } else { "false" })
                    data-attr:aria-pressed=(format!("$_theme === '{value}'"))
                    data-on:click=(format!(
                        "$_theme = '{value}'; document.cookie = '{COOKIE}={value}; path=/; max-age=31536000; samesite=lax'; \
                         (el.closest('.app') || document.documentElement).dataset.theme = '{value}'"
                    )) { (svg(icon, 16)) }
            }
        }
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<ThemeToggleProps> {
    Component::new("theme_toggle", theme_toggle)
        .group("Navigation")
        .layout(Layout::Centered)
        .notes("Three toggle buttons with `aria-pressed`. The cookie lets the server paint the chosen theme first, so there is no flash.")
        .example("system", ThemeToggleProps { current: ThemeChoice::System })
        .example("dark", ThemeToggleProps { current: ThemeChoice::Dark })
}
