# FAQ and troubleshooting

## General

**Is this production-ready?**
0.1.0 is on crates.io and the API is still 0.x. This repository is 0.2.0 and is not published ([upgrading.md](upgrading.md)). Authentication is a hook you supply. Command idempotency keys exist (`Idempotency-Key`). The Docker and AWS examples have never been started or applied. See [status.md](status.md).

**`cargo triad new` tries to fetch a private git repository**
You installed 0.1.0 from crates.io. That `new` writes `git = "https://github.com/justhamade/triad-rs"` and rejects `--version` (exit 2). Replace the two dependency lines with `version = "=0.1.0"` as in the [quickstart](quickstart.md#1-install-and-create-a-project). A binary built from this repository accepts `--version 0.1.0` and writes those lines itself. Do not `cargo add triad-core`.

**`cargo triad add` is an unknown command**
`cargo triad add` is unreleased (0.2.0). On the crates.io 0.1.0 tool the command exits 2. The first line of the output is:

```text
error: unknown command `add`
```

Install the tool and the libraries from git: [unreleased.md](unreleased.md). If the project is pinned to `triad-rs-core` 0.1.0, `add` writes `src/invoice.rs` and then the build exits 101 because `Variants` is not in that crate. Do not mix the two.

**How does this relate to TriadJS?**
It is a sibling, not a port. Both aim for "one model, many outputs" and a shared catalog idea. triad-rs is built around a pure `decide`/`evolve` core; TriadJS is built around HTTP endpoint definitions. See [DESIGN.md §6](../design/DESIGN.md).

**Event-sourced or state-stored?**
Choose per aggregate in `app()`.

- **Event-sourced** when the history is the point: audit trails, money.
- **State-stored** when only the current value matters.

Events go to the outbox either way, and the domain code does not change.

**Where is `#[derive(Model)]`?**
It is planned (M1a). Two smaller derives work today: `#[derive(Variants)]` on command and event enums gives every variant a name constant (`LedgerEvent::RECORDED`), and `#[derive(DomainError)]` puts each error's code, HTTP status and hint on the variant (`#[triad(code = "ledger.full", http = 409, hint = "...")]`). `Declaration::command_docs_of`, `events_of` and `errors_of` then fill the declaration from them, so a rename is a compile error instead of a gate failure. You still list which events and errors each command may produce. See `examples/ledger`.

## Gate and tests

**`command_without_scenario` / `aggregate_without_scenarios`**
Add a scenario. Paste the printed stub, fill it in, and rename it from `TODO…`.

**`error_never_exercised` / `event_never_emitted` only fail in strict mode. Why?**
They are warnings: something is declared but no scenario proves it happens. The CLI's `check` is lenient by default; `check --strict` and `assert_passes` (tests) are strict. Add a scenario per declared error and event.

**`command_error_never_exercised`, even though another command's scenario returns that error**
Coverage is per command. If `Withdraw` declares `account.not_open`, one of **Withdraw's** scenarios must return it.

**`unsupported_representation`**
Your command or event enum uses `#[serde(tag = …)]`, `untagged` or similar. Remove it; only the default external tagging is supported.

**The scenario `source` points at a helper function**
Add `#[track_caller]` to the helper.

**The snapshot test fails after I changed docs or a declaration**
That is intended: the public model changed. Run `TRIAD_UPDATE=1 cargo test -p <app> --test snapshot` and commit the new `triad.model.json` with your change.

**`scripts/check.sh` fails with "must not depend on async runtimes…"**
A domain crate gained tokio, axum or sqlx, possibly through another crate. Move that code into a separate crate and mark it `[package.metadata.triad] role = "adapter"`.

**Postgres tests print `skipped:`**
Set `TRIAD_TEST_DATABASE_URL` (see [testing.md](testing.md#5-postgres-integration-tests-opt-in)). Without it they pass trivially on purpose.

## Running services

**`bank-server` says `store: in-memory`**
`DATABASE_URL` is not set. Data is lost on restart.

**`409 triad.conflict`**
Someone wrote the same id between your load and your save. Reload (`GET`) and resend. The runtime never retries on its own.

**`400 triad.invalid_command`**
The body must be exactly one command in external tagging: `{"Deposit":{"amount_cents":500}}`, or `"Complete"` for a unit command. The `hint` lists the valid commands, and `GET /model` has their schemas.

**`500 triad.undeclared_behaviour` or `triad.invariant_violated`**
This is a bug in the domain: `decide` returned something its declaration does not allow, or it would break an invariant. Nothing was saved. Write a scenario that reproduces it.

**`501 triad.not_configured` on export**
Set `TRIAD_EXPORT_BUCKET`.

**No messages in SQS**
Check each of these:

- `TRIAD_EVENTS_QUEUE_URL` is set (the log says `outbox relay: on`);
- the queue exists (`examples/local-ministack/setup.sh`, which applies the local Terraform);
- `AWS_ENDPOINT_URL` points at Ministack locally.

**The AWS CLI says `InvalidClientTokenId` against Ministack**
AWS CLI v1 ignored `AWS_ENDPOINT_URL` and called real AWS. Use the `awsl` helper from `examples/local-ministack/env.sh`, or pass `--endpoint-url`.

**`bank-server` doesn't build on Rust 1.85**
The AWS SDK needs Rust 1.88+. The core crates still build on 1.85.

## Web UI

**`error[E0463]: can't find crate for maud` on every `html!`**
`html!` expands to `extern crate maud`. Add `maud = "0.27"` to the `[dependencies]` of the crate that writes templates. Cargo uses the same Maud as `triad-rs-web`. `cargo triad doctor` reports this.

**A form shows "This form could not be sent"**
An input does not match the command. In a debug build, the page says which field and suggests the right name. `WebApp::assert_forms()` in a test finds it before a user does ([web.md](web.md#the-form-check)).

**Commands answer `403`**
A command must come from Datastar on the same site: the `Datastar-Request: true` header, and an `Origin` that matches `Host`. A plain HTML form post or a cross-site request is refused. Scripts and tests send that header.

**The browser console says the content security policy blocked a script**
Datastar evaluates `data-*` expressions, so the default policy allows `'unsafe-eval'` and scripts from this origin only (`triad_web::CONTENT_SECURITY_POLICY`). A proxy or a tighter policy that drops either of those stops the page. Do not load the script from a CDN. The file is served by the app.

**The page does not update live**
The store must support `read_all`. `MemoryStore` and `PostgresStore` both do. Behind a proxy, make sure it does not buffer `text/event-stream`. The app sends `x-accel-buffering: no`, which nginx honours.

## Docker and AWS

**Has the Docker setup been tested?**
Yes, once, on 2026-12-06: `make up` built the image and `make demo` succeeded. The transcript is in `examples/docker/README.md`. That run is not in CI. `scripts/check-docs.sh` still checks `docker compose config` and hadolint when those tools are installed.

**Has the Terraform been applied to AWS?**
No. `envs/dev` and `envs/prod` pass `terraform validate`. Their S3 backend is configuration only: no state bucket has been created, and no plan has been run against a real account. `.github/workflows/aws-plan.yml` only plans, and only after Justin sets the OIDC role variable. Read the plan carefully on the first apply. The local directory `examples/aws-deploy/envs/local` is applied to MiniStack by `examples/local-ministack/setup.sh`. That apply cannot target AWS: the endpoint check rejects any host that is not local, and the provider uses the dummy key `test`.

**`terraform destroy` fails on the database**
Deletion protection is on by default. Apply with `-var db_deletion_protection=false` first. See [the teardown steps](../examples/aws-deploy/README.md#teardown).

**Tasks fail to connect to RDS after about a week**
RDS rotated the managed password. Force a new deployment. Rotation handling in the app is planned.
