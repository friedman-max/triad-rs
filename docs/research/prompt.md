You are a senior framework architect. This is a design exploration only: do not write files or run commands; answer in text.

Context: I'm the author of TriadJS, an open-source TypeScript framework where the API spec, implementation, validation and tests are one declarative source of truth (it generates runtime validation, static types, OpenAPI 3.1, AsyncAPI 3.0, executable BDD scenarios, Gherkin, typed frontend hooks and Drizzle schemas).

Question: If we were to design the perfect backend framework in Rust (or another language as low-level and performant as Rust) that is the best possible fit for AI coding agents, what would it look like? It must be very easy for an AI to use and understand, and give the AI context as part of the framework itself, without needing separate documentation.

Constraints and preferences:
- Use cases: HTTP/REST APIs, event-driven services (queues, streams) and real-time channels.
- Architecture: incorporate domain-driven design; support event sourcing and CQRS, but pluggable per aggregate (event-sourced or state-based).
- Context for AI: a built-in introspection command that dumps the whole domain model as JSON (types, invariants, commands, events, routes, scenarios, coverage).
- Testing: very easy to test. Ideas: BDD given/when/then scenarios as the spec, event-based tests (given events, when command, then events), property tests and deterministic simulation.
- Context, testing and documentation are built together from one source of truth.
- Definition style is undecided (derive/attribute macros, a separate spec language compiling to Rust, or plain traits and types). Recommend one and justify it.
- I'm only exploring the design for now; this is not a commitment to build it.

Please give:
1. Your recommended overall design and the key principles behind it.
2. A concrete code sketch of one small aggregate (for example a bank account) showing the definition, a command, events, an invariant, an HTTP route and a scenario test.
3. What the introspection JSON would contain, with a short example.
4. How the testing story works end to end.
5. The biggest risks and tradeoffs (compile times, macro ergonomics, async model, ecosystem) and how you'd mitigate them.
6. What you would deliberately leave out.
7. Any questions you would ask me before building it.

Be opinionated and specific. Keep it under about 1,500 words plus code.
