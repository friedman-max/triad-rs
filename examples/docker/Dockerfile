# syntax=docker/dockerfile:1
# bank-server: static musl binary on a distroless, non-root base.
# Build from the repository root:
#   docker build -f examples/docker/Dockerfile -t triad-bank-server .

ARG RUST_IMAGE=rust:1.100-alpine3.22

FROM ${RUST_IMAGE} AS build
# C toolchain for ring / aws-lc-sys (TLS crypto); no OpenSSL anywhere. Build stage only;
# versions follow the pinned Alpine release, so they are not pinned individually.
# hadolint ignore=DL3018
RUN apk add --no-cache musl-dev gcc g++ make cmake perl
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p bank-server \
 && cp target/release/bank-server /bank-server
# AWS RDS CA bundle, so DATABASE_URL can use sslmode=verify-full against RDS. The checksum was
# taken on 2026-12-03; if AWS rotates the bundle the build fails loudly; update the hash then.
ADD --checksum=sha256:90a6f1a7978a1b1b096dca6c57511ca48d3b8cf052f8e704baf358f34ea2f21b --chmod=0444 https://truststore.pki.rds.amazonaws.com/global/global-bundle.pem /rds-global-bundle.pem

# static-debian12 has CA certificates and tzdata but no shell or libc: just the binary.
FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /bank-server /usr/local/bin/bank-server
COPY --from=build /rds-global-bundle.pem /etc/ssl/certs/rds-global-bundle.pem
# 65532 = distroless `nonroot` (numeric so Kubernetes runAsNonRoot can verify it).
USER 65532:65532
ENV PORT=8080 RUST_LOG=info
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --retries=3 \
  CMD ["/usr/local/bin/bank-server", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/bank-server"]
