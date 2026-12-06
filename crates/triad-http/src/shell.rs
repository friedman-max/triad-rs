//! The explorer's header and breadcrumbs: one Maud component for every `/_triad` page.
//!
//! The hash explorer (`/_triad`), the server-rendered pages (`/_triad/x/...`) and an app's own
//! walkthrough (Pawtrace's `/_triad/tour`) all render [`explorer_shell`], so the top bar and the
//! `Explorer / ...` trail look and behave the same everywhere. The hash explorer fills the trail
//! in again from `dashboard.js` as you move between views; the markup and classes are the same.
//!
//! The styles are [`SHELL_CSS`], scoped under `.xchrome` so a page's own stylesheet (Pawtrace's,
//! or the `/_triad/x` sheet) neither restyles the bar nor is restyled by it.

use maud::{Markup, PreEscaped, html};

use crate::chrome::{ExplorerChrome, is_app_path};

/// One breadcrumb after `Explorer`: a label, and where it links. The last one is the current page.
pub type Crumb<'a> = (&'a str, Option<&'a str>);

/// Which set of links the tabs use. The markup is the same; only the targets differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tabs {
    /// The hash explorer at `/_triad` (`/_triad#streams`). Used by `/_triad` and app walkthroughs.
    Explorer,
    /// The server-rendered pages (`/_triad/x/streams`), which work without the explorer's script.
    Pages,
}

/// `(id, label, hash explorer href, server page href)`. The guide's href comes from the chrome.
const TABS: &[(&str, &str, &str, &str)] = &[
    ("guide", "Guide", "", ""),
    ("model", "Model", "/_triad#model", "/_triad#model"),
    ("queries", "Queries", "/_triad#queries", "/_triad/x/queries"),
    (
        "projections",
        "Projections",
        "/_triad#projections",
        "/_triad/x/projections",
    ),
    ("streams", "Streams", "/_triad#streams", "/_triad/x/streams"),
    ("events", "Events", "/_triad#events", "/_triad/x/events"),
    ("log", "Log", "/_triad#log", "/_triad/x/log"),
    ("trace", "Trace", "/_triad#trace", "/_triad/x/trace"),
    (
        "components",
        "Components",
        "/_triad#components",
        "/_triad#components",
    ),
];

const LOGO: &str = r#"<svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true"><path d="M8.2 5.6 4.7 11.6M9.8 5.6l3.5 6M6 13.6h6" stroke="currentColor" stroke-width="1.2" opacity=".5"></path><circle cx="9" cy="3.6" r="2.2" fill="var(--fc)"></circle><circle cx="3.6" cy="13.6" r="2.1" fill="none" stroke="currentColor" stroke-width="1.4"></circle><circle cx="14.4" cy="13.6" r="2.1" fill="none" stroke="currentColor" stroke-width="1.4"></circle></svg>"#;

const SEARCH: &str = r#"<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.6" fill="none" stroke="currentColor" stroke-width="1.5"></circle><path d="m10.5 10.5 3 3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"></path></svg>"#;

/// The explorer's top bar and its breadcrumb trail.
///
/// `active` is the tab to mark as the current page (`"guide"`, `"streams"`, ... or `""`).
/// `crumbs` follow the `Explorer` link; pass `&[]` when a script fills the trail in.
#[must_use]
pub fn explorer_shell(
    active: &str,
    tabs: Tabs,
    chrome: &ExplorerChrome,
    crumbs: &[Crumb<'_>],
) -> Markup {
    let guide = chrome.guide_href.as_str();
    let app = if chrome.app.is_empty() {
        "app"
    } else {
        chrome.app.as_str()
    };
    let surfaces: Vec<_> = chrome
        .surfaces
        .iter()
        .filter(|link| is_app_path(&link.href))
        .collect();
    html! {
        div class="xchrome" {
            header class="top" {
                a class="wm" href=(guide) { (PreEscaped(LOGO)) "triad" }
                span class="appn" id="title" title="App mounted at /_triad" { (app) }
                nav class="xtabs" aria-label="Explorer" {
                    @for (id, label, hash, page) in TABS {
                        @let href = match (*id, tabs) {
                            ("guide", _) => guide,
                            (_, Tabs::Explorer) => *hash,
                            (_, Tabs::Pages) => *page,
                        };
                        @let components = *id == "components";
                        a class="xtab" data-tab=(id) href=(href)
                            id=[components.then_some("components-tab")]
                            hidden[components && !chrome.components]
                            aria-current=[(*id == active).then_some("page")] { (label) }
                    }
                }
                @if !surfaces.is_empty() {
                    nav class="surfaces" aria-label="App" {
                        @for link in &surfaces { a href=(link.href) { (link.label) } }
                    }
                }
                form class="find" id="find" role="search" method="get" action="/_triad/x/find" {
                    (PreEscaped(SEARCH))
                    input id="find-input" name="q"
                        aria-label="Find a stream id, event id, log position or correlation id"
                        placeholder="stream id, event id, #position, correlation";
                    span class="kbd" { "Enter" }
                }
                span class="dev" title="Mounted on a developer machine only; no authentication" {
                    i {} "dev only" span class="wide-only" { "\u{a0}· unauthenticated" }
                }
            }
            nav class="crumbs" aria-label="Breadcrumb" id="crumbs" {
                a class="lk" href=(guide) { "Explorer" }
                @for (i, (label, href)) in crumbs.iter().enumerate() {
                    span class="sep" aria-hidden="true" { "/" }
                    @if i + 1 == crumbs.len() {
                        span class="cur" aria-current="page" { (label) }
                    } @else if let Some(href) = href {
                        a class="lk" href=(href) { (label) }
                    } @else {
                        span { (label) }
                    }
                }
            }
        }
    }
}

/// The light theme's custom properties, without a selector. [`SHELL_CSS`] uses it twice.
macro_rules! light_tokens {
    () => {
        "--bg:#F5F6F8;--sf:#FFFFFF;--sf2:#F0F2F5;--hv:#EBEEF2;--ln:#E0E4E9;--ln2:#C9D0D8;--tx:#10151B;\
--tx2:#475260;--tx3:#5F6976;--ev:#0A746B;--evb:rgba(10,116,107,.08);--cm:#955400;--cmb:rgba(149,84,0,.08);\
--pj:#6145C6;--pjb:rgba(97,69,198,.08);--er:#C02E28;--erb:rgba(192,46,40,.07);--fc:#1D63D6;\
--fcb:rgba(29,99,214,.08);--jk:#28579E;--js:#2F6A14;color-scheme:light"
    };
}

/// The dark theme's custom properties, without a selector. [`SHELL_CSS`] uses it twice.
macro_rules! dark_tokens {
    () => {
        "--bg:#0B0E12;--sf:#11151A;--sf2:#161B21;--hv:#1A2028;--ln:#222932;--ln2:#323B46;--tx:#E7EBF0;\
--tx2:#A9B3BE;--tx3:#808B97;--ev:#46C3B5;--evb:rgba(70,195,181,.12);--cm:#E3A54A;--cmb:rgba(227,165,74,.12);\
--pj:#AE98F4;--pjb:rgba(174,152,244,.13);--er:#F26F67;--erb:rgba(242,111,103,.12);--fc:#62AAFF;\
--fcb:rgba(98,170,255,.12);--jk:#93B8EA;--js:#B4D98C;color-scheme:dark"
    };
}

/// Styles for [`explorer_shell`]. Five hues, one meaning each, the same in both themes: event
/// teal, command amber, projection violet, error red, focus blue. Everything else is neutral.
/// The hash explorer reads the same custom properties for the rest of its page.
///
/// The theme follows the page's `data-theme`, the attribute Pawtrace's theme cookie sets on an
/// ancestor, the way its own `tokens.css` does. `light` and `dark` win over the system setting
/// (the attribute selectors are more specific than the media query's `.xchrome`). `system`, or no
/// attribute at all (`/_triad`, `/_triad/x`), follows `prefers-color-scheme`.
pub const SHELL_CSS: &str = concat!(
    ".xchrome{--mono:'Geist Mono',ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;\
font:13px/1.45 Geist,system-ui,-apple-system,'Segoe UI',sans-serif;background:var(--bg);color:var(--tx);\
-webkit-font-smoothing:antialiased;font-variant-numeric:tabular-nums;flex:none;",
    light_tokens!(),
    "}@media (prefers-color-scheme:dark){.xchrome{",
    dark_tokens!(),
    "}}[data-theme=light] .xchrome,.xchrome[data-theme=light]{",
    light_tokens!(),
    "}[data-theme=dark] .xchrome,.xchrome[data-theme=dark]{",
    dark_tokens!(),
    "}",
    "\
.xchrome *{box-sizing:border-box}.xchrome a{color:inherit;text-decoration:none}\
.xchrome button,.xchrome select{font:inherit;color:inherit}\
.xchrome :focus-visible{outline:2px solid var(--fc);outline-offset:1px;border-radius:3px}\
.xchrome ::selection{background:var(--fcb)}.xchrome [hidden]{display:none!important}\
.xchrome .lk{text-decoration:underline;text-decoration-color:var(--ln2);text-underline-offset:3px;cursor:pointer}\
.xchrome .lk:hover{color:var(--fc);text-decoration-color:currentColor}\
.xchrome .top{display:flex;flex-wrap:wrap;align-items:center;gap:6px 14px;margin:0;padding:0 16px;min-height:46px;\
background:var(--sf);border:0;border-bottom:1px solid var(--ln)}\
.xchrome .wm{display:flex;align-items:center;gap:7px;font:600 14px var(--mono);letter-spacing:-.02em}\
.xchrome .wm svg{display:inline;flex:none}\
.xchrome .appn{font:12px var(--mono);color:var(--tx2);padding:1px 7px;border:1px solid var(--ln);border-radius:4px}\
.xchrome .xtabs{display:flex;align-self:stretch;flex-wrap:wrap}\
.xchrome .xtab{display:flex;align-items:center;padding:0 10px;color:var(--tx2);border-bottom:2px solid transparent;\
margin-bottom:-1px;min-height:46px}\
.xchrome .xtab:hover{color:var(--tx)}\
.xchrome .xtab[aria-current=page]{color:var(--tx);border-color:var(--fc);font-weight:600}\
.xchrome .surfaces{display:flex;flex-wrap:wrap;gap:6px;align-items:center}\
.xchrome .surfaces a{font-size:12px;color:var(--tx2);border:1px solid var(--ln);border-radius:999px;padding:2px 8px}\
.xchrome .surfaces a:hover{color:var(--tx);border-color:var(--ln2)}\
.xchrome .find{flex:1 1 220px;max-width:420px;margin:0 0 0 auto;display:flex;align-items:center;gap:8px;height:30px;\
padding:0 8px 0 10px;background:var(--bg);border:1px solid var(--ln2);border-radius:6px;color:var(--tx3)}\
.xchrome .find:focus-within{border-color:var(--fc)}\
.xchrome .find svg{display:inline;flex:none}\
.xchrome .find input{flex:1;min-width:0;margin:0;padding:0;border:0;border-radius:0;background:none;outline:0;\
color:var(--tx);font:12px var(--mono)}\
.xchrome .find input::placeholder{color:var(--tx3)}\
.xchrome .kbd{font:10.5px var(--mono);color:var(--tx3);border:1px solid var(--ln);border-radius:3px;padding:0 5px}\
.xchrome .dev{font:11px var(--mono);color:var(--tx3);display:flex;align-items:center;gap:6px;white-space:nowrap}\
.xchrome .dev i{width:6px;height:6px;border-radius:50%;border:1.5px solid var(--tx3)}\
.xchrome .crumbs{display:flex;flex-wrap:wrap;align-items:center;gap:6px;margin:0;padding:0 16px;min-height:34px;\
border-bottom:1px solid var(--ln);color:var(--tx3);font-size:12px}\
.xchrome .crumbs .sep{color:var(--ln2)}.xchrome .crumbs .cur{color:var(--tx)}\
.xchrome .crumbs .url{margin-left:auto;font:11px var(--mono)}\
@media (max-width:1180px){.xchrome .xtab{padding:0 7px}.xchrome .wide-only{display:none!important}}"
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::DashboardLink;

    fn chrome() -> ExplorerChrome {
        ExplorerChrome {
            guide_href: "/_triad/tour".into(),
            surfaces: vec![
                DashboardLink::new("/", "A & B"),
                DashboardLink::new("javascript:alert(1)", "Run"),
            ],
            app: "shop".into(),
            components: false,
        }
    }

    #[test]
    fn the_trail_starts_at_the_explorer_and_ends_on_the_current_page() {
        let html = explorer_shell(
            "guide",
            Tabs::Explorer,
            &chrome(),
            &[("Tour", Some("/_triad/tour")), ("Add to cart", None)],
        )
        .into_string();
        assert!(html.contains(r#"<nav class="crumbs" aria-label="Breadcrumb" id="crumbs"><a class="lk" href="/_triad/tour">Explorer</a>"#), "{html}");
        assert!(html.contains(r#"<a class="lk" href="/_triad/tour">Tour</a>"#));
        assert!(html.contains(r#"<span class="cur" aria-current="page">Add to cart</span>"#));
    }

    #[test]
    fn tabs_point_at_the_explorer_or_the_pages() {
        let explorer = explorer_shell("streams", Tabs::Explorer, &chrome(), &[]).into_string();
        assert!(
            explorer.contains(r#"data-tab="streams" href="/_triad#streams" aria-current="page""#),
            "{explorer}"
        );
        assert!(explorer.contains(r#"data-tab="guide" href="/_triad/tour""#));
        let pages = explorer_shell("streams", Tabs::Pages, &chrome(), &[]).into_string();
        assert!(pages.contains(r#"data-tab="streams" href="/_triad/x/streams""#));
        assert_eq!(
            explorer.replace("/_triad#", "/_triad/x/"),
            pages.replace("/_triad#", "/_triad/x/"),
            "the same markup either way"
        );
    }

    #[test]
    fn surfaces_are_escaped_and_same_origin() {
        let html = explorer_shell("", Tabs::Explorer, &chrome(), &[]).into_string();
        assert!(
            html.contains(
                r#"<nav class="surfaces" aria-label="App"><a href="/">A &amp; B</a></nav>"#
            ),
            "{html}"
        );
        assert!(!html.contains("javascript:"));
        assert!(html.contains(">shop<"));
    }

    #[test]
    fn the_components_tab_shows_only_when_the_app_serves_a_gallery() {
        let hidden = explorer_shell("", Tabs::Explorer, &chrome(), &[]).into_string();
        assert!(hidden.contains(r#"id="components-tab" hidden"#), "{hidden}");
        let shown = explorer_shell(
            "",
            Tabs::Explorer,
            &ExplorerChrome {
                components: true,
                ..chrome()
            },
            &[],
        )
        .into_string();
        assert!(!shown.contains(r#"id="components-tab" hidden"#));
    }

    #[test]
    fn an_explicit_theme_wins_over_the_system_setting() {
        let system = concat!(
            "@media (prefers-color-scheme:dark){.xchrome{",
            dark_tokens!(),
            "}}"
        );
        let light = concat!(
            "[data-theme=light] .xchrome,.xchrome[data-theme=light]{",
            light_tokens!(),
            "}"
        );
        let dark = concat!(
            "[data-theme=dark] .xchrome,.xchrome[data-theme=dark]{",
            dark_tokens!(),
            "}"
        );
        let at = |rule: &str| {
            SHELL_CSS
                .find(rule)
                .unwrap_or_else(|| panic!("{rule} in {SHELL_CSS}"))
        };
        // `[data-theme=..] .xchrome` outranks the media query's bare `.xchrome`, and comes after
        // it too, so a Light choice stays light on a dark OS and a Dark choice stays dark on a
        // light one. The attribute may sit on an ancestor (Pawtrace's `div.app`) or on the bar.
        assert!(at(light) > at(system) && at(dark) > at(system));
        assert!(SHELL_CSS.starts_with(".xchrome{--mono:"));
        assert!(SHELL_CSS[..at(system)].contains(light_tokens!()));
        // `system` and no attribute at all (`/_triad`, `/_triad/x`) follow the media query.
        assert!(!SHELL_CSS.contains("data-theme=system"), "{SHELL_CSS}");
        assert!(!SHELL_CSS.contains(r#"data-theme="system""#), "{SHELL_CSS}");
        assert_eq!(SHELL_CSS.matches("prefers-color-scheme").count(), 1);
        assert_eq!(SHELL_CSS.matches("data-theme").count(), 4);
    }

    #[test]
    fn a_plain_app_has_no_app_links() {
        let html = explorer_shell("", Tabs::Pages, &ExplorerChrome::default(), &[]).into_string();
        assert!(!html.contains(r#"aria-label="App""#));
        assert!(html.contains(">app<"));
    }
}
