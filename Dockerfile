# syntax=docker/dockerfile:1

# ==============================================================================
# Stage 1: Build unmodified production React/Vite/CodeMirror 6 desktop bundle
# ==============================================================================
FROM node:22-bookworm-slim AS frontend-builder

WORKDIR /src/apps/desktop
RUN corepack enable && corepack prepare pnpm@9.15.4 --activate

COPY apps/desktop/package.json apps/desktop/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile

COPY apps/desktop/index.html apps/desktop/tsconfig.json apps/desktop/vite.config.ts ./
COPY apps/desktop/public ./public
COPY apps/desktop/src ./src
RUN pnpm build \
    && test -f dist/favicon.ico \
    && test -f dist/radome-icon.png \
    && test -f dist/radome-icon-512.png

# ==============================================================================
# Stage 2: Build Rust release binaries (radome CLI, radome-server, radome-sandbox)
# ==============================================================================
FROM rust:1-bookworm AS rust-builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config libdbus-1-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --locked --release -p radome-cli -p radome-server -p radome-sandbox

# ==============================================================================
# Stage 3: Minimal non-root Debian runtime with demo workspace + healthcheck
# ==============================================================================
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl git libdbus-1-3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --shell /bin/bash --uid 10001 radome

COPY --from=rust-builder /src/target/release/radome /usr/local/bin/radome
COPY --from=rust-builder /src/target/release/radome-server /usr/local/bin/radome-server
COPY --from=rust-builder /src/target/release/radome-sandbox /usr/local/bin/radome-sandbox
COPY --from=frontend-builder /src/apps/desktop/dist /opt/radome/dist
COPY docker/demo-workspace /workspace

RUN git -C /workspace init -b main \
    && git -C /workspace config user.name "Radome Demo" \
    && git -C /workspace config user.email "demo@radome.local" \
    && git -C /workspace add . \
    && git -C /workspace commit -m "Seed Radome Docker demo workspace" \
    && mkdir -p /home/radome/.config/radome \
    && chown -R radome:radome /workspace /opt/radome /home/radome/.config

ENV RADOME_BIND=0.0.0.0:1420 \
    RADOME_DIST_DIR=/opt/radome/dist \
    RADOME_DEMO_WORKSPACE=/workspace \
    RADOME_SPILL_DIR=/tmp/radome-spill

USER radome
WORKDIR /workspace

EXPOSE 1420

HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=3 \
    CMD curl -fsS http://127.0.0.1:1420/healthz || exit 1

CMD ["radome-server"]
