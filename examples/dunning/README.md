# Dunning

A subscription and the process that counts its failed payments.

`Subscription` is event-sourced. `StartTrial` records when the trial ends. `FailPayment` records a provider payment id. `Dunning` is state-stored: the same payment id is a no-op, and the third distinct id emits `Escalated`. A policy turns `PaymentFailed` into `Dunning::NoteFailure` and `Escalated` into `Subscription::Suspend`. The trial end is a timer: `schedule` stores `EndTrial` at `ends_ms`, and `fire_due` runs it when the caller's clock passes that time.

The domain crate has no runtime dependency. The saga, the checkpoint, and the injected clock are `crates/triad-runtime/tests/dunning.rs`. The API is described in [docs/patterns.md](../../docs/patterns.md).

```sh
cargo run -q -p dunning-triad -- check --strict
cargo test -p dunning -p triad-rs-runtime --test dunning
```
