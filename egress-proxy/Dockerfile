# syntax=docker/dockerfile:1.7
# aperture-egress: build context is this directory.
#   docker build -t aperture-egress ./egress-proxy
#
# Runtime image: distroless cc, nonroot (uid 65532), no shell, no package manager.
# Run it with a read-only root filesystem (compose: read_only: true), cap_drop: [ALL]
# and the allowlist mounted read-only at /etc/aperture-egress/allowlist.toml.

# ---- 1. Build -------------------------------------------------------------
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
    && cp target/release/aperture-egress /aperture-egress

# Fail the build if the shipped example allowlist does not parse.
COPY allowlist.example.toml /allowlist.example.toml
RUN /aperture-egress --check-config --config /allowlist.example.toml

# ---- 2. Runtime -----------------------------------------------------------
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /aperture-egress /usr/local/bin/aperture-egress
USER nonroot:nonroot
EXPOSE 3128
# /healthz listens on 127.0.0.1:9091 inside the container only.
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD ["/usr/local/bin/aperture-egress", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/aperture-egress"]
CMD ["--config", "/etc/aperture-egress/allowlist.toml", "--listen", "0.0.0.0:3128", "--health-listen", "127.0.0.1:9091"]
