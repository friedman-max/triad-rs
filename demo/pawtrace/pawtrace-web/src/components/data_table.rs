//! `data_table`: a list of records with sortable columns, a filter and pages. Sorting, filtering
//! and paging are server round trips (`@get`) that patch the table by its id; without script
//! they are ordinary links and a GET form.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use triad_web::gallery::{Component, Layout};
use triad_web::maud::{Markup, html};

use super::icon::{Icon, svg};
use super::pagination::{PaginationProps, fetch_link, pagination};

/// Sort direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum SortDir {
    /// A to Z, small to large.
    #[default]
    Asc,
    /// Z to A, large to small.
    Desc,
}

impl SortDir {
    /// `asc` or `desc`, as in the URL.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            SortDir::Asc => "asc",
            SortDir::Desc => "desc",
        }
    }
}

/// A column.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Column {
    /// Sort key in the URL.
    pub key: String,
    /// Header text.
    pub label: String,
    /// Right-aligned, tabular figures.
    pub numeric: bool,
    /// Has a sort link.
    pub sortable: bool,
}

impl Column {
    /// A text column.
    #[must_use]
    pub fn text(key: &str, label: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            numeric: false,
            sortable: true,
        }
    }

    /// A number column.
    #[must_use]
    pub fn num(key: &str, label: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            numeric: true,
            sortable: true,
        }
    }

    /// The same column without a sort link.
    #[must_use]
    pub fn fixed(mut self) -> Self {
        self.sortable = false;
        self
    }
}

/// A table.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DataTableProps {
    /// Element id; a sort, filter or page response replaces this element.
    pub id: String,
    /// What the table lists (the caption, also the filter's label).
    pub caption: String,
    /// Columns.
    pub columns: Vec<Column>,
    /// Cell text, one row per record, for the gallery. Pages pass markup to [`data_table_with`].
    pub rows: Vec<Vec<String>>,
    /// The table's URL without sort, filter or page (`/admin/customers`).
    pub href: String,
    /// Current sort.
    pub sort: Option<(String, SortDir)>,
    /// Show a filter box, holding this text.
    pub filter: Option<String>,
    /// Current page, from 1.
    pub page: u32,
    /// Number of pages.
    pub pages: u32,
    /// Text when there are no rows.
    pub empty: String,
}

impl DataTableProps {
    /// The table's URL for a sort, keeping the filter (and going back to page 1).
    ///
    /// ```
    /// use pawtrace_web::components::data_table::{DataTableProps, SortDir};
    ///
    /// let table = DataTableProps { href: "/admin/orders?status=Paid".into(), ..DataTableProps::default() };
    /// assert_eq!(table.sort_href("total", SortDir::Desc), "/admin/orders?status=Paid&sort=total&dir=desc");
    /// ```
    #[must_use]
    pub fn sort_href(&self, key: &str, dir: SortDir) -> String {
        let mut q = vec![format!("sort={key}"), format!("dir={}", dir.as_str())];
        if let Some(f) = self.filter.as_deref().filter(|f| !f.is_empty()) {
            q.push(format!("q={}", encode(f)));
        }
        join(&self.href, &q)
    }

    fn page_base(&self) -> String {
        let mut q = Vec::new();
        if let Some((key, dir)) = &self.sort {
            q.push(format!("sort={key}"));
            q.push(format!("dir={}", dir.as_str()));
        }
        if let Some(f) = self.filter.as_deref().filter(|f| !f.is_empty()) {
            q.push(format!("q={}", encode(f)));
        }
        join(&self.href, &q)
    }
}

/// `href` plus more query pairs. `href` may carry its own (a fixed filter such as
/// `?status=Paid`), which sorting and paging keep.
fn join(href: &str, pairs: &[String]) -> String {
    if pairs.is_empty() {
        return href.to_owned();
    }
    let sep = if href.contains('?') { '&' } else { '?' };
    format!("{href}{sep}{}", pairs.join("&"))
}

/// The path of `href` and its own query pairs (decoded), which the filter form sends again.
fn split_href(href: &str) -> (&str, Vec<(String, String)>) {
    match href.split_once('?') {
        Some((path, query)) => (path, serde_urlencoded::from_str(query).unwrap_or_default()),
        None => (href, Vec::new()),
    }
}

/// Percent-encodes a query value.
#[must_use]
pub fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The table with `rows` as markup cells (links, badges).
#[must_use]
pub fn data_table_with(props: &DataTableProps, rows: Vec<Vec<Markup>>) -> Markup {
    let caption_id = format!("{}-caption", props.id);
    html! {
        div.data-table id=(props.id) {
            @if let Some(filter) = &props.filter {
                @let (path, fixed) = split_href(&props.href);
                form.table-toolbar role="search" action=(path) method="get"
                    data-on:submit__prevent="const p = new URLSearchParams(new FormData(el)).toString(); const u = el.getAttribute('action') + (p ? '?' + p : ''); history.pushState(null, '', u); @get(u)" {
                    @for (name, value) in &fixed { input type="hidden" name=(name) value=(value); }
                    label.sr-only for=(format!("{}-q", props.id)) { "Filter " (props.caption.to_lowercase()) }
                    span.input-icon { (svg(Icon::Search, 16)) }
                    input.input.input-search id=(format!("{}-q", props.id)) type="search" name="q" value=(filter) placeholder="Filter";
                    @if let Some((key, dir)) = &props.sort {
                        input type="hidden" name="sort" value=(key);
                        input type="hidden" name="dir" value=(dir.as_str());
                    }
                }
            }
            div.table-scroll {
                table.table aria-labelledby=(caption_id) {
                    caption.table-caption id=(caption_id) { (props.caption) }
                    thead {
                        tr {
                            @for col in &props.columns {
                                @let current = props.sort.as_ref().filter(|(k, _)| *k == col.key).map(|(_, d)| *d);
                                th scope="col" .num[col.numeric]
                                    aria-sort=[current.map(|d| if d == SortDir::Asc { "ascending" } else { "descending" })] {
                                    @if col.sortable {
                                        @let next = if current == Some(SortDir::Asc) { SortDir::Desc } else { SortDir::Asc };
                                        (fetch_link(&props.sort_href(&col.key, next), true, "sort-link", None, false, html! {
                                            (col.label)
                                            span.sort-icon aria-hidden="true" {
                                                @match current {
                                                    Some(SortDir::Asc) => { (svg(Icon::ChevronUp, 14)) }
                                                    Some(SortDir::Desc) => { (svg(Icon::ChevronDown, 14)) }
                                                    None => {}
                                                }
                                            }
                                        }))
                                    } @else {
                                        (col.label)
                                    }
                                }
                            }
                        }
                    }
                    tbody {
                        @if rows.is_empty() {
                            tr { td.table-empty colspan=(props.columns.len()) { (props.empty) } }
                        }
                        @for row in rows {
                            tr {
                                @for (i, cell) in row.into_iter().enumerate() {
                                    @let numeric = props.columns.get(i).is_some_and(|c| c.numeric);
                                    @if i == 0 { th scope="row" .num[numeric] { (cell) } } @else { td.num[numeric] { (cell) } }
                                }
                            }
                        }
                    }
                }
            }
            (pagination(&PaginationProps { page: props.page, pages: props.pages, href: props.page_base(), fetch: true }))
        }
    }
}

/// Renders the table with its text rows.
#[must_use]
pub fn data_table(props: &DataTableProps) -> Markup {
    let rows = props
        .rows
        .iter()
        .map(|r| r.iter().map(|c| html! { (c) }).collect())
        .collect();
    data_table_with(props, rows)
}

fn customers() -> DataTableProps {
    let row = |a: &str, b: &str, c: &str, d: &str| {
        vec![a.to_string(), b.to_string(), c.to_string(), d.to_string()]
    };
    DataTableProps {
        id: "customers".into(),
        caption: "Customers".into(),
        columns: vec![
            Column::text("name", "Name"),
            Column::text("email", "Email").fixed(),
            Column::num("orders", "Orders"),
            Column::num("spent", "Lifetime spend"),
        ],
        rows: vec![
            row("Ana Ruiz", "ana@example.com", "14", "$1,284.50"),
            row("Ben Okafor", "ben@example.com", "9", "$842.00"),
            row("Chloé Martin", "chloe@example.com", "3", "$214.90"),
        ],
        href: "/admin/customers".into(),
        sort: Some(("spent".into(), SortDir::Desc)),
        filter: Some(String::new()),
        page: 1,
        pages: 4,
        empty: "No customers match.".into(),
    }
}

/// The gallery entry.
#[must_use]
pub fn component() -> Component<DataTableProps> {
    Component::new("data_table", data_table)
        .group("Data")
        .layout(Layout::Fullscreen)
        .notes("Header links sort (with `aria-sort`), the search box filters, the pager pages. Each is a GET that returns this element, patched in place by id. The first cell is the row header.")
        .example("customers", customers())
        .example("empty", DataTableProps { rows: vec![], filter: Some("zzz".into()), pages: 1, ..customers() })
}
