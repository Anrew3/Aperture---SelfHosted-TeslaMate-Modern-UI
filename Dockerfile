# syntax=docker/dockerfile:1.7
# ---- 1. Frontend ---------------------------------------------------------
FROM node:22-bookworm-slim AS web
WORKDIR /src/web
RUN corepack enable
COPY web/package.json web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm build

# ---- 2. Backend (embeds web/dist) ----------------------------------------
FROM rust:1-bookworm AS api
WORKDIR /src
COPY backend/ backend/
COPY --from=web /src/web/dist web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/backend/target \
    cd backend && cargo build --release --locked \
    && cp target/release/aperture /aperture

# ---- 3. Runtime ----------------------------------------------------------
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=api /aperture /usr/local/bin/aperture
USER nonroot:nonroot
ENV APERTURE_BIND=127.0.0.1:8080 \
    APERTURE_TILES_DIR=/data/tiles \
    RUST_LOG=info
VOLUME ["/data/tiles"]
ENTRYPOINT ["/usr/local/bin/aperture"]
