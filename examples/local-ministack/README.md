# local-ministack — AWS services on your laptop

[Ministack](https://github.com/ministackorg/ministack) emulates S3, SQS, SNS, DynamoDB and more on one port (4566). This example uses it to run [`bank-server`](../bank-server)'s AWS integrations without an AWS account:

- the **outbox relay** sends events to SQS;
- **exports** write to S3.

> **Status:** works today. Verified on 2026-12-03 with Ministack 1.5.46, installed with pip.
> S3 and SQS only. SNS and DynamoDB are not used by bank-server.

## 1. Start Ministack

Pick one:

```sh
# Docker
docker run --rm -p 4566:4566 ministackorg/ministack:1.5.46

# No Docker: Python 3.10+
python3 -m venv .venv && . .venv/bin/activate
pip install ministack awscli
ministack            # listens on :4566; `ministack -d` runs it in the background
```

Check it: `curl -s localhost:4566/_ministack/health`.

## 2. Create the bucket and queue

```sh
examples/local-ministack/setup.sh
```

```text
bucket: triad-exports
queue:  http://localhost:4566/000000000000/triad-events
export TRIAD_EVENTS_QUEUE_URL=http://localhost:4566/000000000000/triad-events
```

`env.sh` holds the settings: endpoint, region, the dummy `test`/`test` credentials Ministack accepts, the bucket and the queue. It also defines `awsl`, which is `aws --endpoint-url $AWS_ENDPOINT_URL`. Use `awsl`, not plain `aws`. AWS CLI v1 ignores `AWS_ENDPOINT_URL` for SQS and would send the request to real AWS. We hit this during verification: the dummy-credential request was rejected by AWS.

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

```text
ok: commands (Open, Deposit, rejected Withdraw)
ok: outbox relay delivered events to SQS, e.g. {"aggregate":"Account","event_type":"Opened","outbox_id":144,"payload":{"Opened":{"overdraft_limit_cents":0,"owner":"ada"}},"stream_id":"smoke-1796312568","version":1}
ok: export written to s3://triad-exports/exports/Account/smoke-1796312568.json
SMOKE PASSED
```

To reset Ministack's state: `curl -X POST localhost:4566/_ministack/reset`.

## Not done here

- SNS topics and DynamoDB. Ministack supports both, but bank-server does not use them.
- The Docker variant of Ministack was not run during verification (no Docker on the build machine). [examples/docker](../docker) wires the same image into Compose.
