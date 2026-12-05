//! The model catalog: a serializable description of the whole application, produced by
//! executing the registry. This is the single artifact agents, docs and codegen consume.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::aggregate::Persistence;
use crate::projection::ProjectionModel;
use crate::query::QueryModel;

/// Version of the catalog JSON format. Bump on breaking changes.
pub const CATALOG_VERSION: u32 = 1;

/// The whole application model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    /// Catalog format version.
    pub catalog_version: u32,
    /// Producer, e.g. `triad-rs 0.1.0`.
    pub generator: String,
    /// Implementation language of the producer (`"rust"`; TriadJS would say `"typescript"`).
    #[serde(default)]
    pub language: String,
    /// Application name.
    pub app: String,
    /// Stable hash of the static model (aggregates and resources) of the **whole application**,
    /// not of results; source locations and Rust type paths are excluded. A slice keeps the
    /// hash of the full model it was cut from. Changing the algorithm bumps `catalog_version`.
    pub model_hash: String,
    /// Aggregates.
    pub aggregates: Vec<AggregateModel>,
    /// Infra resources (reserved; filled from M1).
    #[serde(default)]
    pub resources: Vec<Value>,
    /// Declared coverage computed statically from scenarios. Measured results come from `check`.
    #[serde(default)]
    pub coverage: DeclaredCoverage,
    /// Problems found while building the registry (duplicate aggregate names, …). Empty is omitted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registration_errors: Vec<String>,
    /// Declared projections. Empty is omitted so a catalog with none keeps its model hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projections: Vec<ProjectionModel>,
    /// Declared queries. Empty is omitted so a catalog with none keeps its model hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queries: Vec<QueryModel>,
    /// Process blocks. Empty is omitted so a catalog with none keeps its model hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub processes: Vec<crate::blocks::ProcessModel>,
}

/// One aggregate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AggregateModel {
    /// Aggregate name.
    pub name: String,
    /// Explanation.
    pub doc: String,
    /// Persistence strategy chosen at registration.
    pub persistence: Persistence,
    /// `file:line` of the registration call.
    pub registered_at: String,
    /// Rust type paths, for tooling that generates code stubs (not part of the model hash).
    #[serde(default)]
    pub rust_types: RustTypes,
    /// JSON Schemas (2020-12). Omitted by `describe --no-schemas`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schemas: Option<Schemas>,
    /// Commands.
    pub commands: Vec<CommandModel>,
    /// Events.
    pub events: Vec<EventModel>,
    /// Errors.
    pub errors: Vec<ErrorModel>,
    /// Invariants.
    pub invariants: Vec<InvariantModel>,
    /// Scenarios.
    pub scenarios: Vec<ScenarioModel>,
    /// Set when `declaration()` or `Spec::scenarios()` panicked while the model was built; the
    /// other fields are then empty. `check` reports it as `spec_panicked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_error: Option<String>,
}

/// Rust type paths of an aggregate (from `std::any::type_name`; informational).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RustTypes {
    /// State type.
    #[serde(default)]
    pub state: String,
    /// Command enum.
    #[serde(default)]
    pub command: String,
    /// Event enum.
    #[serde(default)]
    pub event: String,
    /// Error enum.
    #[serde(default)]
    pub error: String,
}

/// JSON Schemas for an aggregate's types.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Schemas {
    /// Aggregate id.
    pub id: Value,
    /// State (present only when the aggregate opts in via `Aggregate::state_schema`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Value>,
    /// Command enum.
    pub command: Value,
    /// Event enum.
    pub event: Value,
    /// Error enum.
    pub error: Value,
}

/// A command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommandModel {
    /// Variant name.
    pub name: String,
    /// Explanation.
    pub doc: String,
    /// Events it may emit.
    pub emits: Vec<String>,
    /// Error codes it may return.
    pub errors: Vec<String>,
    /// Names of scenarios that exercise this command.
    pub scenarios: Vec<String>,
    /// One-line summary from a command block. Absent on a hand-written declaration.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// This command's own route. Absent when only the compatibility route exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
}

/// An upcaster step recorded in the catalog (the function itself stays in the domain crate).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpcastSource {
    /// Stored wire name this step reads.
    pub name: String,
    /// Schema version this step reads.
    pub from_version: u32,
    /// Schema version the step produces.
    pub to_version: u32,
}

/// An event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventModel {
    /// Variant name.
    pub name: String,
    /// Explanation.
    pub doc: String,
    /// Schema version.
    pub version: u32,
    /// Upcaster steps. Omitted when empty so older catalogs stay valid and the model hash of an
    /// aggregate with no upcasters does not change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upcast_from: Vec<UpcastSource>,
}

/// An error.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorModel {
    /// Stable code.
    pub code: String,
    /// Suggested HTTP status.
    pub http: Option<u16>,
    /// Next-step hint.
    pub hint: String,
}

/// An invariant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InvariantModel {
    /// Stable id.
    pub id: String,
    /// Explanation.
    pub doc: String,
}

/// A scenario as data. Single-step scenarios are the common case; multi-step scenarios carry
/// state forward from step to step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScenarioModel {
    /// Name; unique per aggregate.
    pub name: String,
    /// `file:line`.
    pub source: String,
    /// `"command"` today; `"projection"` and `"reactor"` are reserved for M1/M2 so the shared
    /// TriadJS shape does not need a breaking change.
    #[serde(default = "default_kind")]
    pub kind: String,
    /// Given events.
    pub given: Vec<Value>,
    /// Steps, each `when` a command `then` expectations.
    pub steps: Vec<StepModel>,
}

fn default_kind() -> String {
    "command".to_owned()
}

/// One `when` + `then` step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepModel {
    /// Command variant name, if it could be determined.
    pub command: Option<String>,
    /// Command payload.
    pub when: Value,
    /// Context, present only when it differs from the default (clock or actor set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx: Option<CtxModel>,
    /// Expectations: `{"events": [...]}`, `{"error": code}`, `{"state_eq": {...}}`,
    /// `{"state": label}`.
    pub then: Vec<Value>,
}

/// Non-default context of a step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CtxModel {
    /// Clock passed to `decide`.
    pub now_ms: i64,
    /// Actor passed to `decide`.
    pub actor: Option<String>,
    /// Tenant passed to `decide`, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
    /// Aggregate id passed to `decide`, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregate_id: Option<String>,
    /// Correlation id passed to `decide`, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<String>,
    /// Causation id passed to `decide`, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub causation_id: Option<String>,
}

/// Coverage that can be known without running anything.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeclaredCoverage {
    /// `"covered/total"` commands that have at least one scenario.
    pub commands_with_scenarios: String,
    /// `Aggregate.Command` entries with no scenario. This is the agent's to-do list.
    pub uncovered_commands: Vec<String>,
    /// Declared error codes that no scenario expects.
    pub errors_without_scenario: Vec<String>,
    /// `Aggregate.Command` enum variants that exist but are missing from `declaration()`
    /// (read from the command schema). Also part of the to-do list.
    #[serde(default)]
    pub undeclared_variants: Vec<String>,
}

/// Compact aggregate summary for `list_aggregates`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AggregateSummary {
    /// Name.
    pub name: String,
    /// Doc.
    pub doc: String,
    /// Persistence.
    pub persistence: Persistence,
    /// Command names.
    pub commands: Vec<String>,
    /// Event names.
    pub events: Vec<String>,
}

impl Catalog {
    /// Compact list of aggregates (an agent's first call).
    pub fn list_aggregates(&self) -> Vec<AggregateSummary> {
        self.aggregates
            .iter()
            .map(|a| AggregateSummary {
                name: a.name.clone(),
                doc: a.doc.clone(),
                persistence: a.persistence,
                commands: a.commands.iter().map(|c| c.name.clone()).collect(),
                events: a.events.iter().map(|e| e.name.clone()).collect(),
            })
            .collect()
    }

    /// One aggregate by name.
    pub fn aggregate(&self, name: &str) -> Option<&AggregateModel> {
        self.aggregates.iter().find(|a| a.name == name)
    }

    /// Scenarios exercising `Aggregate.Command` (given as `aggregate` and `command`).
    pub fn scenarios_for(&self, aggregate: &str, command: &str) -> Vec<&ScenarioModel> {
        self.aggregate(aggregate)
            .map(|a| {
                a.scenarios
                    .iter()
                    .filter(|s| {
                        s.steps
                            .iter()
                            .any(|st| st.command.as_deref() == Some(command))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Commands that have no scenario, as `Aggregate.Command`.
    pub fn uncovered_commands(&self) -> Vec<String> {
        let mut todo = self.coverage.uncovered_commands.clone();
        todo.extend(
            self.coverage
                .undeclared_variants
                .iter()
                .map(|v| format!("{v} (enum variant missing from declaration())")),
        );
        todo
    }

    /// The same catalog without JSON Schemas (they dominate its size).
    #[must_use]
    pub fn without_schemas(&self) -> Catalog {
        let mut catalog = self.clone();
        for aggregate in &mut catalog.aggregates {
            aggregate.schemas = None;
        }
        for projection in &mut catalog.projections {
            projection.row_schema = Value::Null;
        }
        for query in &mut catalog.queries {
            query.result_schema = Value::Null;
        }
        catalog
    }

    /// The same catalog with `file:line` locations and Rust type paths blanked: the form to
    /// commit as `triad.model.json`, so moving code around does not churn the file.
    #[must_use]
    pub fn without_locations(&self) -> Catalog {
        let mut catalog = self.clone();
        for aggregate in &mut catalog.aggregates {
            aggregate.registered_at = String::new();
            aggregate.rust_types = RustTypes::default();
            for scenario in &mut aggregate.scenarios {
                scenario.source = String::new();
            }
        }
        for projection in &mut catalog.projections {
            projection.registered_at = String::new();
            for scenario in &mut projection.scenarios {
                scenario.source = String::new();
            }
        }
        for query in &mut catalog.queries {
            for scenario in &mut query.scenarios {
                scenario.source = String::new();
            }
        }
        catalog
    }

    /// A catalog containing only one aggregate (a slice for agent context). Keeps the
    /// whole-application `model_hash`.
    #[must_use]
    pub fn slice_aggregate(&self, name: &str) -> Option<Catalog> {
        let aggregate = self.aggregate(name)?.clone();
        let mut slice = self.clone();
        slice.aggregates = vec![aggregate];
        slice.coverage = compute_coverage(&slice.aggregates);
        let prefix = format!("{name}.");
        slice.projections.retain(|projection| {
            projection
                .reads
                .iter()
                .any(|read| read.starts_with(&prefix))
        });
        let names: Vec<String> = slice
            .projections
            .iter()
            .map(|projection| projection.name.clone())
            .collect();
        slice.queries.retain(|query| {
            names
                .iter()
                .any(|projection| projection == &query.projection)
        });
        Some(slice)
    }
}

pub(crate) fn compute_coverage(aggregates: &[AggregateModel]) -> DeclaredCoverage {
    let mut total = 0usize;
    let mut uncovered = Vec::new();
    let mut errors_without = Vec::new();
    for aggregate in aggregates {
        let expected_errors: BTreeSet<String> = aggregate
            .scenarios
            .iter()
            .flat_map(|s| s.steps.iter())
            .flat_map(|st| st.then.iter())
            .filter_map(|t| t.get("error").and_then(Value::as_str).map(str::to_owned))
            .collect();
        for command in &aggregate.commands {
            total += 1;
            if command.scenarios.is_empty() {
                uncovered.push(format!("{}.{}", aggregate.name, command.name));
            }
        }
        for error in &aggregate.errors {
            if !expected_errors.contains(&error.code) {
                errors_without.push(error.code.clone());
            }
        }
    }
    let mut undeclared = Vec::new();
    for aggregate in aggregates {
        let variants = aggregate
            .schemas
            .as_ref()
            .and_then(|schemas| crate::naming::schema_variant_names(&schemas.command));
        for variant in variants.unwrap_or_default() {
            if !aggregate.commands.iter().any(|c| c.name == variant) {
                undeclared.push(format!("{}.{}", aggregate.name, variant));
            }
        }
    }
    DeclaredCoverage {
        undeclared_variants: undeclared,
        commands_with_scenarios: format!("{}/{}", total - uncovered.len(), total),
        uncovered_commands: uncovered,
        errors_without_scenario: errors_without,
    }
}

/// FNV-1a 64-bit of the canonical JSON of `value`.
pub(crate) fn fnv1a_canonical(value: &Value) -> String {
    let mut canonical = String::new();
    write_canonical(value, &mut canonical);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in canonical.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("fnv1a64:{hash:016x}")
}

/// FNV-1a 64-bit over the canonical JSON of the location-free model. Canonical because the
/// model is serialized from structs (fixed field order) and every embedded `serde_json::Value`
/// is a sorted map (the `preserve_order` feature is deliberately **not** enabled). Stable across
/// Rust versions (unlike `DefaultHasher`). Not cryptographic: it is for change detection only.
///
/// Projections and queries are part of the hash only when the app has some, so an app with
/// neither keeps the hash it had before the read side existed.
pub(crate) fn model_hash(
    aggregates: &[AggregateModel],
    resources: &[Value],
    projections: &[ProjectionModel],
    queries: &[QueryModel],
) -> String {
    model_hash_with(aggregates, resources, projections, queries, &[])
}

pub(crate) fn model_hash_with(
    aggregates: &[AggregateModel],
    resources: &[Value],
    projections: &[ProjectionModel],
    queries: &[QueryModel],
    processes: &[crate::blocks::ProcessModel],
) -> String {
    let blanked: Vec<AggregateModel> = aggregates
        .iter()
        .map(|aggregate| {
            let mut aggregate = aggregate.clone();
            aggregate.registered_at = String::new();
            aggregate.rust_types = RustTypes::default();
            for scenario in &mut aggregate.scenarios {
                scenario.source = String::new();
            }
            aggregate
        })
        .collect();
    let mut projections = projections.to_vec();
    for projection in &mut projections {
        projection.registered_at = String::new();
        for scenario in &mut projection.scenarios {
            scenario.source = String::new();
        }
    }
    let mut queries = queries.to_vec();
    for query in &mut queries {
        for scenario in &mut query.scenarios {
            scenario.source = String::new();
        }
    }
    // Round-trip through `Value` and write it with recursively sorted keys, so the hash does not
    // depend on map ordering even if another crate enables serde_json's `preserve_order`.
    // An empty read side is left out so existing catalogs keep their hash. Processes are included
    // only when the app has one, so a projection-only catalog keeps the previous tuple shape.
    let value = if projections.is_empty() && queries.is_empty() && processes.is_empty() {
        serde_json::to_value((blanked, resources)).unwrap_or_default()
    } else if processes.is_empty() {
        serde_json::to_value((blanked, resources, projections, queries)).unwrap_or_default()
    } else {
        serde_json::to_value((blanked, resources, projections, queries, processes))
            .unwrap_or_default()
    };
    fnv1a_canonical(&value)
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (index, (key, inner)) in entries.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_canonical(inner, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, inner) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(inner, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aggregate(source_field: &str) -> AggregateModel {
        let scenario: ScenarioModel = serde_json::from_value(serde_json::json!({
            "name": "s", "source": source_field, "kind": "command",
            "given": [{ "Evt": { "source": "user data, must stay in the hash" } }],
            "steps": []
        }))
        .unwrap();
        AggregateModel {
            name: "A".into(),
            doc: String::new(),
            persistence: Persistence::EventSourced,
            registered_at: format!("{source_field}:1"),
            rust_types: RustTypes::default(),
            schemas: None,
            commands: vec![],
            events: vec![],
            errors: vec![],
            invariants: vec![],
            scenarios: vec![scenario],
            build_error: None,
        }
    }

    #[test]
    fn hash_ignores_source_locations_but_not_user_fields_named_source() {
        let a = model_hash(&[aggregate("a.rs")], &[], &[], &[]);
        let b = model_hash(&[aggregate("b.rs")], &[], &[], &[]);
        assert_eq!(a, b, "locations must not change the hash");

        let mut changed = aggregate("a.rs");
        changed.scenarios[0].given = vec![serde_json::json!({ "Evt": { "source": "other" } })];
        assert_ne!(
            a,
            model_hash(&[changed], &[], &[], &[]),
            "user `source` fields must be hashed"
        );
    }
}
