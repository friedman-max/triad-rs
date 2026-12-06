# local-ministack — AWS services on your laptop

[MiniStack](https://github.com/ministackorg/ministack) emulates S3, SQS, SNS, DynamoDB and more on one port (4566). This example uses it to run [`bank-server`](../bank-server)'s AWS integrations without an AWS account:

- the **outbox relay** sends events to SQS;
- **exports** write to S3.

The bucket and the queue come from Terraform, not from `aws s3api create-bucket` / `aws sqs create-queue`. [`examples/aws-deploy/envs/local`](../aws-deploy/envs/local) calls the shared [`modules/messaging`](../aws-deploy/modules/messaging) module with the AWS provider pointed at MiniStack:

- `access_key` / `secret_key` = `test` (real AWS rejects this key)
- `skip_credentials_validation`, `skip_metadata_api_check`, `skip_requesting_account_id`
- `s3_use_path_style = true`
- an `endpoints` block for every service the provider block lists, all set to the emulator URL
- a variable check that the URL is `http://localhost`, `127.0.0.1`, `ministack`, or `host.docker.internal` with a port

VPC, NAT, flow logs, RDS, ALB, ECS and Secrets Manager are not applied here. Postgres is a real database when you set `DATABASE_URL`. The TLS-only bucket policy is off because MiniStack is plain HTTP; with it on, the export would be denied. Queue encryption, the dead-letter redrive policy, bucket versioning, SSE-S3, the public access block and ownership controls are on.

> **Status:** works today. Verified on 2026-12-06 with MiniStack 1.5.46 (`pip install ministack==1.5.46`), Terraform, and `bank-server` in memory and against PostgreSQL. S3 and SQS only. SNS and DynamoDB are not used by bank-server. The CI smoke job runs the same script and has not been observed on GitHub yet.

## 1. Start MiniStack

Pick one. The image tag and the pip package are both `1.5.46`, the same pin as Compose and CI.

```sh
# Docker
docker run --rm -p 4566:4566 ministackorg/ministack:1.5.46

# No Docker: Python 3.10+
python3 -m venv .venv && . .venv/bin/activate
pip install 'ministack==1.5.46' awscli
ministack            # listens on :4566; `ministack -d` runs it in the background
```

Check it: `curl -s localhost:4566/_ministack/health`.

## 2. Apply the local Terraform

```sh
examples/local-ministack/setup.sh
```

`setup.sh` sources `env.sh` (dummy `test`/`test` credentials, and a refusal of any non-local `AWS_ENDPOINT_URL` unless `TRIAD_ALLOW_NONLOCAL_ENDPOINT=1`) and runs `terraform apply` in `examples/aws-deploy/envs/local`. The plan's endpoint is the local URL. A direct `terraform plan -var ministack_endpoint=https://s3.us-east-1.amazonaws.com` is rejected before any provider call.

`env.sh` also defines `awsl`, which is `aws --endpoint-url $AWS_ENDPOINT_URL`. Use `awsl`, not plain `aws`. AWS CLI v1 ignores `AWS_ENDPOINT_URL` for SQS and would send the request to real AWS.

Default names, overridable before `setup.sh`:

| Variable | Default |
|---|---|
| `TRIAD_EXPORT_BUCKET` | `triad-exports` |
| `TRIAD_EVENTS_QUEUE_NAME` | `triad-events` |
| `AWS_ENDPOINT_URL` | `http://localhost:4566` |

The queue URL Terraform prints looks like `http://localhost:4566/000000000000/triad-events`. State also records `bucket_domain_name` as `triad-exports.s3.amazonaws.com`. That string is a computed attribute of the S3 resource, not the endpoint the provider called. The queue id and the `ministack_endpoint` output are the emulator URL.

## 3. Run the server against it

```sh
. examples/local-ministack/env.sh
cargo run -p bank-server     # add DATABASE_URL=postgres://... to use Postgres
```

Then, in another terminal (after `. examples/local-ministack/env.sh`):

```sh
curl -s -X POST localhost:8080/accounts/acc-1/commands -H 'content-type: application/json' \
  -d '{"Open":{"owner":"ada","overdraft_limit_cents":0}}'
awsl sqs receive-message --queue-url "$TRIAD_EVENTS_QUEUE_URL"      # the Opened event
curl -s -X POST localhost:8080/accounts/acc-1/export
awsl s3 cp s3://triad-exports/exports/Account/acc-1.json -
```

## 4. Smoke test (all of the above, automated)

```sh
examples/local-ministack/smoke.sh                      # in-memory store
DATABASE_URL=postgres://user@localhost:5432/db examples/local-ministack/smoke.sh
```

`smoke.sh` calls `setup.sh`, so the queue and bucket it checks are the ones Terraform created. It prints `SMOKE PASSED` when the outbox message is on that queue and the export object is in that bucket.

```text
ok: commands (Open, Deposit, rejected Withdraw)
ok: outbox relay delivered events to SQS, e.g. {"aggregate":"Account","event_type":"Opened","outbox_id":1,"payload":{"Opened":{"overdraft_limit_cents":0,"owner":"ada"}},"stream_id":"smoke-1796521523","version":1}
ok: export written to s3://triad-exports/exports/Account/smoke-1796521523.json
SMOKE PASSED
```

That transcript is the in-memory run on 2026-12-06 (MiniStack 1.5.46 via pip, Terraform 1.14.3, hashicorp/aws 6.75.0). The same script with `DATABASE_URL=postgres://triad:triad@127.0.0.1:5432/triad` on PostgreSQL 16 also printed `SMOKE PASSED`.

To wipe the emulator and apply again:

```sh
curl -X POST localhost:4566/_ministack/reset
rm -f examples/aws-deploy/envs/local/terraform.tfstate examples/aws-deploy/envs/local/terraform.tfstate.backup
examples/local-ministack/setup.sh
```

`terraform destroy` in `envs/local` also removes the queue and bucket. It only talks to the emulator URL locked in that directory.

## Not done here

- SNS topics and DynamoDB. MiniStack supports both, but bank-server does not use them.
- Secrets Manager. The AWS stack uses an RDS-managed secret. Locally the password is in `DATABASE_URL`.
- Applying the full AWS root (VPC, RDS, ECS, ALB) to MiniStack. Those resources are a different root and are not part of this path.
