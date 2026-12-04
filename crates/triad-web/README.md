# triad-rs-web

Server-rendered UI for triad apps: [Maud](https://maud.lambda.xyz) views, forms that become
commands, and live updates over server-sent events with [Datastar](https://data-star.dev).

```rust
fn account(view: View<'_, Account>) -> Markup {
    html! {
        p { "Balance: " (view.state.balance()) }
        (CommandForm::new::<Account>(view.id, "Deposit").render(html! {
            input name="amount_cents" type="number" min="1" required;
            button { "Deposit" }
        }))
    }
}

let app = WebApp::new(runtime).feature(Feature::new(account)).build();
```

- Forms post with Datastar's form mode. The server decodes the fields with the command's JSON
  Schema from the catalog. `WebApp::check_forms()` in a test catches a form field that no
  longer matches the command.
- Every open page stays live. One task follows the store's log and re-renders each changed
  view once.
- Datastar 1.0.4 is vendored (MIT, checksum tested) and served from the binary.

Guide: [docs/web.md](https://github.com/justhamade/triad-rs/blob/main/docs/web.md).
Decision record: [ADR 0001](https://github.com/justhamade/triad-rs/blob/main/docs/adr/0001-web-adapter-axum-maud-datastar.md).
