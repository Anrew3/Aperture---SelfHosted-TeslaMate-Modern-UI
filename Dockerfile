# syntax=docker/dockerfile:1.7
# ---- 1. Frontend ---------------------------------------------------------
FROM node:22-bookworm-slim AS web
WORKDIR /src/web
RUN corepack enable
# pnpm-workspace.yaml carries the supply-chain policy (minimumReleaseAge, audit exceptions):
# the image build must see the same rules as CI.
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
RUN pnpm build

# ---- 2. Backend (embeds web/dist) ----------------------------------------
FROM rust:1-bookworm AS api
# Read-only by default: the image contains NO car-command code. To build an image that
# *can* send commands through TeslaMateApi (still off until APERTURE_CAR_CONTROL=on):
#   docker build --build-arg APERTURE_FEATURES=car-control -t aperture:control .
ARG APERTURE_FEATURES=""
WORKDIR /src
COPY backend/ backend/
COPY --from=web /src/web/dist web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/backend/target \
    cd backend && cargo build --release --locked ${APERTURE_FEATURES:+--features "$APERTURE_FEATURES"} \
    && cp target/release/aperture /aperture \
    && mkdir -p /state-empty

# ---- 3. Runtime ----------------------------------------------------------
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=api /aperture /usr/local/bin/aperture
# Writable state (secrets.age: keys entered in Settings, age-encrypted), owned by the app user.
COPY --from=api --chown=nonroot:nonroot /state-empty /data/state
USER nonroot:nonroot
ENV APERTURE_BIND=127.0.0.1:8080 \
    APERTURE_TILES_DIR=/data/tiles \
    APERTURE_STATE_DIR=/data/state \
    RUST_LOG=info
VOLUME ["/data/tiles", "/data/state"]
ENTRYPOINT ["/usr/local/bin/aperture"]
