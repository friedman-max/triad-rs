//! `#[derive(Variants)]` and `#[derive(DomainError)]`.

use triad_core::prelude::*;

/// Things that happen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema, Variants)]
#[serde(rename_all = "snake_case")]
enum Happened {
    /// A trial started.
    ///
    /// Only the first paragraph becomes the doc.
    TrialStarted {
        days: u32,
    },
    /// Renamed on the wire.
    #[serde(rename = "paid")]
    PaymentReceived(u64),
    Cancelled,
}

#[derive(Debug, Serialize, JsonSchema, DomainError)]
enum Problem {
    #[triad(code = "sub.too_late", http = 409, hint = "Start a new one.")]
    TooLate,
    #[triad(code = "sub.bad_card")]
    BadCard { last4: String },
    #[triad(code = "sub.unknown", http = 404)]
    Unknown(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for Problem {}

#[test]
fn variant_names_follow_serde() {
    assert_eq!(Happened::NAMES, ["trial_started", "paid", "cancelled"]);
    assert_eq!(Happened::TRIAL_STARTED, "trial_started");
    assert_eq!(Happened::PAYMENT_RECEIVED, "paid");
    let value = Happened::PaymentReceived(3);
    assert_eq!(value.variant(), "paid");
    // The derived name is the name serde writes.
    assert_eq!(
        triad_core::naming::variant_name(&value).as_deref(),
        Some("paid")
    );
    assert_eq!(Happened::Cancelled.variant(), Happened::CANCELLED);
    assert_eq!(Happened::doc("trial_started"), "A trial started.");
    assert_eq!(Happened::doc("cancelled"), "");
    assert_eq!(Happened::doc("missing"), "");
}

#[test]
fn error_codes_and_declarations() {
    assert_eq!(Problem::TooLate.code(), "sub.too_late");
    assert_eq!(
        Problem::BadCard {
            last4: "4242".into()
        }
        .code(),
        Problem::BAD_CARD
    );
    assert_eq!(Problem::Unknown("x".into()).code(), "sub.unknown");
    assert_eq!(
        Problem::CODES,
        ["sub.too_late", "sub.bad_card", "sub.unknown"]
    );
    let decls = Problem::error_decls();
    assert_eq!(decls[0].http, Some(409));
    assert_eq!(decls[0].hint, "Start a new one.");
    assert_eq!(decls[1].http, None);
    assert_eq!(decls[2].http, Some(404));
}

#[test]
fn declaration_helpers_fill_in_without_duplicating() {
    let declaration = Declaration::new()
        .command(CommandDecl::new(Happened::CANCELLED))
        .command(CommandDecl::new(Happened::PAYMENT_RECEIVED).doc("kept"))
        .event(EventDecl::new(Happened::PAYMENT_RECEIVED).version(2))
        .error(ErrorDecl::new(Problem::TOO_LATE).http(410))
        .command_docs_of::<Happened>()
        .events_of::<Happened>()
        .errors_of::<Problem>();
    assert_eq!(declaration.commands[0].doc, "");
    assert_eq!(declaration.commands[1].doc, "kept");
    let events: Vec<_> = declaration
        .events
        .iter()
        .map(|e| (e.name, e.version))
        .collect();
    assert_eq!(
        events,
        [("paid", 2), ("trial_started", 1), ("cancelled", 1)],
        "an explicitly declared event keeps its version and is not added twice"
    );
    assert_eq!(declaration.events[1].doc, "A trial started.");
    let errors: Vec<_> = declaration
        .errors
        .iter()
        .map(|e| (e.code, e.http))
        .collect();
    assert_eq!(
        errors,
        [
            ("sub.too_late", Some(410)),
            ("sub.bad_card", None),
            ("sub.unknown", Some(404))
        ]
    );
}
