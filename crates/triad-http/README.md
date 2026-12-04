# triad-rs-http

The library is imported as `triad_http`.

axum routes for triad aggregates (`POST /{base}/{id}/commands`, `GET /{base}/{id}`, `GET /model`, `GET /openapi.json`) with `application/problem+json` errors.

```rust,ignore
let app = triad_http::Api::new(runtime)
    .aggregate::<Account>()   // /accounts/{id}/commands, /accounts/{id}
    .dev_dashboard()          // /_triad, for local development only
    .build();
```

Part of [triad-rs](https://github.com/justhamade/triad-rs), a pre-release Rust framework where one domain model is the spec, the tests and the AI's context. See the [quickstart](https://github.com/justhamade/triad-rs/blob/main/docs/quickstart.md) and [docs/status.md](https://github.com/justhamade/triad-rs/blob/main/docs/status.md) for what works today.

License: MIT.
