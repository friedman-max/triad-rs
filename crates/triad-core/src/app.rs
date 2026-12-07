//! The explicit registry. One `app()` function in the domain crate is the map of the system.

use std::panic::{AssertUnwindSafe, Location, catch_unwind};

use serde_json::Value;

use crate::aggregate::{Declaration, Persistence, Spec};
use crate::catalog::{
    AggregateModel, CATALOG_VERSION, Catalog, CommandModel, ErrorModel, EventModel, InvariantModel,
    RustTypes, Schemas, compute_coverage, model_hash,
};
use crate::projection::{ErasedProjection, Lifecycle, Projection};
use crate::query::QueryDecl;
use crate::scenario::ScenarioResult;
use crate::schema::schema_for;

/// Type-erased view of a registered aggregate.
pub(crate) trait Registered: Send + Sync {
    fn name(&self) -> &'static str;
    fn model(&self) -> AggregateModel;
    fn run_scenarios(&self, runner: &str) -> Vec<ScenarioResult>;
    fn declaration(&self) -> Option<Declaration>;
    fn fold(&self) -> StateFold;
}

/// One aggregate's `evolve`, type-erased: upcast event JSON in, state JSON out.
///
/// Dev tools that only know an aggregate by name use it, for example the dashboard's
/// "state at version N". The fold checks invariants like a replay does, and a panic in
/// `evolve` is an `Err`, not a crash.
#[derive(Clone)]
pub struct StateFold {
    fold: FoldFn,
}

type FoldFn = std::sync::Arc<dyn Fn(&[Value]) -> Result<Value, String> + Send + Sync>;

impl std::fmt::Debug for StateFold {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("StateFold")
    }
}

impl StateFold {
    /// Folds externally tagged event JSON (already upcast) from the initial state.
    ///
    /// # Errors
    /// An event that does not decode, a broken invariant, or a panic in `evolve`.
    pub fn fold(&self, events: &[Value]) -> Result<Value, String> {
        (self.fold)(events)
    }
}

struct Entry<A: Spec> {
    persistence: Persistence,
    registered_at: &'static Location<'static>,
    _marker: std::marker::PhantomData<fn() -> A>,
}

impl<A: Spec> Registered for Entry<A> {
    fn name(&self) -> &'static str {
        A::NAME
    }

    fn model(&self) -> AggregateModel {
        // Every `Aggregate`/`Spec` associated function is user code (including `invariants()`,
        // `state_schema()` and `JsonSchema` impls). A panic must not take down `describe` or
        // `check`; it is reported as `spec_panicked`.
        catch_unwind(AssertUnwindSafe(|| self.build_model())).unwrap_or_else(|payload| {
            AggregateModel {
                name: A::NAME.to_owned(),
                doc: String::new(),
                persistence: self.persistence,
                registered_at: format!(
                    "{}:{}",
                    self.registered_at.file(),
                    self.registered_at.line()
                ),
                rust_types: RustTypes {
                    state: std::any::type_name::<A>().to_owned(),
                    command: std::any::type_name::<A::Command>().to_owned(),
                    event: std::any::type_name::<A::Event>().to_owned(),
                    error: std::any::type_name::<A::Error>().to_owned(),
                },
                schemas: None,
                commands: Vec::new(),
                events: Vec::new(),
                errors: Vec::new(),
                invariants: Vec::new(),
                scenarios: Vec::new(),
                build_error: Some(panic_message(payload.as_ref())),
            }
        })
    }

    fn declaration(&self) -> Option<Declaration> {
        // User code; a panic is already reported by `model()` as `build_error`.
        catch_unwind(A::declaration).ok()
    }

    fn fold(&self) -> StateFold {
        StateFold {
            fold: std::sync::Arc::new(|events: &[Value]| {
                let decoded = events
                    .iter()
                    .enumerate()
                    .map(|(index, event)| {
                        serde_json::from_value::<A::Event>(event.clone())
                            .map_err(|err| format!("event {}: {err}", index + 1))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let state = catch_unwind(AssertUnwindSafe(|| A::replay_checked(&decoded)))
                    .map_err(|payload| {
                        format!("evolve panicked: {}", panic_message(payload.as_ref()))
                    })?
                    .map_err(|violation| {
                        format!("replay broke invariant `{}`", violation.invariant)
                    })?;
                serde_json::to_value(state).map_err(|err| format!("state: {err}"))
            }),
        }
    }

    fn run_scenarios(&self, runner: &str) -> Vec<ScenarioResult> {
        // User code (`decide`, `evolve`, invariants, closures) can panic; one panic must not take
        // down the whole gate, so each scenario runs under `catch_unwind` and a panic becomes a
        // structured failure.
        let scenarios = match catch_unwind(AssertUnwindSafe(A::scenarios)) {
            Ok(scenarios) => scenarios,
            Err(payload) => {
                return vec![ScenarioResult::panicked(
                    A::NAME,
                    "<Spec::scenarios()>",
                    "",
                    &panic_message(payload.as_ref()),
                    runner,
                )];
            }
        };
        scenarios
            .iter()
            .map(|s| {
                catch_unwind(AssertUnwindSafe(|| s.run(runner))).unwrap_or_else(|payload| {
                    s.panicked_result(&panic_message(payload.as_ref()), runner)
                })
            })
            .collect()
    }
}

impl<A: Spec> Entry<A> {
    fn build_model(&self) -> AggregateModel {
        let declaration = A::declaration();
        let scenarios: Vec<_> = A::scenarios().iter().map(|s| s.to_model()).collect();
        let commands = declaration
            .commands
            .iter()
            .map(|c| CommandModel {
                name: c.name.to_owned(),
                doc: c.doc.to_owned(),
                emits: c.emits.iter().map(|s| (*s).to_owned()).collect(),
                errors: c.errors.iter().map(|s| (*s).to_owned()).collect(),
                summary: c.summary.to_owned(),
                route: c.route.clone(),
                scenarios: scenarios
                    .iter()
                    .filter(|s| {
                        s.steps
                            .iter()
                            .any(|st| st.command.as_deref() == Some(c.name))
                    })
                    .map(|s| s.name.clone())
                    .collect(),
            })
            .collect();
        AggregateModel {
            name: A::NAME.to_owned(),
            doc: declaration.doc.to_owned(),
            persistence: self.persistence,
            registered_at: format!(
                "{}:{}",
                self.registered_at.file(),
                self.registered_at.line()
            ),
            rust_types: RustTypes {
                state: std::any::type_name::<A>().to_owned(),
                command: std::any::type_name::<A::Command>().to_owned(),
                event: std::any::type_name::<A::Event>().to_owned(),
                error: std::any::type_name::<A::Error>().to_owned(),
            },
            schemas: Some(Schemas {
                id: schema_for::<A::Id>(),
                state: A::state_schema(),
                command: schema_for::<A::Command>(),
                event: schema_for::<A::Event>(),
                error: schema_for::<A::Error>(),
            }),
            commands,
            events: declaration
                .events
                .iter()
                .map(|e| EventModel {
                    name: e.name.to_owned(),
                    doc: e.doc.to_owned(),
                    version: e.version,
                    upcast_from: e
                        .upcasters
                        .iter()
                        .map(|step| crate::catalog::UpcastSource {
                            name: step.from_name.to_owned(),
                            from_version: step.from_version,
                            to_version: step.to_version,
                        })
                        .collect(),
                })
                .collect(),
            errors: declaration
                .errors
                .iter()
                .map(|e| ErrorModel {
                    code: e.code.to_owned(),
                    http: e.http,
                    hint: e.hint.to_owned(),
                })
                .collect(),
            invariants: A::invariants()
                .iter()
                .map(|i| InvariantModel {
                    id: i.id.to_owned(),
                    doc: i.doc.to_owned(),
                })
                .collect(),
            scenarios,
            build_error: None,
        }
    }
}

/// The application: a named list of registered aggregates.
pub struct App {
    name: String,
    aggregates: Vec<Box<dyn Registered>>,
    projections: Vec<ErasedProjection>,
    queries: Vec<QueryDecl>,
    processes: Vec<crate::blocks::Process>,
    registration_errors: Vec<String>,
    runner: Option<String>,
}

impl App {
    /// Creates an empty application.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            aggregates: Vec::new(),
            projections: Vec::new(),
            queries: Vec::new(),
            processes: Vec::new(),
            registration_errors: Vec::new(),
            runner: None,
        }
    }

    /// Sets the shell command prefix that runs this app's `triad` binary, used in the `next`
    /// hints of failure output (default: `cargo run -q -p <app>-triad --`, matching the
    /// per-app binary crate convention, e.g. `bank-triad`).
    #[must_use]
    pub fn runner(mut self, command_prefix: impl Into<String>) -> Self {
        self.runner = Some(command_prefix.into());
        self
    }

    /// Registers an aggregate and chooses how it is persisted.
    ///
    /// A duplicate name is recorded as a registration error (reported by `check`) instead of
    /// panicking, so `describe` still works.
    #[must_use]
    #[track_caller]
    pub fn aggregate<A: Spec>(mut self, persistence: Persistence) -> Self {
        if self.aggregates.iter().any(|a| a.name() == A::NAME) {
            let at = Location::caller();
            self.registration_errors.push(format!(
                "aggregate `{}` is registered twice (second registration at {}:{})",
                A::NAME,
                at.file(),
                at.line()
            ));
            return self;
        }
        self.aggregates.push(Box::new(Entry::<A> {
            persistence,
            registered_at: Location::caller(),
            _marker: std::marker::PhantomData,
        }));
        self.registration_errors.extend(A::registration_notes());
        self
    }

    /// Registers a projection and how it is kept up to date.
    ///
    /// A duplicate name is a registration error, reported by `check`, so `describe` still works.
    /// The row type's table name, when it has one, must be a lowercase SQL identifier.
    #[must_use]
    #[track_caller]
    pub fn projection<P: Projection>(mut self, lifecycle: Lifecycle) -> Self {
        if self
            .projections
            .iter()
            .any(|projection| projection.name == P::NAME)
        {
            let at = Location::caller();
            self.registration_errors.push(format!(
                "projection `{}` is registered twice (second registration at {}:{})",
                P::NAME,
                at.file(),
                at.line()
            ));
            return self;
        }
        if lifecycle == Lifecycle::Inline {
            self.registration_errors.push(format!(
                "projection `{}` uses Lifecycle::Inline, which is not supported yet. \
                 Projection rows cannot share the command's database transaction without changing append, \
                 so a failed fold would report an error for a command that already committed. \
                 Use Lifecycle::Background.",
                P::NAME
            ));
            return self;
        }
        if let Some(table) = P::storage().table_name() {
            if !crate::projection::is_safe_ident(table) || table.starts_with("triad_") {
                self.registration_errors.push(format!(
                    "projection `{}` table `{table}` is refused. Use a lowercase identifier that does not start with triad_; triad's own tables are never altered.",
                    P::NAME
                ));
                return self;
            }
        }
        self.projections
            .push(ErasedProjection::new::<P>(lifecycle, Location::caller()));
        self
    }

    /// Registers a projection block. The row type's [`Projection`] impl comes from
    /// [`crate::bind_projection`]; this installs the block and uses its lifecycle.
    #[must_use]
    #[track_caller]
    pub fn projection_block<R>(mut self, block: crate::blocks::Projection<R>) -> Self
    where
        R: Projection + crate::blocks::Row + 'static,
    {
        if block.name() != R::NAME {
            self.registration_errors.push(format!(
                "projection block `{}` does not match row type `{}`",
                block.name(),
                R::NAME
            ));
            return self;
        }
        if block.version_value() != R::VERSION {
            self.registration_errors.push(format!(
                "projection `{}` block version {} does not match Projection::VERSION {}",
                R::NAME,
                block.version_value(),
                R::VERSION
            ));
            return self;
        }
        let lifecycle = block.lifecycle_value();
        crate::blocks::install_projection(block);
        self.projection::<R>(lifecycle)
    }

    /// Registers a process block. Its behaviors run with the gate.
    #[must_use]
    pub fn process(mut self, process: crate::blocks::Process) -> Self {
        if self
            .processes
            .iter()
            .any(|existing| existing.name() == process.name())
        {
            self.registration_errors
                .push(format!("process `{}` is registered twice", process.name()));
            return self;
        }
        self.processes.push(process);
        self
    }

    /// Registers a query that is not attached to one aggregate's declaration.
    ///
    /// Queries declared with [`Declaration::query`](crate::Declaration::query) are collected
    /// too. A duplicate name is a registration error.
    #[must_use]
    pub fn query(mut self, query: impl Into<QueryDecl>) -> Self {
        let query = query.into();
        if self
            .queries
            .iter()
            .any(|existing| existing.name() == query.name())
            || self
                .queries_in_declarations()
                .iter()
                .any(|existing| existing.name() == query.name())
        {
            self.registration_errors
                .push(format!("query `{}` is registered twice", query.name()));
            return self;
        }
        self.queries.push(query);
        self
    }

    /// Application name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Problems found while building the registry (reported by `check`).
    pub fn registration_errors(&self) -> &[String] {
        &self.registration_errors
    }

    /// Each registered aggregate's name and [`Declaration`], built once.
    ///
    /// Adapters that run commands (the runtime) call this once at startup instead of calling
    /// `A::declaration()` on every command or stored event. An aggregate whose `declaration()`
    /// panics is left out; [`catalog`](Self::catalog) reports it as a build error.
    pub fn declarations(&self) -> Vec<(&'static str, Declaration)> {
        self.aggregates
            .iter()
            .filter_map(|a| a.declaration().map(|d| (a.name(), d)))
            .collect()
    }

    /// Each registered aggregate's name and its type-erased [`StateFold`].
    pub fn state_folds(&self) -> Vec<(&'static str, StateFold)> {
        self.aggregates
            .iter()
            .map(|a| (a.name(), a.fold()))
            .collect()
    }

    /// Declared projections, in registration order.
    pub fn projections(&self) -> &[ErasedProjection] {
        &self.projections
    }

    /// Queries from [`query`](Self::query) and from every aggregate declaration.
    pub fn queries(&self) -> Vec<QueryDecl> {
        let mut queries = self.queries_in_declarations();
        queries.extend(self.queries.clone());
        queries
    }

    fn queries_in_declarations(&self) -> Vec<QueryDecl> {
        self.aggregates
            .iter()
            .filter_map(|aggregate| aggregate.declaration())
            .flat_map(|declaration| declaration.queries)
            .collect()
    }

    /// Builds the catalog. Pure: connects to nothing and runs no scenarios.
    pub fn catalog(&self) -> Catalog {
        let aggregates: Vec<AggregateModel> = self.aggregates.iter().map(|a| a.model()).collect();
        let resources: Vec<Value> = Vec::new();
        let projections: Vec<_> = self
            .projections
            .iter()
            .map(|projection| projection.model())
            .collect();
        let queries: Vec<_> = self.queries().iter().map(QueryDecl::model).collect();
        let processes: Vec<_> = self
            .processes
            .iter()
            .map(crate::blocks::Process::model)
            .collect();
        Catalog {
            catalog_version: CATALOG_VERSION,
            generator: format!("triad-rs {}", env!("CARGO_PKG_VERSION")),
            language: "rust".to_owned(),
            app: self.name.clone(),
            model_hash: if processes.is_empty() {
                model_hash(&aggregates, &resources, &projections, &queries)
            } else {
                crate::catalog::model_hash_with(
                    &aggregates,
                    &resources,
                    &projections,
                    &queries,
                    &processes,
                )
            },
            coverage: compute_coverage(&aggregates),
            aggregates,
            resources,
            registration_errors: self.registration_errors.clone(),
            projections,
            queries,
            processes,
        }
    }

    pub(crate) fn run_all(&self) -> Vec<ScenarioResult> {
        let runner = self
            .runner
            .clone()
            .unwrap_or_else(|| format!("cargo run -q -p {}-triad --", self.name));
        let mut results: Vec<_> = self
            .aggregates
            .iter()
            .flat_map(|a| a.run_scenarios(&runner))
            .collect();
        for projection in &self.projections {
            results.extend(projection.run_scenarios(&runner));
        }
        for query in self.queries() {
            results.extend(query.run_scenarios(&runner));
        }
        for process in &self.processes {
            results.extend(process.run_scenarios(&runner));
        }
        results
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic with a non-string payload".to_owned())
}
