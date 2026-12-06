//! `cargo triad new <name>`: write a standalone project from the embedded templates.

use std::fs;
use std::path::{Path, PathBuf};

/// Git source used when `cargo triad new --git` is given without a URL override.
pub const DEFAULT_GIT: &str = "https://github.com/justhamade/triad-rs";

/// Dependency key (and `use` name) → crates.io package name.
///
/// The packages are published as `triad-rs-*` because `triad-core` and `triad-cli` on
/// crates.io belong to an unrelated project. Generated projects still depend on them as
/// `triad-core` / `triad-cli` (`use triad_core::…`), via `package = "triad-rs-core"`.
pub const FRAMEWORK_PACKAGES: &[(&str, &str)] = &[
    ("triad-core", "triad-rs-core"),
    ("triad-cli", "triad-rs-cli"),
    ("triad-runtime", "triad-rs-runtime"),
    ("triad-http", "triad-rs-http"),
    ("triad-store-postgres", "triad-rs-store-postgres"),
    ("triad-web", "triad-rs-web"),
];

/// Optional parts of a new project (`cargo triad new --with http,postgres,web`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features {
    /// `src/bin/server.rs`: the HTTP service with the dev dashboard (in-memory store).
    pub http: bool,
    /// The server also uses Postgres when `DATABASE_URL` is set. Implies `http`.
    pub postgres: bool,
    /// `src/bin/web/`: a server-rendered UI with live pages (triad-rs-web).
    pub web: bool,
}

impl Features {
    /// Parses a comma-separated `--with` value.
    ///
    /// # Errors
    /// An unknown feature name.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut features = Self::default();
        for part in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match part {
                "http" => features.http = true,
                "web" => features.web = true,
                "postgres" => {
                    features.http = true;
                    features.postgres = true;
                }
                other => {
                    return Err(format!(
                        "unknown `--with {other}`; choose from `http`, `postgres` and `web`"
                    ));
                }
            }
        }
        Ok(features)
    }
}

fn crates_io_package(alias: &str) -> &str {
    FRAMEWORK_PACKAGES
        .iter()
        .find_map(|(a, p)| (*a == alias).then_some(*p))
        .unwrap_or(alias)
}

/// Where the generated project gets `triad-core` and `triad-cli` from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A git dependency, optionally pinned (`branch`, `tag` or `rev`).
    Git {
        /// Repository URL.
        url: String,
        /// `(key, value)` such as `("branch", "main")`.
        pin: Option<(String, String)>,
    },
    /// Local checkout of triad-rs (used by tests and CI; hidden flag).
    Path(PathBuf),
    /// A crates.io version requirement.
    Version(String),
}

/// Escapes a value for a TOML basic string (backslashes and quotes; control characters are
/// rejected earlier, in `run`).
fn toml_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

impl Source {
    fn dependency(&self, name: &str) -> String {
        let package = crates_io_package(name);
        match self {
            Self::Git { url, pin } => {
                let url = toml_escape(url);
                match pin {
                    Some((k, v)) => format!(
                        "{name} = {{ package = \"{package}\", git = \"{url}\", {k} = \"{}\" }}",
                        toml_escape(v)
                    ),
                    None => {
                        format!("{name} = {{ package = \"{package}\", git = \"{url}\" }}")
                    }
                }
            }
            Self::Path(root) => format!(
                "{name} = {{ package = \"{package}\", path = \"{}\" }}",
                toml_escape(&root.join("crates").join(name).display().to_string())
            ),
            Self::Version(v) => format!(
                "{name} = {{ package = \"{package}\", version = \"{}\" }}",
                toml_escape(v)
            ),
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Git { url, pin } => match pin {
                Some((k, v)) => format!("git {url} ({k} {v})"),
                None => format!("git {url}"),
            },
            Self::Path(root) => format!("path {}", root.display()),
            Self::Version(v) => format!("crates.io {v}"),
        }
    }
}

/// Skills copied into `.claude/skills/` of every new project (kept in sync with
/// `plugin/skills` by `scripts/sync-cargo-triad-templates.sh` and a test).
pub const SKILLS: &[(&str, &str)] = &[
    (
        "triad-aggregate",
        include_str!("../templates/skills/triad-aggregate/SKILL.md"),
    ),
    (
        "triad-cli",
        include_str!("../templates/skills/triad-cli/SKILL.md"),
    ),
    (
        "triad-discovery",
        include_str!("../templates/skills/triad-discovery/SKILL.md"),
    ),
    (
        "triad-infra",
        include_str!("../templates/skills/triad-infra/SKILL.md"),
    ),
    (
        "triad-migration",
        include_str!("../templates/skills/triad-migration/SKILL.md"),
    ),
    (
        "triad-scenarios",
        include_str!("../templates/skills/triad-scenarios/SKILL.md"),
    ),
    (
        "triad-testing-sim",
        include_str!("../templates/skills/triad-testing-sim/SKILL.md"),
    ),
    (
        "triad-web",
        include_str!("../templates/skills/triad-web/SKILL.md"),
    ),
    (
        "using-triad",
        include_str!("../templates/skills/using-triad/SKILL.md"),
    ),
];

/// `--with web`: the web binary, organised by feature.
const WEB_FILES: &[(&str, &str)] = &[
    (
        "src/bin/web/main.rs",
        include_str!("../templates/src/bin/web/main.rs.tmpl"),
    ),
    (
        "src/bin/web/app.css",
        include_str!("../templates/src/bin/web/app.css.tmpl"),
    ),
    (
        "src/bin/web/features/mod.rs",
        include_str!("../templates/src/bin/web/features/mod.rs.tmpl"),
    ),
    (
        "src/bin/web/features/tasks/mod.rs",
        include_str!("../templates/src/bin/web/features/tasks/mod.rs.tmpl"),
    ),
    (
        "src/bin/web/features/tasks/views.rs",
        include_str!("../templates/src/bin/web/features/tasks/views.rs.tmpl"),
    ),
];

const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", include_str!("../templates/Cargo.toml.tmpl")),
    ("src/lib.rs", include_str!("../templates/src/lib.rs.tmpl")),
    (
        "src/bin/triad.rs",
        include_str!("../templates/src/bin/triad.rs.tmpl"),
    ),
    (
        "tests/spec.rs",
        include_str!("../templates/tests/spec.rs.tmpl"),
    ),
    ("AGENTS.md", include_str!("../templates/AGENTS.md.tmpl")),
    ("CLAUDE.md", include_str!("../templates/CLAUDE.md.tmpl")),
    ("README.md", include_str!("../templates/README.md.tmpl")),
    (".gitignore", include_str!("../templates/gitignore.tmpl")),
    ("deny.toml", include_str!("../templates/deny.toml")),
    ("SECURITY.md", include_str!("../templates/SECURITY.md")),
    (
        ".github/dependabot.yml",
        include_str!("../templates/github/dependabot.yml"),
    ),
    (
        ".github/workflows/check.yml",
        include_str!("../templates/github/workflows/check.yml"),
    ),
    (
        ".github/workflows/supply-chain.yml",
        include_str!("../templates/github/workflows/supply-chain.yml"),
    ),
];

/// Names that would shadow crates the project depends on, or std crates.
const RESERVED: &[&str] = &[
    "triad",
    "triad-core",
    "triad-cli",
    "triad-rs-core",
    "triad-rs-cli",
    "triad-rs-runtime",
    "triad-rs-http",
    "triad-rs-store-postgres",
    "triad-rs-web",
    "std",
    "core",
    "alloc",
    "test",
    "serde",
    "serde_json",
    "schemars",
    "thiserror",
];

/// Rust keywords (strict, reserved and 2024-edition), which cannot be crate names.
const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Validates a package name for `cargo triad new`.
///
/// # Errors
/// Returns a message when the name is empty, too long, not `[a-z][a-z0-9_-]*`, or reserved.
pub fn validate_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let first = chars.next().ok_or("the project name is empty")?;
    if !first.is_ascii_lowercase() {
        return Err(format!(
            "`{name}`: a project name starts with a lowercase letter (a-z)"
        ));
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-' || *c == '_'))
    {
        return Err(format!(
            "`{name}`: `{bad}` is not allowed; use lowercase letters, digits, `-` and `_`"
        ));
    }
    if name.len() > 64 {
        return Err(format!("`{name}`: at most 64 characters"));
    }
    // The crate is referred to by its identifier (`-` becomes `_`), so compare that form too.
    let ident = name.replace('-', "_");
    if RESERVED
        .iter()
        .any(|r| *r == name || r.replace('-', "_") == ident)
    {
        return Err(format!(
            "`{name}` is reserved (it would clash with a dependency); pick another name"
        ));
    }
    if KEYWORDS.contains(&ident.as_str()) {
        return Err(format!(
            "`{name}` is a Rust keyword and cannot be a crate name; pick another name"
        ));
    }
    Ok(())
}

/// Replaces the `{{placeholders}}` of a template.
#[must_use]
pub fn render(template: &str, name: &str, deps: &str) -> String {
    template
        .replace("{{name}}", name)
        .replace("{{ident}}", &name.replace('-', "_"))
        .replace("{{deps}}", deps)
}

/// Writes the project into `dir` (which must not exist).
///
/// # Errors
/// Filesystem errors, or `dir` already exists.
pub fn write_project(
    dir: &Path,
    name: &str,
    source: &Source,
    features: Features,
) -> Result<Vec<PathBuf>, String> {
    if dir.exists() {
        return Err(format!(
            "`{}` already exists; choose another name or remove it",
            dir.display()
        ));
    }
    let mut deps = format!(
        "{}\n{}",
        source.dependency("triad-core"),
        source.dependency("triad-cli")
    );
    if features.http || features.web {
        // Only the binaries in `src/bin/` use these; the domain in `src/lib.rs` stays synchronous.
        for line in [
            source.dependency("triad-runtime"),
            source.dependency("triad-http"),
            "axum = { version = \"0.8\", default-features = false, features = [\"json\", \"tokio\", \"http1\", \"query\"] }".to_owned(),
            "tokio = { version = \"1\", features = [\"macros\", \"rt-multi-thread\", \"net\"] }".to_owned(),
        ] {
            deps.push('\n');
            deps.push_str(&line);
        }
    }
    if features.web {
        // `html!` expands to `extern crate maud`, so the crate that writes templates lists it.
        for line in [
            source.dependency("triad-web"),
            "maud = \"0.27\"".to_owned(),
            "uuid = { version = \"1\", features = [\"v7\"] }".to_owned(),
        ] {
            deps.push('\n');
            deps.push_str(&line);
        }
    }
    if features.postgres {
        deps.push('\n');
        deps.push_str(&source.dependency("triad-store-postgres"));
    }
    // `unknown-git = "deny"` would reject the dependency `new --git` just wrote.
    let git_allow = match source {
        Source::Git { url, .. } => format!("\"{}\"", toml_escape(url)),
        Source::Path(_) | Source::Version(_) => String::new(),
    };
    let mut written = Vec::new();
    let mut put = |relative: String, content: String| -> Result<(), String> {
        let path = dir.join(&relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(&path, content).map_err(|e| format!("{}: {e}", path.display()))?;
        written.push(PathBuf::from(relative));
        Ok(())
    };
    for (relative, template) in FILES {
        put(
            (*relative).to_owned(),
            render(template, name, &deps).replace("{{git_allow}}", &git_allow),
        )?;
    }
    if features.http {
        let server = if features.postgres {
            include_str!("../templates/src/bin/server-postgres.rs.tmpl")
        } else {
            include_str!("../templates/src/bin/server.rs.tmpl")
        };
        put("src/bin/server.rs".to_owned(), render(server, name, &deps))?;
    }
    if features.web {
        for (relative, template) in WEB_FILES {
            put((*relative).to_owned(), render(template, name, &deps))?;
        }
    }
    for (skill, body) in SKILLS {
        put(
            format!(".claude/skills/{skill}/SKILL.md"),
            (*body).to_owned(),
        )?;
    }
    Ok(written)
}

/// Usage text for `cargo triad new --help`.
pub const NEW_HELP: &str = "\
cargo triad new: create a standalone triad-rs project

USAGE
  cargo triad new <name> [--with http[,postgres][,web]] [source options]

NAME is a lowercase Rust package name (letters, digits, `-` or `_`, starting with a letter).
It is created as ./<name>; an existing directory is never overwritten.

  --with http                add src/bin/server.rs: the HTTP routes, /openapi.json and the dev
                             dashboard at /_triad over an in-memory store (`cargo run --bin server`)
  --with postgres            the same server, on Postgres when DATABASE_URL is set (implies http)
  --with web                 add src/bin/web/: a server-rendered UI where forms are commands and
                             pages update live (`cargo run --bin web`, then http://127.0.0.1:3000)

Source options: where the new project gets the framework crates (`triad-rs-core` as `triad-core`, `triad-rs-cli` as `triad-cli`):
  (default)                  crates.io, pinned to this cargo-triad's version (`=X.Y.Z`)
  --version VERSION          crates.io requirement; a bare `X.Y.Z` is pinned as `=X.Y.Z`
  --git URL                  git dependency (default URL: https://github.com/justhamade/triad-rs)
  --branch B | --tag T | --rev SHA
                             pin that git dependency
";

/// Turns a `--version` value into a Cargo requirement. A bare `X.Y.Z` is pinned exactly
/// (`=X.Y.Z`); anything that already looks like a requirement (`^0.1`, `=0.1.0`) is kept.
fn version_requirement(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("`--version` needs a cargo version requirement, for example 0.1.0".into());
    }
    let bare = raw.split('.').count() == 3
        && raw
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
    if bare {
        return Ok(format!("={raw}"));
    }
    let allowed = raw.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                '.' | '-' | '_' | '+' | '*' | '^' | '~' | '=' | '>' | '<' | ','
            )
    });
    if allowed {
        Ok(raw.to_owned())
    } else {
        Err(format!(
            "`--version {raw}` is not a cargo version requirement"
        ))
    }
}

/// `cargo triad new <name> [options]`.
///
/// # Errors
/// Usage errors and filesystem errors, as a message for the user.
pub fn run(args: &[String]) -> Result<u8, String> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{NEW_HELP}");
        return Ok(0);
    }
    let mut name: Option<String> = None;
    let mut git: Option<String> = None;
    let mut pins: Vec<(String, String)> = Vec::new();
    let mut path: Option<PathBuf> = None;
    let mut version: Option<String> = None;
    let mut features = Features::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |flag: &str| -> Result<String, String> {
            let v = iter
                .next()
                .cloned()
                .ok_or_else(|| format!("`{flag}` needs a value"))?;
            if v.chars().any(char::is_control) {
                return Err(format!("`{flag}`: control characters are not allowed"));
            }
            Ok(v)
        };
        match arg.as_str() {
            "--git" => git = Some(value("--git")?),
            "--branch" | "--tag" | "--rev" => {
                pins.push((arg.trim_start_matches('-').to_owned(), value(arg)?));
            }
            "--version" => version = Some(value("--version")?),
            "--with" => {
                let parsed = Features::parse(&value("--with")?)?;
                features.http |= parsed.http;
                features.postgres |= parsed.postgres;
                features.web |= parsed.web;
            }
            "--path-to-triad" => path = Some(PathBuf::from(value("--path-to-triad")?)),
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            other if name.is_none() => name = Some(other.to_owned()),
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    if pins.len() > 1 {
        return Err("give at most one of `--branch`, `--tag` and `--rev`".into());
    }
    let name = name.ok_or("usage: cargo triad new <name> [--git URL [--branch B]]")?;
    validate_name(&name)?;
    // An explicit flag beats the hidden TRIAD_RS_PATH variable; flags that contradict each
    // other are an error rather than silently ignored.
    if path.is_some() && (git.is_some() || !pins.is_empty() || version.is_some()) {
        return Err(
            "`--path-to-triad` cannot be combined with `--git`, `--branch`, `--tag`, `--rev` or `--version`"
                .into(),
        );
    }
    if version.is_some() && (git.is_some() || !pins.is_empty()) {
        return Err(
            "`--version` cannot be combined with `--git`, `--branch`, `--tag` or `--rev`".into(),
        );
    }
    if path.is_none() && git.is_none() && pins.is_empty() && version.is_none() {
        path = std::env::var_os("TRIAD_RS_PATH").map(PathBuf::from);
    }
    let source = if let Some(root) = path {
        let root = root
            .canonicalize()
            .map_err(|e| format!("--path-to-triad {}: {e}", root.display()))?;
        if !root.join("crates/triad-core/Cargo.toml").exists() {
            return Err(format!(
                "{} is not a triad-rs checkout (crates/triad-core is missing)",
                root.display()
            ));
        }
        Source::Path(root)
    } else if let Some(requested) = version {
        Source::Version(version_requirement(&requested)?)
    } else if git.is_some() || !pins.is_empty() {
        Source::Git {
            url: git.unwrap_or_else(|| DEFAULT_GIT.to_owned()),
            pin: pins.pop(),
        }
    } else {
        Source::Version(format!("={}", env!("CARGO_PKG_VERSION")))
    };
    let dir = PathBuf::from(&name);
    refuse_inside_workspace(&dir)?;
    let written = write_project(&dir, &name, &source, features)?;
    println!(
        "Created `{name}` in ./{name} ({} files; triad-core and triad-cli from {}).",
        written.len(),
        source.describe()
    );
    println!("\nNext:\n  cd {name}\n  cargo triad check\n  cargo triad describe");
    if features.http {
        println!("  cargo run --bin server   # then open http://127.0.0.1:3000/_triad");
    }
    if features.web {
        println!("  cargo run --bin web      # then open http://127.0.0.1:3000/tasks/new");
        println!("  cargo test               # includes the form check");
    }
    Ok(0)
}

/// The generated project is a standalone package. Inside a Cargo workspace Cargo would treat it
/// as a would-be member and refuse to build it, so refuse up front with a clear message.
fn refuse_inside_workspace(dir: &Path) -> Result<(), String> {
    let absolute = std::env::current_dir()
        .map_err(|e| format!("cannot read the current dir: {e}"))?
        .join(dir);
    for ancestor in absolute.ancestors().skip(1) {
        let manifest = ancestor.join("Cargo.toml");
        let is_workspace = fs::read_to_string(&manifest).is_ok_and(|text| {
            text.lines()
                .any(|l| l.trim_start().starts_with("[workspace"))
        });
        if is_workspace {
            return Err(format!(
                "{} is inside the Cargo workspace at {}, so the new project could not be built \
                 on its own. Run `cargo triad new` in a directory outside it",
                absolute.display(),
                manifest.display()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_validated() {
        assert!(validate_name("my-app").is_ok());
        assert!(validate_name("shop_2").is_ok());
        for bad in [
            "",
            "My-App",
            "2fast",
            "my app",
            "triad-core",
            "triad_core",
            "triad_cli",
            "triad-rs-core",
            "triad_rs_core",
            "serde_json",
            "test",
            "a/b",
            "self",
            "fn",
            "async",
            "crate",
        ] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
        assert!(validate_name(&"a".repeat(65)).is_err());
    }

    #[test]
    fn placeholders_are_replaced() {
        let out = render("{{name}} {{ident}}\n{{deps}}", "my-app", "x = 1");
        assert_eq!(out, "my-app my_app\nx = 1");
    }

    #[test]
    fn dependency_lines_follow_the_source() {
        let git = Source::Git {
            url: "https://example.com/r".into(),
            pin: Some(("rev".into(), "abc".into())),
        };
        assert_eq!(
            git.dependency("triad-core"),
            r#"triad-core = { package = "triad-rs-core", git = "https://example.com/r", rev = "abc" }"#
        );
        assert_eq!(
            Source::Version("0.1".into()).dependency("triad-cli"),
            r#"triad-cli = { package = "triad-rs-cli", version = "0.1" }"#
        );
        assert!(
            Source::Path(PathBuf::from("/x"))
                .dependency("triad-core")
                .contains(r#"package = "triad-rs-core", path = "/x/crates/triad-core""#)
        );
        assert_eq!(version_requirement("0.1.0").unwrap(), "=0.1.0");
        assert_eq!(version_requirement("^0.1").unwrap(), "^0.1");
        assert!(version_requirement("not a version").is_err());
    }

    #[test]
    fn a_git_source_is_listed_in_the_generated_deny_policy() {
        let root = std::env::temp_dir().join(format!("triad-deny-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let git_dir = root.join("git-app");
        write_project(
            &git_dir,
            "git-app",
            &Source::Git {
                url: "https://example.com/triad-rs".into(),
                pin: None,
            },
            Features::default(),
        )
        .unwrap();
        let git_policy = std::fs::read_to_string(git_dir.join("deny.toml")).unwrap();
        assert!(
            git_policy.contains("allow-git = [\"https://example.com/triad-rs\"]"),
            "{git_policy}"
        );
        assert!(
            !git_policy.contains("{{git_allow}}"),
            "placeholder left in deny.toml: {git_policy}"
        );

        let version_dir = root.join("ver-app");
        write_project(
            &version_dir,
            "ver-app",
            &Source::Version("=0.2.0".into()),
            Features::default(),
        )
        .unwrap();
        let version_policy = std::fs::read_to_string(version_dir.join("deny.toml")).unwrap();
        assert!(
            version_policy.contains("allow-git = []"),
            "{version_policy}"
        );
        // `--locked` is a global flag. `cargo deny check --locked` exits 2.
        assert!(version_policy.contains("cargo deny --locked check"));
        assert!(!version_policy.contains("cargo deny check --locked"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
