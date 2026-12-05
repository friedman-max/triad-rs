# syntax=docker/dockerfile:1
# pawtrace-web: static musl binary on a distroless, non-root base.
# Build from the repository root:
#   docker build -f demo/pawtrace/docker/Dockerfile -t pawtrace-web .
#   podman build --format docker -f demo/pawtrace/docker/Dockerfile -t pawtrace-web .
#
# PROFILE=demo (the default) keeps /_triad, the component gallery and the dev notes, which is
# what a local demo wants. PROFILE=release drops them.

ARG RUST_IMAGE=docker.io/library/rust:1.100-alpine3.22

FROM ${RUST_IMAGE} AS build
ARG PROFILE=demo
# C toolchain for ring (TLS crypto); no OpenSSL anywhere. Build stage only; versions follow
# the pinned Alpine release, so they are not pinned individually.
# hadolint ignore=DL3018
RUN apk add --no-cache musl-dev gcc g++ make cmake perl
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --profile "${PROFILE}" --locked -p pawtrace-web \
 && cp "target/${PROFILE}/pawtrace-web" /pawtrace-web

# static-debian12 has CA certificates and tzdata but no shell or libc: just the binary.
# Fonts, styles and scripts are compiled into it.
FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /pawtrace-web /usr/local/bin/pawtrace-web
# 65532 = distroless `nonroot` (numeric so Kubernetes runAsNonRoot can verify it).
USER 65532:65532
ENV HOST=0.0.0.0 PORT=3000 RUST_LOG=info
EXPOSE 3000
HEALTHCHECK --interval=10s --timeout=3s --start-period=60s --retries=3 \
  CMD ["/usr/local/bin/pawtrace-web", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/pawtrace-web"]
