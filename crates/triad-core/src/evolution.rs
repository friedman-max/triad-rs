//! Stored-event evolution: compare a committed catalog with the one the code builds now, and
//! rewrite old payloads before they are deserialized.
//!
//! `check --against triad.model.json` and the snapshot test both call
//! [`breaking_event_changes`]. A change is breaking when a previously stored event disappears
//! or its payload gains a required field or changes a field's JSON type. It is safe when the
//! new field is optional (`#[serde(default)]` or `Option`, so it is absent from `required`),
//! or when [`EventDecl::version`](crate::EventDecl::version) moved forward and an upcaster
//! chain reaches that version from the previously released one.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use serde_json::{Map, Value};

use crate::aggregate::Declaration;
use crate::catalog::{AggregateModel, Catalog};
use crate::check::{Violation, ViolationKind};

/// Applies the upcasters declared on `declaration` until `payload` is at the current version
/// of its event. `payload` is the full externally tagged JSON.
///
/// # Errors
/// Returns a message when no chain reaches the declared version, the stored version is newer
/// than the declaration, or an upcaster function returns an error. The runtime then tries to
/// deserialize the original payload, so a compatible change (a new optional field) still loads.
pub fn apply_upcasters(
    declaration: &Declaration,
    event_type: &str,
    schema_version: u32,
    payload: Value,
) -> Result<Value, String> {
    if schema_version == 0 {
        return Err("stored schema version 0 is invalid; versions start at 1".to_owned());
    }
    let mut name = event_type.to_owned();
    let mut version = schema_version;
    let mut payload = payload;
    for _ in 0..32 {
        if let Some(event) = declaration.events.iter().find(|event| event.name == name) {
            if version == event.version {
                return Ok(payload);
            }
            if version > event.version {
                return Err(format!(
                    "stored {name} schema v{version} is newer than declared v{}",
                    event.version
                ));
            }
        }
        let step = declaration.events.iter().find_map(|event| {
            event
                .upcasters
                .iter()
                .find(|step| step.from_name == name && step.from_version == version)
                .map(|step| (event.name, *step))
        });
        let Some((target, step)) = step else {
            return Err(format!("no upcaster from {name} schema v{version}"));
        };
        payload = (step.apply)(payload).map_err(|err| {
            format!(
                "upcast {name} v{version} -> {target} v{}: {err}",
                step.to_version
            )
        })?;
        name = target.to_owned();
        version = step.to_version;
    }
    Err("upcaster chain exceeded 32 steps".to_owned())
}

/// Breaking differences between a previously released catalog and the one the code builds now.
///
/// `previous` is the committed `triad.model.json` (with schemas). Equal catalogs produce an
/// empty list. Schemas are required to see new fields; without them only removed event names
/// are reported.
pub fn breaking_event_changes(previous: &Catalog, current: &Catalog) -> Vec<Violation> {
    let mut violations = Vec::new();
    for previous_aggregate in &previous.aggregates {
        let Some(current_aggregate) = current.aggregate(&previous_aggregate.name) else {
            violations.push(
                Violation::error(
                    ViolationKind::EventBreakingChange,
                    format!(
                        "aggregate `{}` was removed; stored events and state will not load. Keep the aggregate registered",
                        previous_aggregate.name
                    ),
                )
                .aggregate(&previous_aggregate.name),
            );
            continue;
        };
        violations.extend(event_delta(previous_aggregate, current_aggregate));
        violations.extend(state_delta(previous_aggregate, current_aggregate));
    }
    violations
}

fn event_delta(previous: &AggregateModel, current: &AggregateModel) -> Vec<Violation> {
    let mut violations = Vec::new();
    let steps = upcast_edges(current);
    let previous_schema = previous.schemas.as_ref().map(|schemas| &schemas.event);
    let current_schema = current.schemas.as_ref().map(|schemas| &schemas.event);
    for previous_event in &previous.events {
        let Some(current_event) = current
            .events
            .iter()
            .find(|event| event.name == previous_event.name)
        else {
            let landed = reaches_any_current(
                &steps,
                &previous_event.name,
                previous_event.version,
                current,
            );
            if !landed {
                violations.push(
                    Violation::error(
                        ViolationKind::EventBreakingChange,
                        format!(
                            "`{}.{}` was removed or renamed; stored events of that type will not deserialize. \
                             Keep the variant, or add `.version(N).upcast_renamed_from(\"{}\", {}, …)` on the new event",
                            previous.name, previous_event.name, previous_event.name, previous_event.version
                        ),
                    )
                    .aggregate(&previous.name),
                );
            }
            continue;
        };
        if let (Some(before), Some(after)) = (previous_schema, current_schema) {
            let old_paths = required_paths(before, &previous_event.name);
            let new_paths = required_paths(after, &current_event.name);
            let added: Vec<String> = new_paths.difference(&old_paths).cloned().collect();
            let type_changes = changed_types(before, after, &previous_event.name);
            if !added.is_empty() || !type_changes.is_empty() {
                let covered = current_event.version > previous_event.version
                    && reaches_goal(
                        &steps,
                        &previous_event.name,
                        previous_event.version,
                        &current_event.name,
                        current_event.version,
                    )
                    && previous_event.upcast_from.iter().all(|source| {
                        reaches_goal(
                            &steps,
                            &source.name,
                            source.from_version,
                            &current_event.name,
                            current_event.version,
                        )
                    });
                if !covered {
                    let mut detail = Vec::new();
                    if !added.is_empty() {
                        detail.push(format!("adds required field{}", quote_list(&added)));
                    }
                    for (path, from, to) in &type_changes {
                        detail.push(format!("changes `{path}` from {from} to {to}"));
                    }
                    violations.push(
                        Violation::error(
                            ViolationKind::EventBreakingChange,
                            format!(
                                "`{}.{}` {}; stored v{} events will not deserialize. \
                                 Add #[serde(default)] (so the field is not required), or .version({}) with .upcast_from({}, …)",
                                previous.name,
                                previous_event.name,
                                detail.join("; "),
                                previous_event.version,
                                previous_event.version.saturating_add(1),
                                previous_event.version
                            ),
                        )
                        .aggregate(&previous.name),
                    );
                }
            }
        }
        for source in &previous_event.upcast_from {
            let still = current_event
                .upcast_from
                .iter()
                .any(|step| step.name == source.name && step.from_version == source.from_version);
            if !still {
                violations.push(
                    Violation::error(
                        ViolationKind::EventBreakingChange,
                        format!(
                            "`{}.{}` no longer upcasts from `{}` schema v{}; events stored at that version will not deserialize. Keep the `.upcast_from({}, …)` step",
                            current.name,
                            current_event.name,
                            source.name,
                            source.from_version,
                            source.from_version
                        ),
                    )
                    .aggregate(&current.name),
                );
            }
        }
    }
    violations
}

fn state_delta(previous: &AggregateModel, current: &AggregateModel) -> Vec<Violation> {
    let (Some(before), Some(after)) = (
        previous
            .schemas
            .as_ref()
            .and_then(|schemas| schemas.state.as_ref()),
        current
            .schemas
            .as_ref()
            .and_then(|schemas| schemas.state.as_ref()),
    ) else {
        return Vec::new();
    };
    let old_paths = object_required(before, before);
    let new_paths = object_required(after, after);
    let added: Vec<String> = new_paths.difference(&old_paths).cloned().collect();
    let type_changes = changed_property_types(before, before, after, after, "");
    if added.is_empty() && type_changes.is_empty() {
        return Vec::new();
    }
    let mut detail = Vec::new();
    if !added.is_empty() {
        detail.push(format!("adds required field{}", quote_list(&added)));
    }
    for (path, from, to) in &type_changes {
        detail.push(format!("changes `{path}` from {from} to {to}"));
    }
    vec![
        Violation::error(
            ViolationKind::EventBreakingChange,
            format!(
                "`{}` state {}; stored rows will not load. Add #[serde(default)], or migrate the rows and re-snapshot with TRIAD_ACCEPT_BREAKING=1. \
                 This check only runs when `state_schema()` is set",
                previous.name,
                detail.join("; ")
            ),
        )
        .aggregate(&previous.name),
    ]
}

fn quote_list(paths: &[String]) -> String {
    let rendered = paths
        .iter()
        .map(|path| format!("`{path}`"))
        .collect::<Vec<_>>()
        .join(", ");
    if paths.len() == 1 {
        format!(" {rendered}")
    } else {
        format!("s {rendered}")
    }
}

struct Edge {
    from_name: String,
    from_version: u32,
    to_name: String,
    to_version: u32,
}

fn upcast_edges(aggregate: &AggregateModel) -> Vec<Edge> {
    let mut edges = Vec::new();
    for event in &aggregate.events {
        for source in &event.upcast_from {
            edges.push(Edge {
                from_name: source.name.clone(),
                from_version: source.from_version,
                to_name: event.name.clone(),
                to_version: source.to_version,
            });
        }
    }
    edges
}

/// True when a chain from `(start_name, start_version)` reaches `(goal_name, goal_version)`.
fn reaches_goal(
    edges: &[Edge],
    start_name: &str,
    start_version: u32,
    goal_name: &str,
    goal_version: u32,
) -> bool {
    if start_name == goal_name && start_version == goal_version {
        return true;
    }
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from([(start_name.to_owned(), start_version)]);
    while let Some((name, version)) = queue.pop_front() {
        if !seen.insert((name.clone(), version)) {
            continue;
        }
        for edge in edges {
            if edge.from_name == name && edge.from_version == version {
                if edge.to_name == goal_name && edge.to_version == goal_version {
                    return true;
                }
                queue.push_back((edge.to_name.clone(), edge.to_version));
            }
        }
    }
    false
}

/// True when the chain lands on any event still in the aggregate, at that event's version.
fn reaches_any_current(
    edges: &[Edge],
    name: &str,
    version: u32,
    aggregate: &AggregateModel,
) -> bool {
    aggregate
        .events
        .iter()
        .any(|event| reaches_goal(edges, name, version, &event.name, event.version))
}

fn required_paths(schema: &Value, variant: &str) -> BTreeSet<String> {
    let Some(payload) = variant_payload(schema, variant) else {
        return BTreeSet::new();
    };
    object_required(schema, payload)
}

fn object_required(root: &Value, schema: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    collect_required(root, schema, "", &mut out, 0);
    out
}

fn variant_payload<'a>(schema: &'a Value, variant: &str) -> Option<&'a Value> {
    let mut candidates = vec![schema];
    for key in ["oneOf", "anyOf"] {
        if let Some(entries) = schema.get(key).and_then(Value::as_array) {
            candidates.extend(entries);
        }
    }
    for entry in candidates {
        if let Some(payload) = entry.get("properties").and_then(|props| props.get(variant)) {
            return Some(payload);
        }
    }
    None
}

fn resolve<'a>(root: &'a Value, schema: &'a Value, depth: u32) -> &'a Value {
    if depth > 16 {
        return schema;
    }
    let Some(reference) = schema.get("$ref").and_then(Value::as_str) else {
        return schema;
    };
    match pointer(root, reference) {
        Some(target) => resolve(root, target, depth + 1),
        None => schema,
    }
}

fn pointer<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    let path = reference.strip_prefix("#/")?;
    let mut current = root;
    for segment in path.split('/') {
        let segment = segment.replace("~1", "/").replace("~0", "~");
        current = current.get(segment)?;
    }
    Some(current)
}

fn collect_required(
    root: &Value,
    schema: &Value,
    prefix: &str,
    out: &mut BTreeSet<String>,
    depth: u32,
) {
    if depth > 32 {
        return;
    }
    let schema = resolve(root, schema, 0);
    if let Some(entries) = schema.get("allOf").and_then(Value::as_array) {
        for entry in entries {
            collect_required(root, entry, prefix, out, depth + 1);
        }
    }
    let required: BTreeSet<String> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        for (name, child) in properties {
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            if required.contains(name) {
                out.insert(path.clone());
            }
            collect_required(root, child, &path, out, depth + 1);
        }
    }
    if let Some(items) = schema.get("items") {
        let path = if prefix.is_empty() {
            "[]".to_owned()
        } else {
            format!("{prefix}[]")
        };
        collect_required(root, items, &path, out, depth + 1);
    }
}

fn changed_types(before: &Value, after: &Value, variant: &str) -> Vec<(String, String, String)> {
    let (Some(old_payload), Some(new_payload)) = (
        variant_payload(before, variant),
        variant_payload(after, variant),
    ) else {
        return Vec::new();
    };
    changed_property_types(before, old_payload, after, new_payload, "")
}

fn changed_property_types(
    old_root: &Value,
    old_schema: &Value,
    new_root: &Value,
    new_schema: &Value,
    prefix: &str,
) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    walk_types(
        old_root, old_schema, new_root, new_schema, prefix, &mut out, 0,
    );
    out
}

fn walk_types(
    old_root: &Value,
    old_schema: &Value,
    new_root: &Value,
    new_schema: &Value,
    prefix: &str,
    out: &mut Vec<(String, String, String)>,
    depth: u32,
) {
    if depth > 32 {
        return;
    }
    let old_schema = resolve(old_root, old_schema, 0);
    let new_schema = resolve(new_root, new_schema, 0);
    let old_props = old_schema.get("properties").and_then(Value::as_object);
    let new_props = new_schema.get("properties").and_then(Value::as_object);
    let (Some(old_props), Some(new_props)) = (old_props, new_props) else {
        return;
    };
    for (name, new_child) in new_props {
        let Some(old_child) = old_props.get(name) else {
            continue;
        };
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        let old_type = json_type(old_root, old_child);
        let new_type = json_type(new_root, new_child);
        if let (Some(old_type), Some(new_type)) = (old_type, new_type) {
            if old_type != new_type {
                out.push((path.clone(), old_type, new_type));
            }
        }
        walk_types(
            old_root,
            old_child,
            new_root,
            new_child,
            &path,
            out,
            depth + 1,
        );
    }
}

fn json_type(root: &Value, schema: &Value) -> Option<String> {
    let schema = resolve(root, schema, 0);
    let type_name = schema.get("type").and_then(Value::as_str)?;
    let format = schema.get("format").and_then(Value::as_str).unwrap_or("");
    Some(if format.is_empty() {
        type_name.to_owned()
    } else {
        format!("{type_name}:{format}")
    })
}

/// A short structural diff of two JSON documents, for snapshot failures.
///
/// Arrays of objects are matched by `name` or by a single required property (the shape of an
/// externally tagged enum branch), so a new field shows up as one line rather than a rewrite
/// of the whole document. Output is capped.
pub fn structural_diff(before: &Value, after: &Value) -> String {
    let mut lines = Vec::new();
    diff_value(before, after, "", &mut lines);
    if lines.is_empty() {
        return "JSON values differ but no structural line was produced".to_owned();
    }
    const CAP: usize = 80;
    if lines.len() > CAP {
        let extra = lines.len() - CAP;
        lines.truncate(CAP);
        lines.push(format!("… {extra} more"));
    }
    lines.join("\n")
}

fn diff_value(before: &Value, after: &Value, path: &str, lines: &mut Vec<String>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(left), Value::Object(right)) => diff_object(left, right, path, lines),
        (Value::Array(left), Value::Array(right)) => diff_array(left, right, path, lines),
        _ => lines.push(format!("{path}: {} -> {}", compact(before), compact(after))),
    }
}

fn diff_object(
    left: &Map<String, Value>,
    right: &Map<String, Value>,
    path: &str,
    lines: &mut Vec<String>,
) {
    let mut keys: BTreeSet<&String> = left.keys().collect();
    keys.extend(right.keys());
    for key in keys {
        let child = join(path, key);
        match (left.get(key), right.get(key)) {
            (Some(before), Some(after)) => diff_value(before, after, &child, lines),
            (None, Some(value)) => lines.push(format!("{child}: + {}", compact(value))),
            (Some(value), None) => lines.push(format!("{child}: - {}", compact(value))),
            (None, None) => {}
        }
    }
}

fn diff_array(left: &[Value], right: &[Value], path: &str, lines: &mut Vec<String>) {
    if left.iter().all(|value| value.as_str().is_some())
        && right.iter().all(|value| value.as_str().is_some())
    {
        let before: BTreeSet<&str> = left.iter().filter_map(Value::as_str).collect();
        let after: BTreeSet<&str> = right.iter().filter_map(Value::as_str).collect();
        for name in after.difference(&before) {
            lines.push(format!("{path}: + {name}"));
        }
        for name in before.difference(&after) {
            lines.push(format!("{path}: - {name}"));
        }
        return;
    }
    if let Some(pairs) = match_objects(left, right) {
        for (key, before, after) in pairs {
            let child = format!("{path}[{key}]");
            match (before, after) {
                (Some(before), Some(after)) => diff_value(before, after, &child, lines),
                (None, Some(value)) => lines.push(format!("{child}: + {}", compact(value))),
                (Some(value), None) => lines.push(format!("{child}: - {}", compact(value))),
                (None, None) => {}
            }
        }
        return;
    }
    let shared = left.len().min(right.len());
    for index in 0..shared {
        diff_value(
            &left[index],
            &right[index],
            &format!("{path}[{index}]"),
            lines,
        );
    }
    if right.len() > left.len() {
        lines.push(format!("{path}: + {} element(s)", right.len() - left.len()));
    } else if left.len() > right.len() {
        lines.push(format!("{path}: - {} element(s)", left.len() - right.len()));
    }
}

type Matched<'a> = (String, Option<&'a Value>, Option<&'a Value>);

fn match_objects<'a>(left: &'a [Value], right: &'a [Value]) -> Option<Vec<Matched<'a>>> {
    if left.is_empty() && right.is_empty() {
        return Some(Vec::new());
    }
    let mut keys_left = BTreeMap::new();
    for value in left {
        keys_left.insert(object_key(value)?, value);
    }
    let mut keys_right = BTreeMap::new();
    for value in right {
        keys_right.insert(object_key(value)?, value);
    }
    let mut keys: BTreeSet<String> = keys_left.keys().cloned().collect();
    keys.extend(keys_right.keys().cloned());
    Some(
        keys.into_iter()
            .map(|key| {
                let before = keys_left.get(&key).copied();
                let after = keys_right.get(&key).copied();
                (key, before, after)
            })
            .collect(),
    )
}

fn object_key(value: &Value) -> Option<String> {
    let object = value.as_object()?;
    if let Some(name) = object.get("name").and_then(Value::as_str) {
        return Some(name.to_owned());
    }
    let required = object.get("required")?.as_array()?;
    if required.len() == 1 {
        let name = required[0].as_str()?;
        if object
            .get("properties")
            .and_then(Value::as_object)
            .is_some_and(|props| props.contains_key(name))
        {
            return Some(name.to_owned());
        }
    }
    None
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn compact(value: &Value) -> String {
    let text = value.to_string();
    if text.len() > 120 {
        format!("{}…", &text[..117])
    } else {
        text
    }
}

/// Compares `committed` (the file on disk) with the catalog the code builds now.
///
/// When they differ, the panic message is a structural diff plus any breaking event changes.
/// `TRIAD_UPDATE=1` rewrites the file, except in `CI`, and except when the diff is a breaking
/// event change (set `TRIAD_ACCEPT_BREAKING=1` as well after an out-of-band data migration).
///
/// # Panics
/// When the file is out of date, or when `TRIAD_UPDATE` is set in CI.
pub fn assert_model_snapshot(catalog: &Catalog, path: &Path, regenerate: &str) {
    let mut actual = serde_json::to_string_pretty(&catalog.without_locations())
        .unwrap_or_else(|err| panic!("serialize catalog: {err}"));
    actual.push('\n');
    let committed = std::fs::read_to_string(path).unwrap_or_default();
    if committed == actual {
        return;
    }
    let breaking = breaking_messages(&committed, &actual);
    let diff = match (
        serde_json::from_str::<Value>(&committed),
        serde_json::from_str::<Value>(&actual),
    ) {
        (Ok(before), Ok(after)) => structural_diff(&before, &after),
        _ => "committed file is not JSON; the new catalog is printed by the regenerate command"
            .to_owned(),
    };
    let breaking_text = if breaking.is_empty() {
        String::new()
    } else {
        format!("\nbreaking changes:\n{}\n", breaking.join("\n"))
    };
    let update = std::env::var_os("TRIAD_UPDATE").is_some();
    if update {
        assert!(
            std::env::var_os("CI").is_none(),
            "TRIAD_UPDATE rewrites the snapshot and must not be set in CI"
        );
        let accept = std::env::var_os("TRIAD_ACCEPT_BREAKING").is_some();
        assert!(
            breaking.is_empty() || accept,
            "{} has breaking stored-event changes, so it was not rewritten.\n{breaking_text}\n{diff}\n\
             Add #[serde(default)], or bump EventDecl::version and register .upcast_from. \
             After an out-of-band data migration, re-run with TRIAD_ACCEPT_BREAKING=1.",
            path.display()
        );
        std::fs::write(path, &actual)
            .unwrap_or_else(|err| panic!("write {}: {err}", path.display()));
        return;
    }
    panic!(
        "{} is out of date.\n{diff}\n{breaking_text}\nRegenerate: {regenerate}\n\
         (or TRIAD_UPDATE=1 cargo test -p <crate> --test snapshot)",
        path.display()
    );
}

fn breaking_messages(committed: &str, actual: &str) -> Vec<String> {
    let (Ok(previous), Ok(current)) = (
        serde_json::from_str::<Catalog>(committed),
        serde_json::from_str::<Catalog>(actual),
    ) else {
        return Vec::new();
    };
    breaking_event_changes(&previous, &current)
        .into_iter()
        .map(|violation| violation.message)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aggregate::{EventDecl, Persistence};
    use crate::catalog::{DeclaredCoverage, EventModel, RustTypes, Schemas, UpcastSource};
    use serde_json::json;

    fn source(name: &str, from_version: u32, to_version: u32) -> UpcastSource {
        UpcastSource {
            name: name.to_owned(),
            from_version,
            to_version,
        }
    }

    fn event(name: &str, version: u32, upcast_from: Vec<UpcastSource>) -> EventModel {
        EventModel {
            name: name.to_owned(),
            doc: String::new(),
            version,
            upcast_from,
        }
    }

    type FieldSpec = (&'static str, &'static str, bool);

    fn schema(variants: &[(&str, &[FieldSpec])]) -> Value {
        let branches: Vec<Value> = variants
            .iter()
            .map(|(name, fields)| {
                let mut properties = Map::new();
                let mut required = Vec::new();
                for (field, type_name, is_required) in *fields {
                    properties.insert((*field).to_owned(), json!({ "type": type_name }));
                    if *is_required {
                        required.push(json!(field));
                    }
                }
                json!({
                    "type": "object",
                    "properties": {
                        *name: { "type": "object", "properties": properties, "required": required }
                    },
                    "required": [*name]
                })
            })
            .collect();
        json!({ "oneOf": branches })
    }

    fn catalog(events: Vec<EventModel>, event_schema: Value, state: Option<Value>) -> Catalog {
        Catalog {
            catalog_version: 1,
            generator: String::new(),
            language: "rust".into(),
            app: "demo".into(),
            model_hash: String::new(),
            aggregates: vec![AggregateModel {
                name: "Subscription".into(),
                doc: String::new(),
                persistence: Persistence::EventSourced,
                registered_at: String::new(),
                rust_types: RustTypes::default(),
                schemas: Some(Schemas {
                    id: json!({}),
                    state,
                    command: json!({}),
                    event: event_schema,
                    error: json!({}),
                }),
                commands: vec![],
                events,
                errors: vec![],
                invariants: vec![],
                scenarios: vec![],
                build_error: None,
            }],
            resources: vec![],
            coverage: DeclaredCoverage::default(),
            registration_errors: vec![],
            projections: vec![],
            queries: vec![],
            processes: vec![],
        }
    }

    #[test]
    fn a_new_required_field_is_breaking_until_the_version_and_upcaster_exist() {
        let before = catalog(
            vec![event("TrialStarted", 1, vec![])],
            schema(&[("TrialStarted", &[("plan", "string", true)])]),
            None,
        );
        let after = catalog(
            vec![event("TrialStarted", 1, vec![])],
            schema(&[(
                "TrialStarted",
                &[("plan", "string", true), ("discount_pct", "integer", true)],
            )]),
            None,
        );
        let messages = breaking_event_changes(&before, &after);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(
            messages[0].message.contains("discount_pct"),
            "{}",
            messages[0].message
        );
        assert!(messages[0].message.contains(".upcast_from(1"));

        let covered = catalog(
            vec![event("TrialStarted", 2, vec![source("TrialStarted", 1, 2)])],
            schema(&[(
                "TrialStarted",
                &[("plan", "string", true), ("discount_pct", "integer", true)],
            )]),
            None,
        );
        assert!(breaking_event_changes(&before, &covered).is_empty());
    }

    #[test]
    fn an_optional_new_field_is_not_breaking() {
        let before = catalog(
            vec![event("TrialStarted", 1, vec![])],
            schema(&[("TrialStarted", &[("plan", "string", true)])]),
            None,
        );
        let after = catalog(
            vec![event("TrialStarted", 1, vec![])],
            schema(&[(
                "TrialStarted",
                &[("plan", "string", true), ("discount_pct", "integer", false)],
            )]),
            None,
        );
        assert!(breaking_event_changes(&before, &after).is_empty());
    }

    #[test]
    fn a_rename_without_an_upcaster_is_breaking() {
        let before = catalog(
            vec![event("Activated", 1, vec![])],
            schema(&[("Activated", &[])]),
            None,
        );
        let renamed = catalog(
            vec![event("PaidPeriodStarted", 1, vec![])],
            schema(&[("PaidPeriodStarted", &[])]),
            None,
        );
        let messages = breaking_event_changes(&before, &renamed);
        assert!(
            messages.iter().any(|v| v.message.contains("Activated")),
            "{messages:?}"
        );
        let covered = catalog(
            vec![event(
                "PaidPeriodStarted",
                2,
                vec![source("Activated", 1, 2)],
            )],
            schema(&[("PaidPeriodStarted", &[])]),
            None,
        );
        assert!(breaking_event_changes(&before, &covered).is_empty());
    }

    #[test]
    fn a_nested_ref_required_field_is_reported_with_its_path() {
        let plan = json!({
            "type": "object",
            "properties": { "name": { "type": "string" } },
            "required": ["name"]
        });
        let plan_with_discount = json!({
            "type": "object",
            "properties": {
                "name": { "type": "string" },
                "discount_pct": { "type": "integer" }
            },
            "required": ["name", "discount_pct"]
        });
        let before_schema = json!({
            "$defs": { "Plan": plan },
            "oneOf": [{
                "type": "object",
                "properties": { "TrialStarted": { "type": "object", "properties": { "plan": { "$ref": "#/$defs/Plan" } }, "required": ["plan"] } },
                "required": ["TrialStarted"]
            }]
        });
        let after_schema = json!({
            "$defs": { "Plan": plan_with_discount },
            "oneOf": [{
                "type": "object",
                "properties": { "TrialStarted": { "type": "object", "properties": { "plan": { "$ref": "#/$defs/Plan" } }, "required": ["plan"] } },
                "required": ["TrialStarted"]
            }]
        });
        let before = catalog(vec![event("TrialStarted", 1, vec![])], before_schema, None);
        let after = catalog(
            vec![event("TrialStarted", 1, vec![])],
            after_schema.clone(),
            None,
        );
        let messages = breaking_event_changes(&before, &after);
        assert!(
            messages[0].message.contains("plan.discount_pct"),
            "{}",
            messages[0].message
        );
        let diff = structural_diff(
            &serde_json::to_value(&before).unwrap(),
            &serde_json::to_value(&after).unwrap(),
        );
        assert!(
            diff.contains("+ discount_pct") || diff.contains("discount_pct"),
            "{diff}"
        );
        assert!(
            diff.len() < 4_000,
            "diff should stay short, got {} bytes",
            diff.len()
        );
    }

    #[test]
    fn dropping_a_historical_upcaster_is_breaking() {
        let before = catalog(
            vec![event("TrialStarted", 2, vec![source("TrialStarted", 1, 2)])],
            schema(&[("TrialStarted", &[("plan", "string", true)])]),
            None,
        );
        let after = catalog(
            vec![event("TrialStarted", 3, vec![source("TrialStarted", 2, 3)])],
            schema(&[("TrialStarted", &[("plan", "string", true)])]),
            None,
        );
        let messages = breaking_event_changes(&before, &after);
        assert!(
            messages.iter().any(|v| v.message.contains("schema v1")),
            "{messages:?}"
        );
    }

    #[test]
    fn apply_upcasters_rewrites_then_stops_at_the_declared_version() {
        fn add_discount(mut value: Value) -> Result<Value, String> {
            let object = value
                .get_mut("TrialStarted")
                .and_then(Value::as_object_mut)
                .ok_or("expected TrialStarted")?;
            object.entry("discount_pct").or_insert(json!(0));
            Ok(value)
        }
        let declaration = Declaration::new().event(
            EventDecl::new("TrialStarted")
                .version(2)
                .upcast_from(1, add_discount),
        );
        let upgraded = apply_upcasters(
            &declaration,
            "TrialStarted",
            1,
            json!({"TrialStarted": {"plan": "pro"}}),
        )
        .unwrap();
        assert_eq!(upgraded["TrialStarted"]["discount_pct"], 0);
        let current = apply_upcasters(
            &declaration,
            "TrialStarted",
            2,
            json!({"TrialStarted": {"plan": "pro", "discount_pct": 5}}),
        )
        .unwrap();
        assert_eq!(current["TrialStarted"]["discount_pct"], 5);
    }

    #[test]
    fn a_state_schema_required_field_is_flagged_when_the_aggregate_opts_in() {
        let before = catalog(
            vec![event("Defined", 1, vec![])],
            schema(&[("Defined", &[])]),
            Some(json!({
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"]
            })),
        );
        let after = catalog(
            vec![event("Defined", 1, vec![])],
            schema(&[("Defined", &[])]),
            Some(json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "discount_pct": { "type": "integer" }
                },
                "required": ["name", "discount_pct"]
            })),
        );
        let messages = breaking_event_changes(&before, &after);
        assert!(
            messages
                .iter()
                .any(|v| v.message.contains("state") && v.message.contains("discount_pct")),
            "{messages:?}"
        );
    }
}
