//! Nav chrome for the dev dashboard: the guide href, and links to the rest of the app.
//!
//! A plain triad-rs app mounts the dashboard and nothing else. Pawtrace also has a storefront
//! and a back office, and names them here. A link that was not named is not rendered.

use crate::code::escape_html;

/// One link from the explorer to another surface of the same app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashboardLink {
    /// A same-origin path, such as `/` or `/admin`.
    pub href: String,
    /// What the nav calls it.
    pub label: String,
}

impl DashboardLink {
    /// A link to `href` labelled `label`.
    #[must_use]
    pub fn new(href: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            href: href.into(),
            label: label.into(),
        }
    }
}

/// What the explorer nav points at, for this process's mounted dashboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplorerChrome {
    /// Where the Guide entry goes. `/_triad/x/guide` unless the app named a walkthrough.
    pub guide_href: String,
    /// Storefront, back office, and anything else the app asked to show.
    pub surfaces: Vec<DashboardLink>,
}

impl Default for ExplorerChrome {
    fn default() -> Self {
        Self {
            guide_href: GUIDE_PATH.into(),
            surfaces: Vec::new(),
        }
    }
}

/// The server-rendered walkthrough, when the app did not name its own.
pub const GUIDE_PATH: &str = "/_triad/x/guide";

tokio::task_local! {
    static CHROME: ExplorerChrome;
}

/// The chrome for this request, or the default (guide only, no app links).
#[must_use]
pub fn current() -> ExplorerChrome {
    CHROME.try_with(Clone::clone).unwrap_or_default()
}

/// Runs `fut` with `chrome` visible to [`current`].
pub async fn scope<Fut>(chrome: ExplorerChrome, fut: Fut) -> Fut::Output
where
    Fut: std::future::Future,
{
    CHROME.scope(chrome, fut).await
}

/// `true` for a same-origin path (`/`, `/admin`), not a scheme or a protocol-relative URL.
#[must_use]
pub fn is_app_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains(['#', '?', ' ', '"', '\'', '<', '>', '\\'])
        && path.chars().all(|c| c.is_ascii() && !c.is_control())
}

/// The app links, as a nav, or nothing when the app named none.
#[must_use]
pub fn surfaces_markup(links: &[DashboardLink]) -> String {
    if links.is_empty() {
        return String::new();
    }
    let mut out = String::from(r#"<nav class="surfaces" aria-label="App">"#);
    let mut any = false;
    for link in links {
        if !is_app_path(&link.href) {
            continue;
        }
        any = true;
        out.push_str("<a href=\"");
        out.push_str(&escape_html(&link.href));
        out.push_str("\">");
        out.push_str(&escape_html(&link.label));
        out.push_str("</a>");
    }
    if !any {
        return String::new();
    }
    out.push_str("</nav>");
    out
}

/// Styles for the explorer bar when it sits on an app page (Pawtrace's walkthrough).
/// The `/_triad/x` pages style the same markup with their own sheet.
pub const BANNER_CSS: &str = "\
.xshell{display:flex;flex-wrap:wrap;align-items:center;gap:.35rem 1rem;padding:.75rem 1.25rem;\
border-bottom:1px solid var(--line,#d2d2d7);background:var(--bg,#fff);color:var(--ink,#1d1d1f);\
font:14px/1.45 system-ui,sans-serif;flex:none}\
.xshell .brand{font-size:1rem;margin:0;font-weight:600}\
.xshell a{color:inherit;text-decoration:none}\
.xshell nav[aria-label=Explorer]{display:flex;flex-wrap:wrap}\
.xshell nav[aria-label=Explorer] a{padding:.25rem .5rem;color:var(--ink-3,#6e6e73);\
border-bottom:2px solid transparent}\
.xshell nav[aria-label=Explorer] a.on{color:var(--ink,#1d1d1f);border-bottom-color:var(--accent,#0a66c2);\
font-weight:600}\
.xshell nav[aria-label=App]{display:flex;flex-wrap:wrap;gap:.35rem}\
.xshell nav[aria-label=App] a{border:1px solid var(--line,#d2d2d7);border-radius:999px;\
padding:.15rem .6rem;font-size:.85rem}\
.xshell form{display:flex;gap:.4rem;align-items:center}\
.xshell input{font:12.5px/1.4 ui-monospace,monospace;border:1px solid var(--line,#d2d2d7);\
border-radius:6px;padding:.3rem .45rem;background:var(--surface,#fff);color:inherit;min-width:12rem}\
.xshell button{background:var(--accent,#0a66c2);color:var(--accent-ink,#fff);border:0;border-radius:6px;\
padding:.35rem .7rem;cursor:pointer}\
.xshell .warn{color:var(--bad,#cf222e);font-size:.8rem;margin-left:auto}\
.xmain{flex:1;padding:1.25rem 1.5rem 3rem}\
.walkthrough{display:grid;gap:.75rem;margin:0 0 1.5rem}\
.walkthrough ol{list-style:decimal;padding-left:1.25rem;display:grid;gap:.85rem}\
.walkthrough li h3{font-size:1rem;margin:0}\
.walkthrough p{margin:.15rem 0}\
.tour-flow{margin:.25rem 0;--flow-box:var(--surface,#f4f4f5);--flow-line:var(--line,#a1a1aa);\
--flow-ink:var(--ink,#18181b);--flow-muted:var(--ink-3,#52525b);--flow-accent:var(--accent,#2563eb);\
--flow-on:var(--accent-soft,#dbeafe)}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_paths_are_same_origin() {
        assert!(is_app_path("/"));
        assert!(is_app_path("/admin"));
        assert!(is_app_path("/_triad/tour"));
        assert!(!is_app_path("//evil.example"));
        assert!(!is_app_path("https://evil.example"));
        assert!(!is_app_path("/admin?x=1"));
        assert!(!is_app_path("/admin#x"));
        assert!(!is_app_path("javascript:alert(1)"));
    }

    #[test]
    fn no_surfaces_render_nothing() {
        assert_eq!(surfaces_markup(&[]), "");
    }

    #[test]
    fn surfaces_are_escaped() {
        let html = surfaces_markup(&[DashboardLink::new("/admin", "A & B")]);
        assert!(html.contains("aria-label=\"App\""));
        assert!(html.contains("A &amp; B"));
        assert!(html.contains("href=\"/admin\""));
    }

    #[test]
    fn a_script_href_is_not_rendered() {
        let html = surfaces_markup(&[
            DashboardLink::new("javascript:alert(1)", "Run"),
            DashboardLink::new("/admin", "Back office"),
        ]);
        assert!(!html.contains("javascript:"));
        assert!(html.contains("href=\"/admin\""));
    }

    /// The hash redirect is client-side. Run the function from `dashboard.js`, not a copy.
    #[test]
    fn old_guide_and_tour_hashes_redirect() {
        let js = include_str!("dashboard.js");
        let start = js
            .find("// begin:walkthrough-target")
            .expect("start marker");
        let end = js.find("// end:walkthrough-target").expect("end marker");
        let function = &js[start..end];
        let program = format!(
            "{function}\nconst cases = [\n\
             ['', '/_triad/x/guide', '/_triad/x/guide#guide'],\n\
             ['#guide', '/_triad/x/guide', '/_triad/x/guide#guide'],\n\
             ['#tour', '/_triad/x/guide', '/_triad/x/guide#tour'],\n\
             ['#tour/add-to-cart', '/_triad/tour', '/_triad/tour#tour'],\n\
             ['#model', '/_triad/x/guide', null],\n\
             ['#trace=7', '/_triad/tour', null],\n\
             ['#streams/Account', '/_triad/x/guide', null],\n\
             ];\n\
             for (const [hash, href, want] of cases) {{\n\
               const got = walkthroughTarget(hash, href);\n\
               if (got !== want) {{ console.error(JSON.stringify({{hash, got, want}})); process.exit(1); }}\n\
             }}\n"
        );
        let output = std::process::Command::new("node")
            .arg("-e")
            .arg(&program)
            .output()
            .expect("node runs the walkthrough redirect");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
