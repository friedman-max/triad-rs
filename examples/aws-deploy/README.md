# aws-deploy — bank-server on AWS (ECS Fargate, RDS, SQS, S3)

Terraform (OpenTofu-compatible HCL) that runs the **same image** as [examples/docker](../docker) with the **same environment variable names**. Only the values change:

| Variable | Local (Compose) | AWS (this stack) |
|---|---|---|
| `DATABASE_URL` | `postgres://triad:…@postgres:5432/triad` | `postgres://triad@<rds>:5432/triad?sslmode=verify-full&sslrootcert=/etc/ssl/certs/rds-global-bundle.pem` |
| `DATABASE_PASSWORD` | unset (password is in the URL) | injected by ECS from the RDS-managed Secrets Manager secret |
| `TRIAD_EVENTS_QUEUE_URL` | Ministack queue | output `events_queue_url` |
| `TRIAD_EXPORT_BUCKET` | `triad-exports` | generated bucket name |
| `AWS_ENDPOINT_URL` | `http://ministack:4566` | unset (real AWS endpoints) |
| credentials | dummy `test`/`test` | ECS task role (no keys anywhere) |

> **Verification status (2026-12-06): this AWS root has never been applied to a real AWS account.** No AWS credentials were used, and `terraform plan` was not run because it needs credentials.
>
> What *was* run:
>
> - `terraform fmt -check`, `terraform init -backend=false` and `terraform validate` on this root and on `envs/local` (Terraform 1.14.3). Both roots lock hashicorp/aws 6.75.0. An earlier pass of this root used 6.74.0.
> - `trivy config` (0.77.0) was run before the module split. Its remaining findings are accepted and explained [below](#security-scan-accepted-findings). The resource types those findings name did not change.
> - The shared messaging module *was* applied, to MiniStack only, from [`envs/local`](envs/local). See [local-ministack](../local-ministack/README.md).
>
> Treat the first real `apply` as a test: read the plan.

## What gets created

```text
                 alb_ingress_cidrs only
 internet ──▶ ALB (public subnets, :80 / :443) ──▶ ECS Fargate tasks (private subnets, :8080)
                                                     │  task role: sqs:SendMessage, s3:PutObject exports/*
                                                     ├──▶ RDS PostgreSQL 17 (private, encrypted, TLS forced)
                                                     ├──▶ SQS  <name>-events (+ DLQ, SSE)
                                                     ├──▶ S3   <name>-exports-* (private, SSE, versioned, TLS-only)
                                                     └──▶ CloudWatch Logs /ecs/<name>
 egress: one NAT gateway (ECR, SQS, Secrets Manager, Logs); S3 through a gateway endpoint
```

| File | Resources |
|---|---|
| `modules/aws_platform/network.tf` | VPC, 2 public and 2 private subnets in 2 AZs, IGW, one NAT gateway, S3 gateway endpoint, default SG emptied, VPC flow logs (rejects only) |
| `modules/aws_platform/security.tf` | Security groups: ALB ← `alb_ingress_cidrs`; tasks ← ALB only; RDS ← tasks only |
| `modules/aws_platform/database.tf` | RDS PostgreSQL: `publicly_accessible = false`, `storage_encrypted`, `rds.force_ssl = 1`, `idle_in_transaction_session_timeout = 60000` (so a session left idle in a transaction cannot stall log readers), master password managed in Secrets Manager (`manage_master_user_password`, never in state), 7-day backups, deletion protection on |
| `modules/messaging` | SQS queue + DLQ (SSE); S3 bucket (public access blocked, bucket-owner-enforced, SSE-S3, versioning, deny non-TLS). The local MiniStack env uses this module with the TLS-only policy off |
| `modules/aws_platform/iam.tf` | Execution role: pull this ECR repo, write this log group, read this one secret. Task role: send to this queue, put under `exports/` in this bucket. The only `*` is `ecr:GetAuthorizationToken`, which has no resource-level permissions |
| `modules/aws_platform/service.tf` | ECR (immutable tags, scan on push, keep 20), log group (30 days), ECS cluster (Container Insights), task definition (read-only root FS, uid 65532, container health check), ALB + target group (`/healthz`, so a database blip does not drain every task), service with circuit-breaker rollback |
| `terraform/outputs.tf` | `url`, `ecr_repository_url`, `events_queue_url`, `exports_bucket`, `db_endpoint`, `db_secret_arn`, `log_group` |

`terraform/` is a thin root: it configures the AWS provider and calls `modules/aws_platform`. It has no remote backend.

## Local (MiniStack)

`envs/local` calls the same messaging module with the provider pointed at MiniStack:

- `access_key` / `secret_key` = `test` (real AWS rejects this key)
- `skip_credentials_validation`, `skip_metadata_api_check`, `skip_requesting_account_id`
- `s3_use_path_style = true`
- every endpoint in the provider block set to `var.ministack_endpoint`
- endpoint validation: `http://localhost`, `127.0.0.1`, `ministack`, or `host.docker.internal` with a port. `amazonaws.com` is rejected

VPC, NAT, flow logs, RDS, ALB, ECS and Secrets Manager are not applied locally. Postgres stays a real database (`DATABASE_URL`). The TLS-only bucket policy is off because MiniStack is plain HTTP. Queue SSE, the dead-letter redrive policy, bucket versioning, SSE-S3, the public access block and ownership controls are on; they applied on MiniStack 1.5.46.

`examples/local-ministack/setup.sh` runs `terraform apply` in `envs/local`. Do not apply this directory with real AWS credentials. See [local-ministack](../local-ministack/README.md).

## Deploy

Prerequisites:

- An AWS account and credentials for an admin-capable role, used only in your own shell.
- Terraform ≥ 1.6 or OpenTofu ≥ 1.6.
- Docker with buildx.

```sh
cd examples/aws-deploy/terraform
cp terraform.tfvars.example terraform.tfvars   # set alb_ingress_cidrs (required) and image_tag
terraform init

# 1. Create the ECR repository first (the service needs an image to start).
terraform apply -target=module.platform.aws_ecr_repository.app

# 2. Build and push the image (from the repository root). Tags are immutable: use a new tag per
#    release, and use the *same* value as `image_tag` in terraform.tfvars (required, no default).
TAG=v1   # must equal image_tag in terraform.tfvars
REPO=$(terraform output -raw ecr_repository_url)
aws ecr get-login-password | docker login --username AWS --password-stdin "${REPO%%/*}"
(cd ../../.. && docker buildx build --platform linux/amd64 -f examples/docker/Dockerfile -t "$REPO:$TAG" --push .)

# 3. Everything else.
terraform apply
curl -s "$(terraform output -raw url)/healthz"
```

Then follow [the bank-server README](../bank-server/README.md) with `$(terraform output -raw url)` as the base URL.

To release a new version: push a new tag, set `image_tag`, then `terraform apply`. ECS rolls the tasks and rolls back if they fail their health checks.

To read logs: `aws logs tail "$(terraform output -raw log_group)" --follow`.

## Cost (rough, not verified against current pricing)

These are ballpark **on-demand us-east-1** figures for the defaults. They are not quotes; check the [AWS Pricing Calculator](https://calculator.aws/) before relying on them.

| Item | Default | Roughly / month |
|---|---|---|
| NAT gateway | 1 | ~$33 + data processed |
| ALB | 1 | ~$16 + LCUs |
| Fargate | 1 task, 0.25 vCPU / 0.5 GB | ~$9 |
| RDS | db.t4g.micro, 20 GB gp3, single-AZ | ~$12 + ~$2.50 storage (Multi-AZ roughly doubles it) |
| Secrets Manager, SQS, S3, CloudWatch Logs, Container Insights | low volume | a few dollars |

Expect around **$75–90/month** idle with the defaults. The NAT gateway is the biggest fixed cost. To cut it, replace NAT with VPC interface endpoints (ECR api/dkr, SQS, Secrets Manager, Logs), but at ~$7/month each they only pay off at volume. For short tests, **destroy when done**.

## Teardown

```sh
# Unlock deletion protection, and allow Terraform to delete a versioned bucket and a non-empty
# ECR repo (otherwise destroy fails after `aws s3 rm`, which leaves object versions).
terraform apply -var db_deletion_protection=false -var allow_destroy_with_data=true

# allow_destroy_with_data turns on S3 force_destroy and ECR force_delete, which empty a
# versioned bucket and a non-empty registry. `aws s3 rm --recursive` is not enough on its
# own: it leaves object versions, and destroy would then fail.
terraform destroy -var db_deletion_protection=false -var allow_destroy_with_data=true
```

Keep `allow_destroy_with_data` false outside throwaway demos.

With the default `db_skip_final_snapshot = false`, RDS leaves a final snapshot called `<name>-final`. It costs storage until you delete it.

## Known limitations (read before production)

- **No authentication.** The API trusts the `x-actor` header. `alb_ingress_cidrs` has no default, so you must choose who can reach the API. Add auth (ALB + Cognito/OIDC, or in the app) before opening it to `0.0.0.0/0`.
- **HTTP unless `certificate_arn` is set.** With a certificate, port 80 redirects to HTTPS (TLS 1.3/1.2 policy).
- **The app connects as the RDS master user.** There is no separate least-privilege application role, so a compromised task has master-level database access. A production deploy should create a DML-only role on `triad_*`, run migrations with the master user (or a one-off task), and inject only the app role's secret. That split is not built.
- **Password rotation.** RDS rotates the managed secret (every 7 days by default). Running tasks keep the password they started with, so connections fail after a rotation until the tasks restart: `aws ecs update-service --cluster "$(terraform output -raw cluster_name)" --service "$(terraform output -raw service_name)" --force-new-deployment`. `/readyz` pings over a pooled, already-authenticated connection, so it does **not** detect a rotated password and the ALB may keep a broken task marked healthy. Make the restart part of the rotation runbook. Handling rotation in the app is planned, not built.
- Migrations run at every task start. sqlx takes a Postgres advisory lock, so concurrent starts are serialized.
- No autoscaling, WAF, or alarms. A single NAT gateway means a NAT outage in its AZ cuts egress for both AZs.
- SNS fan-out is not built. The outbox relay publishes to SQS only.

## Security scan: accepted findings

`trivy config .` (0.77.0) reports these, all deliberate:

| ID | Finding | Why accepted |
|---|---|---|
| AWS-0053 | ALB is public | It is the entry point. Access is limited by `alb_ingress_cidrs`, which has no default |
| AWS-0054 | HTTP listener | Only forwards when no certificate is given (demo). With `certificate_arn` it redirects to HTTPS |
| AWS-0104 | Task egress to 0.0.0.0/0 | Only port 443, to reach AWS APIs through NAT. Use interface endpoints to remove it |
| AWS-0132 | S3 uses SSE-S3, not a customer-managed KMS key | Simpler and cheaper. Switch to `aws:kms` with your own key if policy requires it |
| AWS-0176 | RDS IAM authentication off | The app authenticates with the Secrets Manager password |
