//! Forms are commands: render them with [`CommandForm`], decode them with the catalog, and check
//! every form against the catalog in a test with [`check_forms`].

use std::collections::BTreeMap;

use maud::{Markup, PreEscaped, html};
use serde_json::{Map, Number, Value};
use triad_core::Aggregate;
use triad_core::catalog::{AggregateModel, Catalog};

/// Form fields whose name starts with this prefix are UI-only: they are never decoded into the
/// command (for example the idempotency key [`CommandForm`] adds).
pub const UI_FIELD_PREFIX: &str = "_";

/// The hidden field naming the [`Feature::view`](crate::Feature::view) a form wants back.
pub const VIEW_FIELD: &str = "_triad_view";

/// The hidden field telling apart several forms for one command on one page (one per cart
/// line). See [`CommandForm::instance`].
pub const INSTANCE_FIELD: &str = "_triad_form";

/// The hidden field holding a fresh idempotency key, so a double-submitted form runs once.
pub const IDEMPOTENCY_FIELD: &str = "_triad_key";

/// The hidden field holding the aggregate version the form was rendered at. See
/// [`CommandForm::expect_version`].
pub const VERSION_FIELD: &str = "_triad_version";

/// A form that sends one command of aggregate `A` with Datastar's form mode.
///
/// ```
/// use triad_web::CommandForm;
/// use triad_web::maud::html;
///
/// let form = CommandForm::new::<bank::Account>(&"acc-1".to_owned(), "Deposit");
/// let markup = form.render(html! {
///     input name="amount_cents" type="number" min="1" required;
///     button { "Deposit" }
/// });
/// let html = markup.into_string();
/// assert!(html.contains("data-triad-command=\"Account.Deposit\""));
/// assert!(html.contains("@post('/accounts/acc-1/commands/Deposit', {contentType: 'form'})"));
/// ```
#[derive(Clone, Debug)]
pub struct CommandForm {
    aggregate: &'static str,
    base: String,
    id: String,
    variant: String,
    view: Option<&'static str>,
    instance: Option<String>,
    version: Option<u64>,
}

impl CommandForm {
    /// A form for `variant` (a command's wire name; use the `Variants` constants, for example
    /// `AccountCommand::DEPOSIT`, so a typo fails to compile) on the aggregate with this id,
    /// mounted at the default base path (`Account` → `/accounts`).
    pub fn new<A: Aggregate>(id: &A::Id, variant: &str) -> Self {
        Self {
            aggregate: A::NAME,
            base: triad_core::openapi::default_base_path(A::NAME),
            id: id.to_string(),
            variant: variant.to_owned(),
            view: None,
            instance: None,
            version: None,
        }
    }

    /// The same form for a feature mounted under another base path.
    #[must_use]
    pub fn at(mut self, base: &str) -> Self {
        base.trim_end_matches('/').clone_into(&mut self.base);
        self
    }

    /// Asks for the named [`Feature::view`](crate::Feature::view) back instead of the main
    /// view: for a form that sits outside the view it changes (an "Add to cart" button on a
    /// product page, whose result is the cart badge). Such a form gets a new key after each
    /// send but keeps its inputs.
    #[must_use]
    pub fn view(mut self, name: &'static str) -> Self {
        self.view = Some(name);
        self
    }

    /// Tells this form apart from other forms for the same command on the same page (a
    /// "Remove" button on every cart line): it gets its own element id, error slot and key.
    #[must_use]
    pub fn instance(mut self, name: &str) -> Self {
        self.instance = Some(name.to_owned());
        self
    }

    /// Runs the command only if the aggregate is still at `version` (pass
    /// [`View::version`](crate::View)). Without it a form retries a race and always lands on
    /// the latest state. With it, a change saved since the page was rendered (another admin's
    /// edit) is a conflict: the command is not run, the view is rendered again from the saved
    /// state, and the form says why. Use it for edits that overwrite a value; leave it off for
    /// changes that add up, such as a stock movement.
    #[must_use]
    pub fn expect_version(mut self, version: u64) -> Self {
        self.version = Some(version);
        self
    }

    /// `Aggregate.Variant`, as the catalog and `cargo triad query` name the command.
    #[must_use]
    pub fn command(&self) -> String {
        format!("{}.{}", self.aggregate, self.variant)
    }

    /// The URL the form posts to.
    #[must_use]
    pub fn url(&self) -> String {
        format!(
            "{}/{}/commands/{}",
            self.base,
            path_segment(&self.id),
            path_segment(&self.variant)
        )
    }

    /// The form element's `id`.
    #[must_use]
    pub fn dom_id(&self) -> String {
        instance_dom_id(
            &form_dom_id(self.aggregate, &self.id, &self.variant),
            self.instance.as_deref(),
        )
    }

    /// The `id` of the element that shows this form's error.
    #[must_use]
    pub fn error_id(&self) -> String {
        format!("{}-error", self.dom_id())
    }

    /// The `<form>` element around your inputs, with the Datastar submit action, a fresh
    /// idempotency key and an empty error slot.
    #[must_use]
    pub fn render(&self, fields: Markup) -> Markup {
        let action = format!(
            "@post('{}', {{contentType: 'form'}})",
            js_string(&self.url())
        );
        html! {
            form id=(self.dom_id()) class="triad-form" data-triad-command=(self.command())
                data-on:submit=(action) data-indicator=(indicator_signal(&self.dom_id())) {
                (key_input(&self.dom_id()))
                @if let Some(view) = self.view { input type="hidden" name=(VIEW_FIELD) value=(view); }
                @if let Some(instance) = &self.instance { input type="hidden" name=(INSTANCE_FIELD) value=(instance); }
                @if let Some(version) = self.version { input type="hidden" name=(VERSION_FIELD) value=(version); }
                (fields)
                (error_slot(&self.error_id(), ""))
            }
        }
    }
}

/// The hidden idempotency-key input, with a fresh key. Re-sent after every submit so a
/// corrected form is a new command.
pub(crate) fn key_input(form_dom_id: &str) -> Markup {
    html! {
        input id=(format!("{form_dom_id}-key")) type="hidden" name=(IDEMPOTENCY_FIELD)
            value=(uuid::Uuid::now_v7().to_string());
    }
}

/// The element that shows a form's error. Empty means no error.
pub(crate) fn error_slot(id: &str, message: &str) -> Markup {
    html! {
        p id=(id) class="triad-error" role="alert" aria-live="polite" { (message) }
    }
}

/// A signal name Datastar sets to `true` while the form's request is in flight. Use it to
/// disable the submit button: `button data-attr:disabled=(triad_web::busy(&form))`.
#[must_use]
pub fn busy(form: &CommandForm) -> String {
    format!("${}", indicator_signal(&form.dom_id()))
}

fn indicator_signal(dom_id: &str) -> String {
    let mut name = String::from("_busy_");
    name.extend(
        dom_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }),
    );
    name
}

pub(crate) fn form_dom_id(aggregate: &str, id: &str, variant: &str) -> String {
    format!("{}-{}", crate::view_dom_id(aggregate, id), kebab(variant))
}

/// A form's element id with its [`CommandForm::instance`], if any.
pub(crate) fn instance_dom_id(form_id: &str, instance: Option<&str>) -> String {
    match instance.filter(|i| !i.is_empty()) {
        Some(instance) => format!("{form_id}--{}", dom_safe(instance)),
        None => form_id.to_owned(),
    }
}

pub(crate) fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Keeps `[A-Za-z0-9_-]`; anything else becomes `.xx` (hex), so different ids never collide.
pub(crate) fn dom_safe(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!(".{byte:02x}"));
        }
    }
    out
}

pub(crate) fn path_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn js_string(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('\'', "\\'")
}

/// Why a submitted form could not become a command. `detail` is for developers (shown on the
/// page in debug builds); release builds show a generic message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormError {
    /// What went wrong, naming the command and field.
    pub detail: String,
}

impl FormError {
    fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for FormError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for FormError {}

/// The fields of one command variant, read from the command's JSON Schema in the catalog.
struct VariantShape {
    /// `None` for a unit variant (`"Close"`), otherwise the fields by name.
    fields: Option<BTreeMap<String, Field>>,
    required: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Field {
    pub(crate) kind: Kind,
    pub(crate) nullable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kind {
    String,
    Integer,
    Number,
    Boolean,
    /// A string enum (for example a unit-only domain enum).
    Choice(Vec<String>),
    Unsupported(String),
}

/// Turns submitted form fields into the command's JSON value (`{"Deposit": {...}}`), using the
/// command's schema in the catalog to turn text into numbers and booleans.
///
/// Fields starting with [`UI_FIELD_PREFIX`] are ignored. An unchecked checkbox sends nothing,
/// so a missing boolean field is `false`. An empty optional field is `null`.
///
/// # Errors
/// The command is not declared, a field is unknown, missing, repeated or not a valid value, or
/// the field's type cannot come from a form (nested objects and lists).
pub fn decode_command(
    model: &AggregateModel,
    variant: &str,
    pairs: &[(String, String)],
) -> Result<Value, FormError> {
    let command = format!("{}.{variant}", model.name);
    let shape = variant_shape(model, variant)?;
    let submitted: Vec<&(String, String)> = pairs
        .iter()
        .filter(|(name, _)| !name.starts_with(UI_FIELD_PREFIX))
        .collect();
    let Some(fields) = shape.fields else {
        if let Some((name, _)) = submitted.first() {
            return Err(FormError::new(format!(
                "{command} has no fields, but the form sent `{name}`"
            )));
        }
        return Ok(Value::String(variant.to_owned()));
    };
    let mut object = Map::new();
    for (name, raw) in &submitted {
        let Some(field) = fields.get(name.as_str()) else {
            return Err(FormError::new(format!(
                "{command} has no field `{name}`{}",
                suggestion(name, fields.keys())
            )));
        };
        if object.contains_key(name.as_str()) {
            return Err(FormError::new(format!(
                "field `{name}` of {command} was sent twice; lists cannot come from a form"
            )));
        }
        object.insert(name.clone(), coerce(&command, name, field, raw)?);
    }
    for (name, field) in &fields {
        if object.contains_key(name) {
            continue;
        }
        if field.kind == Kind::Boolean {
            object.insert(name.clone(), Value::Bool(false));
        } else if shape.required.contains(name) && !field.nullable {
            return Err(FormError::new(format!(
                "{command} needs field `{name}`, but the form did not send it"
            )));
        }
    }
    let mut outer = Map::new();
    outer.insert(variant.to_owned(), Value::Object(object));
    Ok(Value::Object(outer))
}

pub(crate) fn coerce(
    command: &str,
    name: &str,
    field: &Field,
    raw: &str,
) -> Result<Value, FormError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() && field.nullable {
        return Ok(Value::Null);
    }
    let invalid = |what: &str| {
        FormError::new(format!(
            "field `{name}` of {command} must be {what}, got `{raw}`"
        ))
    };
    match &field.kind {
        Kind::String => Ok(Value::String(raw.to_owned())),
        Kind::Integer => {
            if let Ok(n) = trimmed.parse::<i64>() {
                Ok(Value::Number(n.into()))
            } else if let Ok(n) = trimmed.parse::<u64>() {
                Ok(Value::Number(n.into()))
            } else {
                Err(invalid("a whole number"))
            }
        }
        Kind::Number => trimmed
            .parse::<f64>()
            .ok()
            .and_then(Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| invalid("a number")),
        Kind::Boolean => match trimmed {
            "true" | "on" | "1" | "yes" => Ok(Value::Bool(true)),
            "false" | "off" | "0" | "no" | "" => Ok(Value::Bool(false)),
            _ => Err(invalid("true or false")),
        },
        Kind::Choice(options) => {
            if options.iter().any(|o| o == raw) {
                Ok(Value::String(raw.to_owned()))
            } else {
                Err(invalid(&format!("one of {}", options.join(", "))))
            }
        }
        Kind::Unsupported(what) => Err(FormError::new(format!(
            "field `{name}` of {command} is {what}, which a form cannot send; \
             split it into simple fields or use a separate command"
        ))),
    }
}

fn variant_shape(model: &AggregateModel, variant: &str) -> Result<VariantShape, FormError> {
    let not_declared = || {
        let names: Vec<&str> = model.commands.iter().map(|c| c.name.as_str()).collect();
        FormError::new(format!(
            "{}.{variant} is not a declared command{}",
            model.name,
            suggestion(variant, names.iter())
        ))
    };
    if !model.commands.iter().any(|c| c.name == variant) {
        return Err(not_declared());
    }
    let Some(schemas) = &model.schemas else {
        return Err(FormError::new(format!(
            "the catalog has no schemas for {}; build it with schemas to use forms",
            model.name
        )));
    };
    let root = &schemas.command;
    let mut alternatives: Vec<&Value> = Vec::new();
    for key in ["oneOf", "anyOf"] {
        if let Some(list) = root.get(key).and_then(Value::as_array) {
            alternatives.extend(list);
        }
    }
    if alternatives.is_empty() {
        alternatives.push(root);
    }
    for alternative in alternatives {
        if is_unit(alternative, variant) {
            return Ok(VariantShape {
                fields: None,
                required: Vec::new(),
            });
        }
        let Some(inner) = alternative.get("properties").and_then(|p| p.get(variant)) else {
            continue;
        };
        let inner = resolve(root, inner);
        let required = inner
            .get("required")
            .and_then(Value::as_array)
            .map(|r| {
                r.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let mut fields = BTreeMap::new();
        if let Some(props) = inner.get("properties").and_then(Value::as_object) {
            for (name, schema) in props {
                fields.insert(name.clone(), field(root, schema));
            }
        }
        return Ok(VariantShape {
            fields: Some(fields),
            required,
        });
    }
    Err(not_declared())
}

fn is_unit(schema: &Value, variant: &str) -> bool {
    schema.get("const").and_then(Value::as_str) == Some(variant)
        || schema
            .get("enum")
            .and_then(Value::as_array)
            .is_some_and(|e| e.iter().any(|v| v.as_str() == Some(variant)))
}

fn resolve<'a>(root: &'a Value, schema: &'a Value) -> &'a Value {
    let Some(reference) = schema.get("$ref").and_then(Value::as_str) else {
        return schema;
    };
    let pointer = reference.trim_start_matches('#');
    root.pointer(pointer).unwrap_or(schema)
}

pub(crate) fn field(root: &Value, schema: &Value) -> Field {
    let schema = resolve(root, schema);
    // Option<T>: `anyOf: [T, {type: null}]` or `type: [T, "null"]`.
    for key in ["anyOf", "oneOf"] {
        if let Some(list) = schema.get(key).and_then(Value::as_array) {
            let non_null: Vec<&Value> = list
                .iter()
                .filter(|s| s.get("type").and_then(Value::as_str) != Some("null"))
                .collect();
            let nullable = non_null.len() < list.len();
            if non_null.len() == 1 && list.len() == 2 {
                let mut inner = field(root, non_null[0]);
                inner.nullable = true;
                return inner;
            }
            // A unit enum whose variants carry doc comments: one `{"const": "X"}` (or
            // `{"enum": ["X"]}`) per variant. A form sends it like any other choice.
            if let Some(names) = constants(root, &non_null) {
                return Field {
                    kind: Kind::Choice(names),
                    nullable,
                };
            }
            return Field {
                kind: Kind::Unsupported("a choice between several shapes".into()),
                nullable: false,
            };
        }
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array) {
        let names: Vec<String> = options
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if names.len() == options.len() {
            return Field {
                kind: Kind::Choice(names),
                nullable: false,
            };
        }
    }
    let (ty, nullable) = match schema.get("type") {
        Some(Value::String(t)) => (t.as_str(), false),
        Some(Value::Array(types)) => {
            let names: Vec<&str> = types.iter().filter_map(Value::as_str).collect();
            let nullable = names.contains(&"null");
            let rest: Vec<&str> = names.into_iter().filter(|t| *t != "null").collect();
            (if rest.len() == 1 { rest[0] } else { "mixed" }, nullable)
        }
        _ => ("unknown", false),
    };
    let kind = match ty {
        "string" => Kind::String,
        "integer" => Kind::Integer,
        "number" => Kind::Number,
        "boolean" => Kind::Boolean,
        "object" => Kind::Unsupported("an object".into()),
        "array" => Kind::Unsupported("a list".into()),
        other => Kind::Unsupported(format!("of type `{other}`")),
    };
    Field { kind, nullable }
}

/// The string each member stands for, when every member is a single string constant.
fn constants(root: &Value, members: &[&Value]) -> Option<Vec<String>> {
    if members.is_empty() {
        return None;
    }
    members
        .iter()
        .map(|member| {
            let member = resolve(root, member);
            if let Some(name) = member.get("const").and_then(Value::as_str) {
                return Some(name.to_owned());
            }
            match member
                .get("enum")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
            {
                Some([Value::String(name)]) => Some(name.clone()),
                _ => None,
            }
        })
        .collect()
}

fn suggestion<'a>(
    name: &str,
    candidates: impl Iterator<Item = &'a (impl AsRef<str> + 'a + ?Sized)>,
) -> String {
    let best = candidates
        .map(|c| (distance(name, c.as_ref()), c.as_ref().to_owned()))
        .filter(|(d, c)| *d <= 2.max(c.len() / 3) || (name.len() >= 3 && c.starts_with(name)))
        .min_by_key(|(d, _)| *d);
    match best {
        Some((_, candidate)) => format!("; did you mean `{candidate}`?"),
        None => String::new(),
    }
}

fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current.push(
                (previous[j] + cost)
                    .min(previous[j + 1] + 1)
                    .min(current[j] + 1),
            );
        }
        previous = current;
    }
    previous[b.len()]
}

/// A form that does not match the catalog, found by [`check_forms`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormProblem {
    /// Where the form was rendered (the label you passed, for example a view's name).
    pub source: String,
    /// The form's `data-triad-command` (`Aggregate.Variant`).
    pub command: String,
    /// What is wrong, with a suggestion when one is close.
    pub message: String,
}

impl std::fmt::Display for FormProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: form for {}: {}",
            self.source, self.command, self.message
        )
    }
}

/// Checks every [`CommandForm`] in `html` against the catalog: the command must be declared,
/// every input name must be a field of the command (or start with `_`), and every required
/// field must have an input. `source` labels the problems (for example `"accounts::views"`).
///
/// [`WebApp::check_forms`](crate::WebApp::check_forms) runs this over every feature's example
/// states; call it directly for pages you render yourself.
#[must_use]
pub fn check_forms(catalog: &Catalog, source: &str, html: &str) -> Vec<FormProblem> {
    let mut problems = Vec::new();
    for form in scan_forms(html) {
        let problem = |message: String| FormProblem {
            source: source.to_owned(),
            command: form.command.clone(),
            message,
        };
        let Some((aggregate, variant)) = form.command.split_once('.') else {
            problems.push(problem(
                "data-triad-command must be `Aggregate.Variant`".into(),
            ));
            continue;
        };
        let Some(model) = catalog.aggregate(aggregate) else {
            let names: Vec<&str> = catalog.aggregates.iter().map(|a| a.name.as_str()).collect();
            problems.push(problem(format!(
                "`{aggregate}` is not a registered aggregate{}",
                suggestion(aggregate, names.iter())
            )));
            continue;
        };
        let shape = match variant_shape(model, variant) {
            Ok(shape) => shape,
            Err(error) => {
                problems.push(problem(error.detail));
                continue;
            }
        };
        let fields = shape.fields.unwrap_or_default();
        let unknown: Vec<&String> = form
            .inputs
            .iter()
            .filter(|name| !name.starts_with(UI_FIELD_PREFIX) && !fields.contains_key(*name))
            .collect();
        let missing: Vec<&String> = shape
            .required
            .iter()
            .filter(|name| {
                let optional = fields
                    .get(*name)
                    .is_some_and(|f| f.nullable || f.kind == Kind::Boolean);
                !optional && !form.inputs.iter().any(|i| i == *name)
            })
            .collect();
        if let ([old], [new]) = (unknown.as_slice(), missing.as_slice()) {
            problems.push(problem(format!(
                "input `{old}` is not a field of {}, and required field `{new}` has no input; \
                 was `{old}` renamed to `{new}`?",
                form.command
            )));
            continue;
        }
        for name in unknown {
            problems.push(problem(format!(
                "input `{name}` is not a field of {}{}",
                form.command,
                suggestion(name, fields.keys())
            )));
        }
        for name in missing {
            problems.push(problem(format!("required field `{name}` has no input")));
        }
    }
    problems
}

pub(crate) struct ScannedForm {
    pub(crate) command: String,
    inputs: Vec<String>,
}

/// Finds `<form ... data-triad-command="...">` elements and the `name` of the inputs, selects,
/// textareas and buttons inside them. Good enough for the HTML Maud produces.
pub(crate) fn scan_forms(html: &str) -> Vec<ScannedForm> {
    let mut forms = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<form") {
        let after = &rest[start..];
        let tag_end = after.find('>').unwrap_or(after.len());
        let tag = &after[..tag_end];
        let body_end = after.find("</form>").unwrap_or(after.len());
        let body = &after[tag_end.min(body_end)..body_end];
        if let Some(command) = attribute(tag, "data-triad-command") {
            let mut inputs = Vec::new();
            let mut cursor = body;
            while let Some(open) = cursor.find('<') {
                let element = &cursor[open..];
                let end = element.find('>').unwrap_or(element.len());
                let tag = &element[..end];
                let is_field = ["<input", "<select", "<textarea", "<button"]
                    .iter()
                    .any(|t| tag.starts_with(t));
                if is_field {
                    if let Some(name) = attribute(tag, "name") {
                        inputs.push(name);
                    }
                }
                cursor = &element[end.min(element.len())..];
                if cursor.len() == element.len() {
                    break;
                }
            }
            forms.push(ScannedForm { command, inputs });
        }
        rest = &after[body_end.min(after.len())..];
        if rest.starts_with("</form>") {
            rest = &rest["</form>".len()..];
        } else if body_end >= after.len() {
            break;
        }
    }
    forms
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let needle = format!(" {name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(unescape(&tag[start..end]))
}

fn unescape(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Markup for a debug-only explanation, empty in release builds.
pub(crate) fn dev_note(text: &str) -> Markup {
    if cfg!(debug_assertions) {
        html! { (PreEscaped(" ")) small class="triad-dev" { "[dev] " (text) } }
    } else {
        html! {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> AggregateModel {
        bank::app()
            .catalog()
            .aggregate("Account")
            .expect("bank registers Account")
            .clone()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn numbers_come_from_the_schema() {
        let value = decode_command(
            &model(),
            "Open",
            &pairs(&[
                ("owner", "ada"),
                ("overdraft_limit_cents", "500"),
                ("_triad_key", "k"),
            ]),
        )
        .unwrap();
        assert_eq!(
            value,
            serde_json::json!({ "Open": { "owner": "ada", "overdraft_limit_cents": 500 } })
        );
        let command: bank::AccountCommand = serde_json::from_value(value).unwrap();
        assert!(matches!(command, bank::AccountCommand::Open { .. }));
    }

    #[test]
    fn a_documented_unit_enum_is_a_choice() {
        // schemars writes a unit enum whose variants have doc comments as one `const` per
        // variant, sometimes behind a `$ref`.
        let root = serde_json::json!({
            "$defs": {
                "Speed": {
                    "oneOf": [
                        { "type": "string", "const": "Standard", "description": "3 to 5 days" },
                        { "type": "string", "enum": ["Express"], "description": "Next day" }
                    ]
                }
            }
        });
        let speed = field(&root, &serde_json::json!({ "$ref": "#/$defs/Speed" }));
        assert_eq!(
            speed.kind,
            Kind::Choice(vec!["Standard".into(), "Express".into()])
        );
        assert!(!speed.nullable);
        let optional = field(
            &root,
            &serde_json::json!({ "anyOf": [{ "const": "A" }, { "const": "B" }, { "type": "null" }] }),
        );
        assert_eq!(optional.kind, Kind::Choice(vec!["A".into(), "B".into()]));
        assert!(optional.nullable);
        let mixed = field(
            &root,
            &serde_json::json!({ "oneOf": [{ "const": "A" }, { "type": "object" }] }),
        );
        assert!(matches!(mixed.kind, Kind::Unsupported(_)));
    }

    #[test]
    fn booleans_default_to_false_and_empty_optionals_are_null() {
        let mut model = model();
        model.commands.push(triad_core::catalog::CommandModel {
            name: "Flag".into(),
            doc: String::new(),
            emits: Vec::new(),
            errors: Vec::new(),
            scenarios: Vec::new(),
            summary: String::new(),
            route: None,
        });
        model.schemas.as_mut().unwrap().command = serde_json::json!({
            "oneOf": [{
                "type": "object",
                "properties": {
                    "Flag": {
                        "type": "object",
                        "properties": {
                            "notify": { "type": "boolean" },
                            "note": { "anyOf": [{ "type": "string" }, { "type": "null" }] }
                        },
                        "required": ["notify"]
                    }
                },
                "required": ["Flag"]
            }]
        });
        let missing = decode_command(&model, "Flag", &pairs(&[("note", "  ")])).unwrap();
        assert_eq!(
            missing,
            serde_json::json!({ "Flag": { "notify": false, "note": null } })
        );
        let set = decode_command(
            &model,
            "Flag",
            &pairs(&[("notify", "on"), ("note", "later")]),
        )
        .unwrap();
        assert_eq!(
            set,
            serde_json::json!({ "Flag": { "notify": true, "note": "later" } })
        );
        let bad = decode_command(&model, "Flag", &pairs(&[("notify", "maybe")])).unwrap_err();
        assert!(bad.detail.contains("true or false"), "{}", bad.detail);
    }

    #[test]
    fn mistakes_name_the_field_and_suggest_a_fix() {
        let error =
            decode_command(&model(), "Deposit", &pairs(&[("amount_cent", "5")])).unwrap_err();
        assert_eq!(
            error.detail,
            "Account.Deposit has no field `amount_cent`; did you mean `amount_cents`?"
        );
        let error = decode_command(&model(), "Depsit", &[]).unwrap_err();
        assert_eq!(
            error.detail,
            "Account.Depsit is not a declared command; did you mean `Deposit`?"
        );
        let error = decode_command(&model(), "Deposit", &[]).unwrap_err();
        assert_eq!(
            error.detail,
            "Account.Deposit needs field `amount_cents`, but the form did not send it"
        );
        let error =
            decode_command(&model(), "Deposit", &pairs(&[("amount_cents", "ten")])).unwrap_err();
        assert_eq!(
            error.detail,
            "field `amount_cents` of Account.Deposit must be a whole number, got `ten`"
        );
    }

    #[test]
    fn the_form_check_finds_typos_and_missing_inputs() {
        let catalog = bank::app().catalog();
        let id = "a1".to_owned();
        let good = CommandForm::new::<bank::Account>(&id, "Deposit")
            .render(html! { input name="amount_cents"; })
            .into_string();
        assert!(check_forms(&catalog, "test", &good).is_empty());

        let typo = CommandForm::new::<bank::Account>(&id, "Deposit")
            .render(html! { input name="amount"; })
            .into_string();
        let problems: Vec<String> = check_forms(&catalog, "views", &typo)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            problems,
            [
                "views: form for Account.Deposit: input `amount` is not a field of Account.Deposit, \
                 and required field `amount_cents` has no input; was `amount` renamed to `amount_cents`?",
            ]
        );

        let wrong = CommandForm::new::<bank::Account>(&id, "Withdrew")
            .render(html! {})
            .into_string();
        let problems = check_forms(&catalog, "views", &wrong);
        assert_eq!(
            problems[0].message,
            "Account.Withdrew is not a declared command; did you mean `Withdraw`?"
        );
    }

    #[test]
    fn ids_and_urls_are_safe() {
        let form = CommandForm::new::<bank::Account>(&"a b/'c".to_owned(), "Deposit");
        assert_eq!(form.url(), "/accounts/a%20b%2F%27c/commands/Deposit");
        assert_eq!(form.dom_id(), "account-a.20b.2f.27c-deposit");
    }
}
