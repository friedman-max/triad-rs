---
name: triad-web
description: Use when building a server-rendered UI for a triad-rs app with triad-rs-web (Axum + Maud + Datastar) - `cargo triad new --with web`, a `Feature` with a view, `CommandForm` forms that send commands, live pages over SSE, `WebApp::assert_forms`, or a form-contract test failure.
---

# Building a web UI with triad-rs-web

Reference implementations:

- `examples/bank-web` (open, deposit and withdraw, with a live balance);
- the `src/bin/web/` that `cargo triad new <name> --with web` writes.

The full guide is `docs/web.md`.

## The rules

1. **Forms are commands.** A form sends one command. Field names are the command's field names.
   Never add a JSON endpoint for the UI.
2. **The domain does not change for the UI.** The view reads the state. Business rules stay in
   `decide`. To format a value, add a method or a type to the domain crate (for example
   `bank::Money` with `Display`) and call it from the template. Never do arithmetic in a template.
3. **One folder per aggregate:** `features/<plural>/mod.rs` (the `Feature`) and `views.rs` (Maud).
4. **Signals hold UI state only** (an open panel, a busy flag). Domain data travels as HTML.
5. **Keep the form check green.** `WebApp::assert_forms()` runs in a test (generated as
   `every_form_matches_the_model`).
6. **Ask for the whole slice before you change a command.** `cargo triad query ui_for
   Task.Create` lists the views that render its form, their page, `POST` and live routes, and
   the live queries its events reach. It reads `triad.ui.json`, which the generated
   `the_ui_manifest_is_current` test writes; after a UI change run
   `TRIAD_UPDATE=1 cargo test --bin web` and commit the file. "Add a command" means: the rule
   and scenarios, then its form in a view, then `assert_forms` and the manifest.

## Shape

```rust
use triad_web::prelude::*;          // html!, Markup, View, Feature, CommandForm, busy, page, WebApp

pub fn task(view: View<'_, Task>) -> Markup {           // view.id, view.state, view.version
    let create = CommandForm::new::<Task>(view.id, "Create");   // or TaskCommand::CREATE with #[derive(Variants)]
    html! {
        (create.render(html! {
            input name="title" required;                 // name = the command field
            button data-attr:disabled=(busy(&create)) { "Create" }
        }))
    }
}

pub fn feature<S: Store + 'static>() -> Feature<Task, S> {
    Feature::new(task)
        .example("new", Task::default())                 // one example per state that shows other forms
        .example("open", Task { status: Status::Open, ..Task::default() })
}

// main: WebApp::new(runtime).stylesheet(include_str!("app.css")).feature(features::tasks::feature()).build()
```

The crate that writes templates also needs `maud = "0.27"` in `[dependencies]`, because
`html!` expands to `extern crate maud`. `cargo triad doctor` checks this.

## What happens

| Route | Does |
|---|---|
| `GET /tasks/{id}` | The page. The view sits inside a live region |
| `GET /tasks/{id}/live` | SSE. It sends the view again after every change to that aggregate, from any window or process |
| `POST /tasks/{id}/commands/{Variant}` | Decodes the form with the command's JSON Schema, runs the command, and patches the page |

- **On success,** the view is replaced. The form clears and gets a new idempotency key, so a
  double click runs the command once.
- **On a domain error,** the form's error slot shows the error's `Display` text. Debug builds
  add the code and hint.
- **When a form does not decode** (unknown or missing field, bad number), release builds show a
  generic message. Debug builds show what was wrong and suggest a fix.
- **Unit commands** (`Complete`) are a form with only a button.
- **Fields that cannot come from a form:** nested objects and lists. Split them into simple
  fields or separate commands.

## When the form check fails

```text
1 form(s) do not match the model:
  - Task example `new`: form for Task.Create: input `title` is not a field of Task.Create, and required field `heading` has no input; was `title` renamed to `heading`?
```

Rename the input in `views.rs` to the new field name. If a state shows a form that no example
renders, add an `.example(...)` for that state.

## Auth

`Feature::authorize(|headers| -> Result<Ctx, Denied>)` builds the `Ctx` from your session layer.
The default reads the unauthenticated `x-actor` header, the same as triad-http.
`Feature::map_id` scopes ids to a tenant.

## Not built yet

These are planned, not available. Do not use them:

- multipart uploads.

Check `docs/status.md`.
