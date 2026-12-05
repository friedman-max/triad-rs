# triad-rs-http

The library is imported as `triad_http`.

axum routes for triad aggregates (`POST /{base}/{id}/commands`, `GET /{base}/{id}`, `GET /model`, `GET /openapi.json`) with `application/problem+json` errors.

```rust,ignore
let app = triad_http::Api::new(runtime)
    .aggregate::<Account>()   // /accounts/{id}/commands, /accounts/{id}
    .dev_dashboard()          // /_triad, for local development only
    .build();
```

Part of triad-rs. 0.1.0 is on crates.io (`aggregate_routes`, `GET /model`, problem+json). This repository is 0.2.0 and is not published. `Api`, OpenAPI and the dev dashboard are unreleased (0.2.0). The source repository is private.

License: MIT.
