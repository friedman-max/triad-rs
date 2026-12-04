# Infrastructure from code for TriadJS and an AI-first Rust framework

**Research date:** 2 Dec 2026, America/Los_Angeles (PT, UTC-8).  
**Question:** Can TriadJS and/or the proposed Rust framework declare infrastructure in application code the way Encore does, and should the local dev stack include [Ministack](https://github.com/ministackorg/ministack) or the official [AWS Emulator](https://github.com/aws/aws-emulator)? Also: can the Rust web server (and local stack) be bundled as one low-level thing, possibly using [youki](https://github.com/youki-dev/youki)?

**Method:** Official repos and docs, plus a `git pull` of `/home/box/triadjs` (already up to date with `origin/main`; no files there were modified). Star counts and last-commit dates are from the GitHub API as of this check; times converted from UTC to PT. I did not invent repos, stats, or quotes.

**Short answer:** Yes — declare infra in the Triad definition, include it in the introspection JSON, and have `triad dev` wire a local stack. Do **not** become Encore Cloud (no auto-provisioning into the customer's AWS account in v1). For local AWS APIs, **Ministack is the better default** for `triad dev` (MIT, no account, persistence, Terraform-compatible, fast startup). Use **AWS Emulator** as the official, fidelity-scored option — especially for in-process Rust tests — with clear eyes on its limits (in-memory only, no IAM policy evaluation, one account/region per process, telemetry on by default). Do **not** default to LocalStack anymore: the public GitHub repo was archived 23 Mar 2026, and current releases require an auth token; the free Hobby plan is for non-commercial use.

On bundling: ship the **app** as a static musl binary in a scratch or distroless image. That is enough and worth doing. Embedding **youki** so `triad dev` is a custom container runtime that also boots Postgres and the emulator is **not** worth it first. youki is a real, embeddable Rust OCI runtime (CNCF Sandbox, `libcontainer` crate), but it is **Linux-only** (kernel ≥ 5.3). On macOS/Windows you still need a VM (Docker Desktop, Colima, Lima, Podman Machine). Encore's precedent is the right one: run the app natively, start Postgres with Docker/Podman, start the emulator as a process or container, and have the CLI wire endpoints. A process supervisor plus a generated Compose file is "one thing" from the developer's point of view without writing a container engine.

---

## 1. Ministack (`ministackorg/ministack`)

- **Link:** https://github.com/ministackorg/ministack — docs: https://ministack.org — https://ministack.org/docs/services/
- **Maturity:** 5,192 stars; created 24 Mar 2026; last default-branch commit 2 Dec 2026, 4:18 PM PT; **MIT**. Not archived. Actively maintained. Positions itself as a free LocalStack alternative after LocalStack's paid/auth changes.

**What it is:** A local AWS API emulator on a **single port (4566)**. Drop-in with AWS CLI, any SDK (`endpoint_url=http://localhost:4566`), Terraform, CDK, and Pulumi. No account, no API key.

**How it runs:** `pip install ministack && ministack`, or `docker run -p 4566:4566 ministackorg/ministack`, or `docker compose up`. A `:full` image adds DuckDB (Athena) and native Postgres/MySQL drivers. Mounting `/var/run/docker.sock` enables "real infrastructure" (RDS containers, ElastiCache Redis, ECS tasks, Lambda in Docker, optional EKS/k3s). Official Testcontainers modules exist under `Testcontainers/` (Java, Go, Python, .NET). They claim **startup under 2 seconds**, a small image (~270 MB / ~110 MB slim vs ~360 MB full), and ~30 MB RAM idle (their comparison, not independently re-measured here).

**Services:** 60+ services. Core coverage is broad: S3, DynamoDB, SQS, SNS, Lambda, IAM/STS, Secrets Manager, SSM, CloudFormation, CloudWatch/Logs, EventBridge (+ Scheduler, Pipes), Step Functions, Kinesis, Firehose, API Gateway, etc. Some paths use **real** engines (RDS Postgres/MySQL, Redis, DuckDB Athena, Docker ECS/Lambda). Others are control-plane or partial (their own catalog says "10 fully featured, 45+ partial / by-design gaps"; see https://ministack.org/docs/limitations). S3 and Aurora DSQL were **not yet region-isolated** as of the README I read; IAM/STS are global (correct). Fidelity is documented per service, not scored the way AWS Emulator scores it against live AWS.

**Pointing apps at it:**
```bash
export AWS_ENDPOINT_URL=http://localhost:4566
# or per-client endpoint_url / SDK config
aws --endpoint-url=http://localhost:4566 sts get-caller-identity
```
Also accepts LocalStack-style health URLs (`/_localstack/health`). Multi-tenancy: a 12-digit access key becomes the account ID. Multi-region state isolation since 1.4.0 for most services.

**Persistence:** Default is in-process/ephemeral. `PERSIST_STATE=1` plus `STATE_DIR` writes state on shutdown and reloads on startup (atomic write-to-tmp then rename). They list persistence for "all services" including S3, DynamoDB, SQS, SNS, Lambda, RDS, Kinesis, EventBridge, etc. S3 also has `S3_PERSIST=1` for objects on disk.

**CI:** Designed for it: `POST /_ministack/reset` (optional `?init=1` to re-run init scripts) wipes state without restarting. No auth token. Init scripts via `boot.d` / `ready.d`.

**Licensing / constraints:** MIT, "free forever," no signup. No commercial restriction in the license text I read.

**Limits:** Not a byte-for-byte AWS clone; many services are partial. "Real" RDS/ECS/EKS need Docker socket and are heavier. Lambda default executor is local; Docker executor needs the socket. Do not treat it as a security test bed (IAM can be enforced with `AUTH=true`, but this is still an emulator). Community project, not AWS.

---

## 2. AWS Emulator (`aws/aws-emulator`) — official, URL is correct

- **Link:** https://github.com/aws/aws-emulator — docs: https://docs.aws.amazon.com/emulator/latest/userguide/what-is-service.html — announcement: https://aws.amazon.com/blogs/aws/test-your-applications-against-aws-locally-with-aws-emulator/ (11 Nov 2026)
- **Maturity:** 10,391 stars; created 11 Sep 2026; last default-branch commit 2 Dec 2026, 6:10 PM PT; latest release I saw **v1.0.1031** (2 Dec 2026, 8:43 PM PT). License: **CC0-1.0** for the emulator, **Apache-2.0** for `vendor/`. Not archived. Implemented in **Rust**. Official AWS project. They do **not** accept pull requests; README says AI agents keep it up to date, with updates many times a day.

**What it is:** A local program that serves AWS APIs so CLI, SDKs, and coding agents talk to your machine, not to AWS. **No AWS account, no extra service fee.** For building and testing only — not production, and **not for testing security**.

**How it runs:**
- **Linux:** native RPM/Debian package, `aws-emulator` on PATH (`/opt/aws-emulator/`).
- **macOS / Windows:** run in **Docker**; AWS does **not** publish a prebuilt image — you build from their Dockerfile that installs the Linux package.
- **Rust tests (embedded mode):** add as a dev-dependency; run **in-process**, one isolated instance per test, by passing the emulator's HTTP client into the AWS SDK for Rust. No endpoint URL. First `cargo test` compiles many service crates (they warn of a large `target/`, even "at least 100 GB" for a full from-source debug build of every service). Incremental builds are much smaller.

**Endpoint:** HTTPS on `127.0.0.1:9297` with a self-signed cert. On start it writes keys, config, and `ca.pem` to `~/.aws/emulator/9297/`. Point the SDK with:
```bash
export AWS_ENDPOINT_URL=https://127.0.0.1:9297
export AWS_SHARED_CREDENTIALS_FILE=~/.aws/emulator/9297/emulator_credentials
export AWS_CONFIG_FILE=~/.aws/emulator/9297/config
export AWS_CA_BUNDLE=~/.aws/emulator/9297/ca.pem   # Node needs NODE_EXTRA_CA_CERTS; Rust needs SSL_CERT_FILE
export AWS_EC2_METADATA_DISABLED=true
export AWS_DISABLE_HOST_PREFIX_INJECTION=true
export AWS_REGION=us-east-1
unset AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN AWS_PROFILE
```
Health: `curl --cacert ~/.aws/emulator/9297/ca.pem https://127.0.0.1:9297/__admin/health`. `sts get-caller-identity` should show account `000000000000`. Keep `127.0.0.1` (not `localhost`) or some SDKs will use S3 virtual-hosted buckets and miss the emulator. S3 Control host-prefix injection cannot be disabled, so **S3 Control requests do not reach the emulator**. `--auth off` disables SigV4 (they warn about this).

**Services and fidelity:** Built from official AWS API (Smithy) models. Unimplemented operations return **HTTP 501 `NotImplemented`**. Fidelity is measured with tests verified against **real AWS** (`us-west-2`, global services in `us-east-1`) and published per release as "k of n" on the releases page. Test suite: https://github.com/aws/aws-emulator-evaluation-suite (71 stars, CC0-1.0). Official docs: the emulator is **closest on control-plane** (create/describe/update/delete). **Data-plane and IaC (CloudFormation, Terraform, CDK) fidelity varies by service.** I am not pasting a stale per-service score here; check the current release.

**Persistence:** **In memory only.** Official limitation: "the emulator deletes all resources when it stops." There is no supported disk volume. They recommend starting it for a test run and stopping it (or `--idle-timeout`). A persistence feature request exists (issue #20); it is not a shipped feature.

**Other official limits:** Does **not** evaluate IAM / resource policies the way AWS does (a request AWS would deny may succeed). **One Region and one account per process** (it accepts any Region/account in the request but does not isolate them; run a second emulator on another port to test two regions). Not tested for long-running use or load. **Telemetry is on by default** (anonymous usage/errors, not request bodies or credentials); turn off with `aws-emulator --telemetry off`, `EMULATOR_TELEMETRY=off`, `config.toml`, or embedded `Telemetry::Off`. If Triad shells this, default it **off** or document the opt-out clearly.

**CI:** Supported, no AWS account. Use the package or a self-built Docker image; wait on `/__admin/health`; unset real credentials.

**vs Ministack (honest):** AWS Emulator is the one you want when "does this match AWS?" must be answerable with published scores, and when Rust tests can embed it. Ministack is the one you want for `triad dev`: HTTP (no cert dance), persistence, Terraform apply against the local endpoint, reset API, multi-account/region, real Postgres/Redis sidecars, no telemetry, MIT, startup they claim under 2 seconds. Use both on the fidelity ladder, not as aliases.

---

## 3. LocalStack and other emulators

### LocalStack (`localstack/localstack`)

- **Link:** https://github.com/localstack/localstack — 65,099 stars; **archived and read-only** as of **23 Mar 2026** (last commit 23 Mar 2026, 1:51 AM PT). Historical license was Apache-2.0 plus EULA; GitHub SPDX is `Other`.
- **2026 change (verified from LocalStack's own blog/docs):** development moved to a **single image**. As of 2026.03.0, **an account and auth token are required**, including in CI (`LOCALSTACK_AUTH_TOKEN`). The **Hobby** plan is **free for non-commercial use** and is described as equivalent to the old community image. Commercial local/CI use needs **Base / Ultimate / Enterprise** (or an approved OSS/student license). See https://blog.localstack.cloud/localstack-single-image-next-steps/ and https://docs.localstack.cloud/aws/licensing/.
- **Implication for Triad:** a LocalStack default would impose signup on every developer and a paid plan on commercial CI. That is a bad default for an open-source framework.

### Floci (`floci-io/floci`)

- **Link:** https://github.com/floci-io/floci — 32,296 stars; created 18 Feb 2026; last commit 2 Dec 2026, 8:29 PM PT; **MIT**; https://floci.io/floci/
- Another "no account, no auth token" LocalStack-style emulator on **port 4566**, Docker Compose or a native `floci-aws` binary, `floci start` / `eval $(floci env)`. They also have Azure/GCP/OCI sibling emulators. I did **not** audit per-service fidelity as deeply as Ministack or AWS Emulator. Treat it as a serious MIT alternative in the same niche as Ministack, not as the primary recommendation unless you later compare coverage for the exact APIs Triad uses.

### moto, DynamoDB Local, MinIO, ElasticMQ, Testcontainers

| Tool | Link | Stars | Last commit (PT) | License | Notes |
|---|---|---:|---|---|---|
| moto | https://github.com/getmoto/moto | 8,764 | 1 Dec 2026, 1:55 AM | Apache-2.0 | In-process **Python** AWS mocks. Excellent for Python unit tests; not a natural host for a TypeScript or Rust app. |
| DynamoDB Local | Official docs: https://docs.aws.amazon.com/amazondynamodb/latest/developerguide/DynamoDBLocal.DownloadingAndRunning.html — Docker: `amazon/dynamodb-local` | n/a (no `aws/dynamodb-local` GitHub repo; that URL **does not exist**) | Image still published (docs mention 3.3.2, 15 Oct 2026) | AWS's own local | Official per-service emulator, port 8000. Use if DynamoDB is the only AWS API you need. |
| MinIO | https://github.com/minio/minio | 61,305 | last default-branch commit 12 Feb 2026, 12:18 PM (later `pushedAt` 24 Apr 2026, 10:54 AM) | AGPLv3 | **Repo is archived.** README (when I read the current tree) says the community edition is **source-only** (no official prebuilt binaries). AGPL is also a product constraint. Do not make it the default S3 stand-in. |
| ElasticMQ | https://github.com/softwaremill/elasticmq | 2,968 | 2 Dec 2026, 5:37 AM | Apache-2.0 | In-memory (optional persist) **SQS-compatible** queue; standalone or embedded (JVM). Good thin SQS fake. |
| Testcontainers Node | https://github.com/testcontainers/testcontainers-node | 2,652 | 30 Nov 2026, 11:23 AM | MIT | Throwaway Docker services in JS/TS tests. |
| Testcontainers Rust | https://github.com/testcontainers/testcontainers-rs | 1,146 | 25 Oct 2026, 12:28 PM | Apache-2.0 | Same idea for Rust. |

**Per-service Docker** (Postgres official image, ElasticMQ, DynamoDB Local, etc.) is still the right move when you need **one real engine** (especially PostgreSQL for Drizzle) rather than a wide AWS facade.

---

## 4. How Encore does infra-from-code — and peers

### Encore (`encoredev/encore`)

- **Link:** https://github.com/encoredev/encore — 12,766 stars; last commit 2 Dec 2026, 1:46 AM PT; **MPL-2.0**. Docs: https://encore.dev/docs

**Primitives declared in application code** (TypeScript or Go): services/APIs, `SQLDatabase`, Pub/Sub `Topic` (+ subscribers), object `Bucket`, cache (Redis), `CronJob`, secrets. Example from their README:

```typescript
import { SQLDatabase } from "encore.dev/storage/sqldb";
import { Topic } from "encore.dev/pubsub";
import { Bucket } from "encore.dev/storage/objects";

const db = new SQLDatabase("users", { migrations: "./migrations" });
const signups = new Topic<SignupEvent>("signups", { deliveryGuarantee: "at-least-once" });
const avatars = new Bucket("avatars", { versioned: true });
```

**Static analysis:** the CLI/parser builds an **application model** (services, endpoints, schemas, infra resources, dependencies). That model drives docs, the service catalog, tracing, clients, local infra, and deploy diffs.

**Local (`encore run`):** starts the **app natively** (not in Docker). **Postgres comes up in Docker** (`encoredotdev/postgres`, named volume, migrations applied). Pub/Sub and cache are **in-memory**; object storage is **local disk**. Cron is **not** fired locally (you trigger the endpoint from the dashboard). `encore test` uses a separate, faster Postgres cluster (tmpfs, `fsync=off`). Requires a Docker daemon if the app uses SQL. Local dashboard + traces. Multiple namespaces so branches/agents don't share state.

**Deploy:** Encore Cloud can provision in **your** AWS or GCP account (RDS/Cloud SQL, SNS+SQS or Pub/Sub, S3/GCS, ElastiCache/Memorystore, secret managers, Fargate/EKS or Cloud Run/GKE). Env-specific capacity lives in the platform, not in the resource declaration. You can also use the SDK locally and manage prod IaC yourself.

**MCP:** `encore mcp start` exposes databases (schema + query), traces, Pub/Sub, buckets, cron, and the app model to coding agents.

**Limits / lock-in:** The win is one declaration for local and prod. The cost is coupling to Encore's parser, local daemon, and (if you use it) their cloud provisioner. Cron is platform-scheduled. You do not get a checked-in Terraform plan unless you opt out of their provisioner. Local Pub/Sub/cache are not production-shaped. This is the gold standard for *developer experience*, and the trap if Triad tries to also become a cloud control plane.

### Similar approaches (verified status)

| Tool | Link | Stars | Last commit (PT) | License | Status / lesson |
|---|---|---:|---|---|---|
| SST (Ion / v3–v4) | https://github.com/anomalyco/sst (canonical; was sst/sst) | 26,484 | 10 Nov 2026, 8:03 AM; release **v4.17.2** 8 Oct 2026, 8:14 AM | MIT | TypeScript `sst.config.ts` + `sst dev`; provisions via Pulumi/Terraform. Still receiving commits and v4 releases. Some 2026 reporting described a shift of *new* energy to OpenCode; I am **not** treating "maintenance mode" as an official repo state — the GitHub activity is real. Closest TS deploy DX if you want generated/explicit AWS components without Encore Cloud. |
| Nitric | https://github.com/nitrictech/nitric | 2,017 | 17 Oct 2026, 2:20 AM | Apache-2.0 | Multi-language IfC; **generates Pulumi or Terraform**. Best "don't own the provisioner" peer. |
| Wing | https://github.com/winglang/wing | 5,405 | 7 Oct 2026, 4:56 AM | custom (`Other` on GitHub) | Cloud language unifying infra + runtime. Quieter than Encore; a new language is a hard sell for AI authors. |
| Klotho | https://github.com/klothoplatform/klotho | 1,144 | 21 Jan 2026, 2:56 PM | Apache-2.0 | Annotation → generated IaC. Not archived, but **quiet for most of 2026**. Do not depend on it. |
| Architect | https://github.com/architect/architect | 2,635 | 4 Sep 2026, 10:42 AM | Apache-2.0 | Concise AWS serverless (`app.arc`). Alive but narrower than Encore. |
| Shuttle | https://github.com/shuttle-hq/shuttle | 6,898 | last commit 18 Dec 2025; **archived** | Apache-2.0 | Rust IfC (`#[shuttle_runtime::main]`). **The hosted platform ceased operations in Jan 2026** (official shutdown docs). Do not build on Shuttle. |
| Ampt | — | — | — | — | I did not find a current official repo worth recommending; treat as unverified / inactive for this report. |
| Pulumi / AWS CDK / Serverless Framework | well-known IaC | — | active | various | IaC, not IfC: a second codebase. Still the right **codegen target**. |
| Deno / Cloudflare bindings | — | — | — | — | Platform bindings (D1, R2, Queues, KV). Triad already runs on Deno/Workers via `@triadjs/hono` and `examples/supabase-edge`. Different cloud, useful but not an AWS local stack. |
| Temporal / Restate | covered in earlier research | — | active | MIT / BSL 1.1 | Local dev servers for durable execution, not general AWS emulation. |
| Dapr | https://github.com/dapr/dapr | 26,236 | 2 Dec 2026, 7:24 PM | Apache-2.0 | Sidecar building blocks (pub/sub, state, bindings). Another "app talks to abstracts; runtime is swappable" model. |
| Spin | https://github.com/spinframework/spin | 6,589 | 2 Dec 2026, 9:06 AM | Apache-2.0 | Wasm serverless (was fermyon/spin). Not a Postgres/AWS emulator host. |
| cargo-lambda | https://github.com/cargo-lambda/cargo-lambda | 929 | 10 Nov 2026, 11:39 AM | MIT | `cargo lambda` watch/build/deploy for Rust Lambdas. Complements, does not replace, an emulator. |
| aws-sdk-rust | https://github.com/awslabs/aws-sdk-rust | 3,356 | 2 Dec 2026, 8:38 AM | Apache-2.0 | Supports custom endpoints / HTTP clients — this is how you point at Ministack (`endpoint_url`) or embed AWS Emulator's client. |

**Lesson:** The IfC tools that aged well either (a) provision into *your* account (Encore) or (b) **emit ordinary IaC** (Nitric, SST). Platform-hosted IfC (Shuttle) can disappear. Triad should take path (b).

---

## 5. What TriadJS already has (repo at `/home/box/triadjs`, `git pull` was already up to date)

Triad's north star is already "one TypeScript definition → validation, types, OpenAPI, AsyncAPI, BDD tests, Gherkin, frontend hooks, Drizzle schemas." Packages include `@triadjs/core`, adapters (`express`, `fastify`, `hono`, **`lambda`**), `@triadjs/drizzle`, `@triadjs/channel-client`, `@triadjs/cli`, `@triadjs/test-runner`, plus jwt/logging/metrics/otel/openapi/asyncapi/forms/frontend clients.

**Already there:**
- **HTTP + Lambda:** `@triadjs/lambda` wraps a router for API Gateway v1/v2, Function URLs, and ALB. No channels on Lambda (documented). Deployment is a **cookbook** (`docs/guides/deploying-to-aws.md`) with hand-written SAM/CDK/CLI snippets — **not generated from the definition**.
- **Database:** `@triadjs/drizzle` + `triad db generate` / `triad db migrate` emit Drizzle tables from `.storage()` hints on models (sqlite/postgres/mysql). You still bring `DATABASE_URL` yourself. Docs are explicit: API contract and storage contract are different on purpose.
- **Channels:** in-process WebSocket channels (AsyncAPI), not SQS/SNS/EventBridge.
- **Tests:** `triad test` in-process BDD + `scenario.auto()`. Services are injected (`ctx.services`); isolation is a test-setup concern, not an emulator.
- **CLI today:** `docs`, `gherkin`, `test`, `validate`, `fuzz`, `db`, `frontend`, `new`, `mock`, `docs-check`. **There is no `triad dev`**, no infra resource types, no emulator wiring, no generated Terraform/CDK.

**Missing (the Encore-shaped gap):** declared database/queue/topic/stream/bucket/cache/cron/secret/outbound HTTP dependencies; a single command that boots Postgres + an AWS emulator and injects endpoints; infra in the introspection JSON; generated IaC; a fidelity ladder for tests.

ROADMAP Phase 15 already shipped the Lambda adapter and mentions SST/Serverless/CDK/SAM as *external* deploy targets. Queue integrations (BullMQ, Inngest, pg-boss, Trigger.dev) are explicitly called "external concerns." Infra-from-code would be a new phase, not a hidden existing feature.

---

## 6. Design: infra primitives in the Triad definition

Keep the Encore idea (declare *what the app needs* in the same file as the domain) and reject the Encore trap (owning cloud provisioning). The definition is the source of truth; **adapters** bind it to in-memory fakes, an emulator, or real AWS.

**Suggested primitives:**

| Primitive | Meaning | Local default | Prod mapping (AWS first) |
|---|---|---|---|
| `database` | SQL (Postgres first, matching Drizzle) | Official Postgres container | RDS / Aurora |
| `queue` | Point-to-point commands / jobs | ElasticMQ or emulator SQS | SQS |
| `topic` | Fan-out | Emulator SNS | SNS |
| `stream` / `eventBus` | Event-sourcing log or bus | Postgres event store **or** emulator Kinesis / EventBridge (pick one default and stick to it) | Kinesis or EventBridge + archive; or RDS-backed event store |
| `bucket` | Object storage | Emulator S3 or local disk | S3 |
| `cache` | Optional Redis | Redis container or in-memory | ElastiCache |
| `cron` | Schedule → command/endpoint | **Do not auto-fire in dev** (Encore is right); trigger from CLI/dashboard | EventBridge Scheduler |
| `secret` | Named secret ref, never the value in git | `.env` / 1Password / plain file | Secrets Manager / SSM |
| `httpDependency` | Outbound service the app calls | Recorded/stubbed base URL | Real URL + optional VPC |

For event sourcing, prefer a **Postgres-backed event store** as the default on the same database primitive (one less moving part locally, excellent for scenario tests). Offer a stream/bus primitive when the team explicitly wants Kinesis/EventBridge. Pluggable per aggregate, as in the earlier Rust design.

### Sketch — TriadJS (proposed; this API does not exist today)

```typescript
import { t, endpoint, resource, createRouter } from '@triadjs/core';

const db = resource.database('pets', {
  engine: 'postgres',
  migrations: './src/db/migrations',
});

const events = resource.stream('domain-events', {
  // 'postgres' uses the same db; 'kinesis' would need the emulator
  kind: 'postgres',
  database: db,
});

const uploads = resource.bucket('uploads', { versioned: true });
const jobs = resource.queue('resize-jobs');
const nightly = resource.cron('recompute-stats', {
  schedule: '0 2 * * *',
  endpoint: 'recomputeStats',
});
const stripe = resource.httpDependency('stripe', { baseUrlFrom: 'STRIPE_BASE_URL' });
const dbPassword = resource.secret('pets-db-password');

const recomputeStats = endpoint({
  method: 'POST',
  path: '/internal/recompute-stats',
  // ...
});

export const router = createRouter({ /* ... */ });
// resources are registered on the router / app so describe() can see them
```

Handlers keep using `ctx.services`. A generated or handwritten `createServices({ db, events, uploads })` is bound by `triad dev` or test setup. The point is the **declaration**, not a new ORM.

### Sketch — Rust (proposed)

```rust
#[triad::database(name = "pets", engine = Postgres, migrations = "migrations/")]
struct PetsDb;

#[triad::stream(name = "domain-events", kind = Postgres, database = PetsDb)]
struct DomainEvents;

#[triad::bucket(name = "uploads", versioned = true)]
struct Uploads;

#[triad::queue(name = "resize-jobs")]
struct ResizeJobs;

#[triad::cron(name = "recompute-stats", schedule = "0 2 * * *", command = RecomputeStats)]
struct RecomputeStatsSchedule;
```

Same `decide`/`evolve` domain core as in the earlier design; infra is registration metadata, not business logic.

### How one definition drives five outputs

**(a) Introspection JSON** — extend `triad describe` / `cargo triad describe --json` with a `resources` array: name, kind, engine, dependencies (command → stream, route → bucket), secret names (not values), cron targets. Agents see "this API needs Postgres, a bucket, and a nightly job" without docs. MCP slices: `list_resources`, `get_resource`, `env_for_local`.

**(b) `triad dev`** — read the resource graph, then:
1. Start **Postgres** (official image, named volume, run Drizzle migrations).
2. If any AWS-shaped resource is declared, start **Ministack** (default) or **AWS Emulator** (flag).
3. Create buckets/queues/topics/streams via SDK against the local endpoint (idempotent init scripts).
4. Export `DATABASE_URL`, `AWS_ENDPOINT_URL`, region, throwaway keys, `AWS_EC2_METADATA_DISABLED=true`, and cert vars if the emulator is AWS official.
5. Run the **app natively** (Encore pattern) with hot reload.

No compose file is required of the user; generating one is fine for transparency.

**(c) Scenario tests** — same interfaces, three bindings:
- Default: **in-memory fakes** (today's `ctx.services`) for millisecond BDD.
- `triad test --infra=emulator`: Testcontainers or a session-scoped Ministack + Postgres; reset between cases (`/_ministack/reset` or a fresh embedded AWS Emulator in Rust).
- Identical handler code. Event-sourcing scenarios stay `given(events) → when(command) → then(events)` against an in-memory store unless the test is explicitly tagged "persistence."

**(d) Generated IaC** — **first target: AWS CDK (TypeScript) for TriadJS**, because the app is already TS and the deploy cookbook already points at CDK/SAM. **Second target: OpenTofu/Terraform**, because Ministack is Terraform-compatible and many teams already review `.tf`. Generate a `infra/` folder the human can commit and edit (Nitric model), not a hidden control plane (Encore Cloud model). SST is a reasonable *optional* later target (still releasing v4 as of Oct/Nov 2026) but should not be the only backend. Do not auto-apply to production from `triad dev`.

**(e) Deterministic simulation** — keep clocks, buses, and delays behind traits. In-memory fakes are the simulation. The emulator is for protocol fidelity, not for seeded discrete-event simulation (turmoil/madsim). Don't pretend Ministack or AWS Emulator is a simulator.

---

## 7. Recommended local stack and fidelity ladder

**Default `triad dev` stack:**

1. **PostgreSQL** — official Postgres Docker (or Podman) image. This is the database Triad/Drizzle actually uses. Do not use "RDS in the emulator" as the primary SQL engine.
2. **Ministack** — when the definition includes SQS/SNS/S3/Lambda/Secrets/Kinesis/EventBridge. MIT, no account, persist if you want a durable dev desktop, reset in CI, Terraform-friendly, HTTP on 4566, Testcontainers modules. Point SDKs at `AWS_ENDPOINT_URL=http://localhost:4566`.
3. **AWS Emulator** — opt-in (`--emulator=aws`) for "will this call match AWS?" especially Rust embedded tests and published fidelity scores. Document certs, `127.0.0.1`, no persistence, no IAM fidelity, telemetry off in Triad wrappers, 501 for missing ops.

**Not the default:** LocalStack (auth token + Hobby is non-commercial). MinIO (archived / AGPL / source-only community). A 15-service Compose file the user must maintain by hand.

**Thin alternative:** if the app only needs Postgres, skip the AWS emulator entirely. If it only needs SQS, ElasticMQ is enough. If it only needs DynamoDB, use `amazon/dynamodb-local` (official image; there is **no** `aws/dynamodb-local` GitHub repo).

**Fidelity ladder (use all three rungs):**

| Rung | What runs | When |
|---|---|---|
| 1. In-memory fakes | Same interfaces, no Docker | Default `triad test` / scenario.auto, CI unit job |
| 2. Emulator + real Postgres | Ministack and/or AWS Emulator + official Postgres | `triad dev`, integration job, "SQS visibility timeout" tests |
| 3. Real AWS sandbox | Short-lived account/stage, generated CDK/TF | Pre-prod, IAM/policy tests, anything the emulator 501s or docs say is unfaithful |

Promote a test up the ladder only when the lower rung cannot catch the bug. IAM, KMS semantics, and some data-plane paths belong on rung 3 (AWS Emulator says this out loud).

---

## 8. Bundling, youki, and "one low-level thing"

Justin asked about running the Rust web server in a container and keeping everything bundled and as low-level as possible, possibly with **youki**, so the whole stack ships as one thing.

### What youki is

- **Link:** https://github.com/youki-dev/youki — docs: https://youki-dev.github.io/youki/
- **Maturity:** 7,733 stars; created 27 Mar 2021; last commit 2 Dec 2026, 7:53 PM PT; **Apache-2.0**. Not archived. **CNCF Sandbox since 17 Oct 2024** (https://www.cncf.io/projects/youki/). OCI runtime-spec implementation in Rust, in the same slot as **runc**. README: used in production by some adopters; local **build is Linux-only** (kernel ≥ 5.3); other platforms use their Vagrantfile or a Linux VM.

**Library vs CLI:** Yes, it can be embedded. The **`libcontainer` crate** (v0.8.0 on crates.io, Apache-2.0, updated 23 Nov 2026; 151,374 downloads as of this check) is what youki itself uses. Official example:

```rust
let (mut container, _pty) = ContainerBuilder::new(id, SyscallType::default())
    .with_root_path("/run/youki-example")?
    .as_init(bundle)
    .with_systemd(false)
    .with_detach(true)
    .build()?;
container.start()?;
```

Rootless mode exists (`youki spec --rootless` + user namespaces). That is not "works like a Mac app": you still need Linux kernel features (user namespaces, cgroups v1/v2, seccomp, often systemd or a cgroupfs setup). Rootless on a random laptop is a frequent source of pain (cgroup delegation, `/etc/subuid`, overlay mounts).

**macOS / Windows:** youki will not run the containers on the host kernel. You need a **Linux VM** — the same as Docker Desktop, Colima, Lima, or Podman Machine. Embedding youki does **not** remove that requirement for Justin's machine. It only changes what runs *inside* the VM.

### Comparison (verified projects)

| Runtime | Link | Stars | Last commit (PT) | License | Role vs Triad |
|---|---|---:|---|---|---|
| runc | https://github.com/opencontainers/runc | 13,598 | 1 Dec 2026, 2:52 PM | Apache-2.0 | Industry-default OCI runtime (Go). youki's peer, not a higher-level orchestrator. |
| crun | https://github.com/containers/crun | 4,257 | 30 Nov 2026, 12:48 PM | GPL-2.0 | Fast C OCI runtime **and C library**. Similar embed story to libcontainer, GPL constraint. |
| containerd | https://github.com/containerd/containerd | 21,556 | 2 Dec 2026, 8:11 PM | Apache-2.0 | Higher-level runtime (images, snapshots, shims) used by Docker/K8s. Heavy to embed. |
| Podman | https://github.com/podman-container-tools/podman (containers/podman redirects here) | 33,445 | 2 Dec 2026, 8:04 AM | Apache-2.0 | Daemonless CLI; often the better "no Docker Desktop" frontend. Still needs a VM on Mac/Win. |
| gVisor | https://github.com/gvisor/gvisor | 20,200 | 2 Dec 2026, 10:26 PM | Apache-2.0 | Userspace kernel for isolation. Overkill for local Triad dev. |
| Kata | https://github.com/kata-containers/kata-containers | 9,265 | 2 Dec 2026, 12:17 PM | Apache-2.0 | Lightweight VMs that look like containers. Multi-tenant isolation, not a laptop DX tool. |
| Firecracker | https://github.com/firecracker-microvm/firecracker | 38,329 | 2 Dec 2026, 7:56 AM | Apache-2.0 | MicroVMs (Lambda/Fargate-style). KVM/Linux only. Wrong layer for `triad dev`. |
| Wasmtime | https://github.com/bytecodealliance/wasmtime | 18,931 | 2 Dec 2026, 2:59 PM | Apache-2.0 | Excellent embeddable Wasm runtime. Cannot host Postgres or a full AWS emulator. |
| Spin | https://github.com/spinframework/spin | 6,589 | 2 Dec 2026, 9:06 AM | Apache-2.0 | Wasm app platform. Fine for some functions, not the whole stack. |
| Unikraft | https://github.com/unikraft/unikraft | 3,953 | 26 Nov 2026, 3:23 AM | custom (`Other`) | Unikernel. High specialisation, poor fit for "Postgres + emulator + app" as one image. |
| Nanos | https://github.com/nanovms/nanos | 3,242 | 2 Dec 2026, 7:21 AM | Apache-2.0 | Unikernel for a single app in a VM. Same limitation. |

**A static musl binary + scratch/distroless is enough for the app itself.** This is the standard low-level deploy for a Rust server: `x86_64-unknown-linux-musl` / `aarch64-unknown-linux-musl` (e.g. [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), 2,737 stars, MIT, last commit 16 Nov 2026, 3:13 AM PT), then copy the binary into `scratch` or, better, **`gcr.io/distroless/static` / Chainguard `static`** so you get CA certs, a non-root user, and tzdata (Chainguard and distroless docs both warn that raw `scratch` often surprises TLS). Cgo/OpenSSL/libpq must be avoided or fully statically linked. **Postgres and Ministack/AWS Emulator cannot honestly live inside that same scratch image** — they are separate software with their own data directories and (for "real RDS") more containers.

### How `triad dev` can still feel like "one thing"

Options, cheapest first:

1. **Process supervisor in the CLI (recommended).** `triad dev` starts child processes and/or `docker`/`podman` commands: official Postgres, Ministack or `aws-emulator`, then the app **on the host**. Env vars wired automatically. This is exactly what Encore does (native app + `docker run` for Postgres; in-memory/local disk for the rest). Works on Mac/Win as long as a Docker-compatible engine exists.
2. **Generated Compose (or Podman kube) spec.** Same stack, inspectable, CI-friendly (`services: postgres, ministack, app`). The CLI is a thin wrapper.
3. **libcontainer/youki supervisor.** Only on Linux, only after you also solve image pull, unpack, networking, volumes, and a rootfs for Postgres — i.e. a large fraction of containerd/Podman. You would still wrap this in a VM on Mac/Win. Not "lower level" in a way users feel; it is *more* surface area.
4. **Wasm or unikernel "one binary."** Attractive for a single stateless service, not for a faithful Postgres or AWS API emulator.

**OCI images without Docker:** [Buildah](https://github.com/podman-container-tools/buildah) (9,215 stars, Apache-2.0, 1 Dec 2026, 3:17 AM PT) builds images daemonlessly on Linux; [ko](https://github.com/ko-build/ko) (8,598, Apache-2.0) is the Go precedent for "build a container from a binary without Docker"; [apko](https://github.com/chainguard-dev/apko) (1,713, Apache-2.0) builds APK-based images without a Dockerfile; [Dagger](https://github.com/dagger/dagger) (16,668, Apache-2.0) is a programmable CI/build engine; Nix (`NixOS/nix`, 18,112, LGPLv2.1) can produce reproducible images/bundles. For a Rust server, the lowest-complexity path is **cargo zigbuild (or musl) + copy into distroless**, optionally wrapped in Buildah/Dagger in CI. You do not need youki to *build* images; youki *runs* containers from an existing OCI bundle.

**Precedents:** Encore bundles *the workflow* (one CLI) but not a custom runtime: Docker for Postgres, native binary for the app. Nitric emits IaC and uses ordinary clouds. Shuttle bundled hosting and then shut down. None of the surviving IfC tools embed runc/youki as their local strategy. That is a strong signal.

### Honest recommendation on youki

- **Do** ship the Rust (and, where possible, the Node Lambda bundle) as a minimal static/distroless image. That is the low-level, low-attack-surface artifact operators want.
- **Do** make `triad dev` one command that orchestrates app + Postgres + emulator. That is the "ships as one thing" developers want.
- **Do not**, in v1, embed youki to replace Docker/Podman. The Linux-only kernel dependency, rootfs/image management, networking, and Mac/Win VM requirement erase the "one binary" dream unless you also ship a VM. Complexity is close to "build a tiny container engine."
- Revisit libcontainer only if you later need a **Linux-only, daemonless** agent (e.g. CI runners you fully control, or an optional "no Docker socket" mode) and you are willing to support it as a first-class product.

---

## 9. Phased roadmap

Rough effort assumes a small team that already has the domain DSL.

| Phase | What | Effort (rough) | Notes |
|---|---|---|---|
| **0. Resource types + describe** | Add `resource.*` (TS) / attributes (Rust); emit them in introspection JSON and MCP | 1–2 weeks | Highest uniqueness, no Docker required. Build this first. |
| **1. `triad dev` supervisor** | Official Postgres container + Ministack (optional AWS Emulator flag); wire env; run app natively; init buckets/queues; don't auto-fire cron | 2–4 weeks | Generate a compose file too. Default telemetry off for AWS Emulator. |
| **2. Test ladder** | Keep in-memory fakes; add `--infra=emulator` using Testcontainers + reset API; tag a few persistence tests | 1–2 weeks | Rust can add embedded AWS Emulator later for SDK-level tests. |
| **3. Generated IaC** | CDK (TS) first, then OpenTofu/Terraform | 2–4 weeks | Commit the output. Human-reviewed apply. No Encore-style account provisioner. |
| **4. App image** | musl/zigbuild + distroless/static (Rust); existing Lambda zip / container for TS | 1 week | This is the real "low-level bundle." |
| **5. Optional youki path** | Only if a Linux-daemonless supervisor is a proven need | months, not days | Do not schedule this until 0–4 are daily habits. |

**Risks:**
- **Emulator drift:** Ministack can lag or differ from AWS; AWS Emulator will 501 or fail a fidelity test. Mitigate with the ladder and with CI that runs a small "real sandbox" job for critical paths (especially IAM).
- **AWS lock-in:** primitives should be abstract (`database`, `queue`, `bucket`); AWS is the first *binding*. A Cloudflare/Supabase binding can reuse the same declarations (Triad already has a Deno/Supabase path).
- **Scope creep into Encore:** stop at "declare, run locally, generate IaC." Do not build a multi-cloud control plane, preview environments, or a custom container runtime in the same phase.
- **youki complexity / platform split:** a Linux-only runtime splits the team (Mac/Win still on Docker) while looking like simplification.
- **Shuttle's fate:** hosted IfC is a business, not just a library. Keep prod in the user's AWS account via generated IaC.

**Build first:** Phase 0 (declarations in the model + JSON) and a thin Phase 1 `triad dev` that only boots **Postgres** for apps that just need Drizzle. Add Ministack when the first `bucket`/`queue`/`topic` is declared. Leave youki on the shelf until that loop is boring.

---

## 10. Direct answers to Justin's questions

- **Can we do Encore-style infra-in-code?** Yes, and it fits Triad's "one source of truth" story. Declare resources next to the domain; use them for describe, `triad dev`, tests, and generated IaC. Do not clone Encore Cloud.
- **Can Ministack or AWS Emulator be part of the recommended local stack?** Yes. **Ministack is the default emulator** for `triad dev` and CI integration tests. **AWS Emulator is the official fidelity option** (and the unique in-process Rust option). Both URLs exist and are real; `aws/aws-emulator` is official AWS. `aws/dynamodb-local` is not a GitHub repo — use the official Docker image if you need only DynamoDB.
- **Can we bundle everything with youki as one low-level thing?** Bundle the **app** as a static/distroless image. Bundle the **workflow** as `triad dev`. Do not bundle Postgres + AWS + the app by embedding youki in v1; it is Linux-only and does not remove the VM on a Mac. That is more complexity than it saves, and Encore itself did not go that way.
