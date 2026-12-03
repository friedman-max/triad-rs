# tasks — the tutorial's example

This is the finished result of [docs/tutorial.md](../../docs/tutorial.md): a `Task` aggregate (`Create`, `Complete`, `Reopen`) with 5 error codes, 1 invariant and 9 scenarios, registered as `Persistence::StateStored`. **Works today.**

| Crate | Role |
|---|---|
| `tasks` (this one) | Pure domain crate |
| [`tasks-triad`](../tasks-triad) | CLI: `cargo run -q -p tasks-triad -- check --strict` |
| [`tasks-server`](../tasks-server) | HTTP on `127.0.0.1:3000`: in memory, or Postgres when `DATABASE_URL` is set |

```sh
cargo test -p tasks
cargo run -q -p tasks-triad -- check --strict      # 9 scenarios, 0 failed, PASS
cargo run -q -p tasks-server
curl -s -X POST localhost:3000/tasks/t1/commands -d '{"Create":{"title":"Buy milk"}}'
curl -s -X POST localhost:3000/tasks/t1/commands -d '"Complete"'
curl -s localhost:3000/tasks/t1
```

**Verified 2026-12-03:**

- the tests and the gate pass;
- the curl session in tutorial step 9 was run as shown;
- with `DATABASE_URL` pointing at PostgreSQL 17, a task survived a server restart.
