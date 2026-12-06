//! Nav chrome for the dev dashboard: the guide href, and links to the rest of the app.
//! [`crate::shell::explorer_shell`] renders it.
//!
//! A plain triad-rs app mounts the dashboard and nothing else. Pawtrace also has a storefront
//! and a back office, and names them here. A link that was not named is not rendered.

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
    /// The app's name, from its catalog. Empty shows `app`.
    pub app: String,
    /// `true` when the app serves a component gallery at `/_triad/components`. The hash explorer
    /// also asks the server, so this only matters to pages rendered without its script.
    pub components: bool,
}

impl Default for ExplorerChrome {
    fn default() -> Self {
        Self {
            guide_href: GUIDE_PATH.into(),
            surfaces: Vec::new(),
            app: String::new(),
            components: false,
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

/// Styles for the body of an app's walkthrough page (Pawtrace's), under the explorer shell.
/// The shell itself is styled by [`crate::shell::SHELL_CSS`].
pub const BANNER_CSS: &str = "\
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
