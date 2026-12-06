//! Given/when/then phrases shared with TriadJS.
//!
//! A phrase that is not in [`TABLE`] fails as `Unrecognized assertion` and the failure lists
//! the table. `<value>` is a quoted string, a number, `true` or `false`.

use serde_json::Value;

/// The phrases a behavior may use, in the order they are documented.
pub const TABLE: &str = "\
command emits <Event>
command is rejected with <code>
event has <path> <value>
state has <path> <value>
response status is <N>
response body has <path> <value>
response body is empty
sends <Input> to <Aggregate> <id>
sends no commands";

/// One parsed phrase.
#[derive(Clone, Debug, PartialEq)]
pub enum Phrase {
    /// `decide` returned this event.
    CommandEmits(String),
    /// The rejection code, full (`account.not_open`) or the part after the dot.
    CommandRejected(String),
    /// A field of the emitted event.
    EventHas { path: String, value: Value },
    /// A field of the state afterwards.
    StateHas { path: String, value: Value },
    /// HTTP status of the route.
    ResponseStatus(u16),
    /// A field of the response body.
    ResponseBodyHas { path: String, value: Value },
    /// The response has no body.
    ResponseBodyEmpty,
    /// A process sent this command.
    Sends {
        input: String,
        aggregate: String,
        id: String,
    },
    /// A process sent nothing.
    SendsNoCommands,
}

/// The HTTP status a phrase asserts, when the phrase is exactly `response status is <N>`.
///
/// A longer phrase such as `response status is 2000` is status 2000, not 200. A phrase the
/// parser does not accept is not a status, so it cannot count as coverage.
pub fn response_status(phrase: &str) -> Option<u16> {
    match parse(phrase) {
        Ok(Phrase::ResponseStatus(status)) => Some(status),
        _ => None,
    }
}

/// Renders a JSON value the way [`parse_value`] reads it back.
pub fn format_phrase_value(value: &Value) -> Option<String> {
    match value {
        Value::Bool(true) => Some("true".to_owned()),
        Value::Bool(false) => Some("false".to_owned()),
        Value::Number(number) => Some(number.to_string()),
        // Escape quotes only. `parse_value` turns `\"` back into `"`. A backslash is
        // stored as itself; escaping it to `\\` would assert two backslashes.
        Value::String(text) => Some(format!("\"{}\"", text.replace('"', "\\\""))),
        _ => None,
    }
}

/// Parses one phrase.
///
/// # Errors
///
/// The phrase is not in [`TABLE`]. The error starts with `Unrecognized assertion` and lists
/// the table.
pub fn parse(input: &str) -> Result<Phrase, String> {
    let text = input.trim();
    let fail = || format!("Unrecognized assertion `{text}`\n{TABLE}");
    if let Some(event) = text.strip_prefix("command emits ") {
        let event = event.trim();
        if is_ident(event) {
            return Ok(Phrase::CommandEmits(event.to_owned()));
        }
        return Err(fail());
    }
    if let Some(code) = text.strip_prefix("command is rejected with ") {
        let code = code.trim();
        if !code.is_empty() && !code.contains(char::is_whitespace) {
            return Ok(Phrase::CommandRejected(code.to_owned()));
        }
        return Err(fail());
    }
    if let Some(rest) = text.strip_prefix("event has ") {
        let (path, value) = split_path_value(rest).ok_or_else(fail)?;
        return Ok(Phrase::EventHas { path, value });
    }
    if let Some(rest) = text.strip_prefix("state has ") {
        let (path, value) = split_path_value(rest).ok_or_else(fail)?;
        return Ok(Phrase::StateHas { path, value });
    }
    if let Some(rest) = text.strip_prefix("response status is ") {
        let status: u16 = rest.trim().parse().map_err(|_| fail())?;
        return Ok(Phrase::ResponseStatus(status));
    }
    if text == "response body is empty" {
        return Ok(Phrase::ResponseBodyEmpty);
    }
    if let Some(rest) = text.strip_prefix("response body has ") {
        let (path, value) = split_path_value(rest).ok_or_else(fail)?;
        return Ok(Phrase::ResponseBodyHas { path, value });
    }
    if text == "sends no commands" {
        return Ok(Phrase::SendsNoCommands);
    }
    if let Some(rest) = text.strip_prefix("sends ") {
        let (input, tail) = rest.split_once(" to ").ok_or_else(fail)?;
        let (aggregate, id) = tail
            .trim()
            .split_once(char::is_whitespace)
            .ok_or_else(fail)?;
        if is_ident(input.trim()) && is_ident(aggregate.trim()) && !id.trim().is_empty() {
            return Ok(Phrase::Sends {
                input: input.trim().to_owned(),
                aggregate: aggregate.trim().to_owned(),
                id: id.trim().to_owned(),
            });
        }
        return Err(fail());
    }
    Err(fail())
}

fn is_ident(text: &str) -> bool {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {
            chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        // `lines.0.qty`: serde_json looks up a numeric segment on an array.
        Some(first) if first.is_ascii_digit() => chars.all(|c| c.is_ascii_digit()),
        _ => false,
    }
}

fn split_path_value(rest: &str) -> Option<(String, Value)> {
    let rest = rest.trim();
    let (path, raw) = rest.split_once(char::is_whitespace)?;
    if !is_path(path) {
        return None;
    }
    Some((path.to_owned(), parse_value(raw.trim())?))
}

fn is_path(text: &str) -> bool {
    !text.is_empty() && text.split('.').all(is_ident)
}

/// `<value>` is `"text"`, a number, `true` or `false`.
pub fn parse_value(raw: &str) -> Option<Value> {
    if raw == "true" {
        return Some(Value::Bool(true));
    }
    if raw == "false" {
        return Some(Value::Bool(false));
    }
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        return Some(Value::String(raw[1..raw.len() - 1].replace("\\\"", "\"")));
    }
    if let Ok(number) = raw.parse::<i64>() {
        return Some(Value::Number(number.into()));
    }
    if let Ok(number) = raw.parse::<u64>() {
        return Some(Value::Number(number.into()));
    }
    None
}

/// The inner payload of an externally tagged event, or the value itself.
pub fn event_payload(value: &Value) -> &Value {
    value
        .as_object()
        .filter(|object| object.len() == 1)
        .and_then(|object| object.values().next())
        .unwrap_or(value)
}

/// The variant name of an externally tagged event.
pub fn event_name(value: &Value) -> Option<&str> {
    value
        .as_object()
        .filter(|object| object.len() == 1)
        .and_then(|object| object.keys().next())
        .map(String::as_str)
}

/// Looks up a dotted path. A missing segment is `None`.
pub fn lookup<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = value;
    for segment in path.split('.') {
        current = if let Ok(index) = segment.parse::<usize>() {
            current.get(index)
        } else {
            current.get(segment)
        }?;
    }
    Some(current)
}

/// Numeric values match by number, so `50` and `50.0` are the same phrase value.
pub fn values_match(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Number(left), Value::Number(right)) => {
            left.as_i64() == right.as_i64() && left.as_i64().is_some()
                || left.as_u64() == right.as_u64() && left.as_u64().is_some()
                || left.as_f64() == right.as_f64()
        }
        _ => actual == expected,
    }
}

/// A rejection code matches the full code or the part after the dot.
pub fn code_matches(actual: &str, expected: &str) -> bool {
    actual == expected
        || actual
            .rsplit_once('.')
            .is_some_and(|(_, tail)| tail == expected)
}

/// Checks command, event and state phrases against a domain result.
///
/// `response …` phrases are checked against `response`, which is the status and body the route
/// would return (or did return).
pub fn check_outcome(
    phrases: &[String],
    events: &[Value],
    state: &Value,
    error: Option<&str>,
    response: Option<(u16, &Value)>,
) -> Vec<String> {
    let mut failures = Vec::new();
    for phrase in phrases {
        let parsed = match parse(phrase) {
            Ok(parsed) => parsed,
            Err(error) => {
                failures.push(error);
                continue;
            }
        };
        match parsed {
            Phrase::CommandEmits(name) => match error {
                Some(code) => failures.push(format!(
                    "`{phrase}` failed: decide rejected the command with `{code}`"
                )),
                None => {
                    let found = events
                        .iter()
                        .any(|event| event_name(event) == Some(name.as_str()));
                    if !found {
                        failures.push(format!("`{phrase}` failed: decide did not emit `{name}`"));
                    }
                }
            },
            Phrase::CommandRejected(code) => match error {
                None => failures.push(format!(
                    "`{phrase}` failed: decide emitted events instead of rejecting"
                )),
                Some(actual) if !code_matches(actual, &code) => failures.push(format!(
                    "`{phrase}` failed: decide rejected with `{actual}`"
                )),
                Some(_) => {}
            },
            Phrase::EventHas { path, value } => match error {
                Some(code) => failures.push(format!(
                    "`{phrase}` failed: decide rejected the command with `{code}`"
                )),
                None => {
                    let payload = events.first().map(event_payload);
                    match payload.and_then(|payload| lookup(payload, &path)) {
                        Some(actual) if values_match(actual, &value) => {}
                        Some(actual) => {
                            failures.push(format!("`{phrase}` failed: `{path}` was {actual}"))
                        }
                        None => {
                            failures.push(format!("`{phrase}` failed: no `{path}` on the event"))
                        }
                    }
                }
            },
            Phrase::StateHas { path, value } => match error {
                Some(code) => failures.push(format!(
                    "`{phrase}` failed: decide rejected the command with `{code}`"
                )),
                None => match lookup(state, &path) {
                    Some(actual) if values_match(actual, &value) => {}
                    Some(actual) => {
                        failures.push(format!("`{phrase}` failed: `{path}` was {actual}"))
                    }
                    None => failures.push(format!("`{phrase}` failed: no `{path}` on the state")),
                },
            },
            Phrase::ResponseStatus(status) => match response {
                Some((actual, _)) if actual == status => {}
                Some((actual, _)) => {
                    failures.push(format!("`{phrase}` failed: response status was {actual}"))
                }
                None => failures.push(format!("`{phrase}` failed: this behavior has no response")),
            },
            Phrase::ResponseBodyHas { path, value } => match response {
                Some((_, body)) => match lookup(body, &path) {
                    Some(actual) if values_match(actual, &value) => {}
                    Some(actual) => {
                        failures.push(format!("`{phrase}` failed: `{path}` was {actual}"))
                    }
                    None => failures.push(format!("`{phrase}` failed: no `{path}` in the body")),
                },
                None => failures.push(format!("`{phrase}` failed: this behavior has no response")),
            },
            Phrase::ResponseBodyEmpty => match response {
                Some((_, Value::Null)) => {}
                Some((_, body)) if body.as_object().is_some_and(|object| object.is_empty()) => {}
                Some((_, body)) => failures.push(format!("`{phrase}` failed: body was {body}")),
                None => failures.push(format!("`{phrase}` failed: this behavior has no response")),
            },
            Phrase::Sends { .. } | Phrase::SendsNoCommands => failures.push(format!(
                "`{phrase}` is a process phrase; put it on a process behavior"
            )),
        }
    }
    failures
}

/// Checks the commands a process sent.
pub fn check_sends(phrases: &[String], sent: &[(String, String, String)]) -> Vec<String> {
    let mut failures = Vec::new();
    for phrase in phrases {
        let parsed = match parse(phrase) {
            Ok(parsed) => parsed,
            Err(error) => {
                failures.push(error);
                continue;
            }
        };
        match parsed {
            Phrase::SendsNoCommands => {
                if !sent.is_empty() {
                    failures.push(format!("`{phrase}` failed: the process sent {sent:?}"));
                }
            }
            Phrase::Sends {
                input,
                aggregate,
                id,
            } => {
                let found = sent.iter().any(|(command, agg, stream)| {
                    command == &input && agg == &aggregate && stream == &id
                });
                if !found {
                    failures.push(format!("`{phrase}` failed: the process sent {sent:?}"));
                }
            }
            _ => failures.push(format!(
                "`{phrase}` is not a process phrase; process behaviors use `sends …`"
            )),
        }
    }
    failures
}

/// Checks `response …` phrases against an HTTP result. Other phrases are reported as
/// not applicable.
pub fn check_http(phrases: &[String], status: u16, body: &Value) -> Vec<String> {
    check_outcome(phrases, &[], &Value::Null, None, Some((status, body)))
}

/// The status and problem body a declared rejection produces.
pub fn problem_body(code: &str, status: u16, hint: &str) -> Value {
    serde_json::json!({
        "type": "about:blank",
        "title": title_for(status),
        "status": status,
        "code": code,
        "detail": hint,
        "hint": hint,
    })
}

fn title_for(status: u16) -> &'static str {
    match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

/// HTTP status declared for `code`, or 500 when the rejection was not declared.
pub fn status_for<'a>(code: &str, rejections: &'a [(String, u16, String)]) -> (u16, &'a str) {
    rejections
        .iter()
        .find(|(candidate, _, _)| candidate == code)
        .map(|(_, status, hint)| (*status, hint.as_str()))
        .unwrap_or((500, "undeclared rejection"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_the_documented_table() {
        assert_eq!(
            parse("command emits MoneyWithdrawn").unwrap(),
            Phrase::CommandEmits("MoneyWithdrawn".into())
        );
        assert_eq!(
            parse("command is rejected with insufficient_funds").unwrap(),
            Phrase::CommandRejected("insufficient_funds".into())
        );
        assert_eq!(
            parse("event has balance_after_cents -70").unwrap(),
            Phrase::EventHas {
                path: "balance_after_cents".into(),
                value: json!(-70)
            }
        );
        assert_eq!(
            parse("state has balance_cents -70").unwrap(),
            Phrase::StateHas {
                path: "balance_cents".into(),
                value: json!(-70)
            }
        );
        assert_eq!(
            parse("response status is 422").unwrap(),
            Phrase::ResponseStatus(422)
        );
        assert_eq!(
            parse(r#"response body has code "account.insufficient_funds""#).unwrap(),
            Phrase::ResponseBodyHas {
                path: "code".into(),
                value: json!("account.insufficient_funds")
            }
        );
        assert_eq!(
            parse("response body is empty").unwrap(),
            Phrase::ResponseBodyEmpty
        );
        assert_eq!(
            parse("sends FlagForReview to Account acc-1").unwrap(),
            Phrase::Sends {
                input: "FlagForReview".into(),
                aggregate: "Account".into(),
                id: "acc-1".into()
            }
        );
        assert_eq!(parse("sends no commands").unwrap(), Phrase::SendsNoCommands);
    }

    #[test]
    fn an_unknown_phrase_lists_the_table() {
        let error = parse("the sky is green").unwrap_err();
        assert!(error.starts_with("Unrecognized assertion"));
        assert!(error.contains("command emits <Event>"));
        assert!(error.contains("sends no commands"));
    }

    #[test]
    fn a_longer_status_is_not_a_shorter_one() {
        assert_eq!(response_status("response status is 200"), Some(200));
        assert_eq!(response_status("response status is 2000"), Some(2000));
        assert_eq!(response_status("response status is 200 extra"), None);
        assert_eq!(
            response_status("note: response status is 200 eventually"),
            None
        );
    }

    #[test]
    fn a_field_value_round_trips_through_the_phrase() {
        let phrase = format!(
            "event has balance_after_cents {}",
            format_phrase_value(&json!(-70)).unwrap()
        );
        assert_eq!(
            parse(&phrase).unwrap(),
            Phrase::EventHas {
                path: "balance_after_cents".into(),
                value: json!(-70)
            }
        );
        for text in ["a\\b", "say \"hi\"", "a\\\"b", "plain"] {
            let rendered = format_phrase_value(&json!(text)).unwrap();
            assert_eq!(
                parse_value(&rendered),
                Some(json!(text)),
                "phrase value {rendered}"
            );
            let phrase = format!("event has note {rendered}");
            assert_eq!(
                parse(&phrase).unwrap(),
                Phrase::EventHas {
                    path: "note".into(),
                    value: json!(text)
                }
            );
        }
    }

    #[test]
    fn a_rejection_code_matches_the_suffix() {
        assert!(code_matches(
            "account.insufficient_funds",
            "insufficient_funds"
        ));
        assert!(code_matches(
            "account.insufficient_funds",
            "account.insufficient_funds"
        ));
        assert!(!code_matches("account.not_open", "insufficient_funds"));
    }
}
