# syntax=docker/dockerfile:1

# Build context is expected to be the parent directory containing both `awapi/` and `whatsapp-rust/`
# (see docker-compose.yml: context: ../..).

FROM rust:1.95-slim-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    libsqlite3-dev \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src

# Copy local whatsapp-rust dependency and awapi-server source
COPY whatsapp-rust ./whatsapp-rust
COPY awapi/awapi-server ./awapi/awapi-server

WORKDIR /src/awapi/awapi-server
RUN cargo build --release --locked

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libssl3 \
    libsqlite3-0 \
    curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --no-create-home --shell /usr/sbin/nologin awapi

WORKDIR /app
COPY --from=builder /src/awapi/awapi-server/target/release/awapi-server /usr/local/bin/awapi-server

RUN mkdir -p /data && chown -R awapi:awapi /data /app

ENV AWAPI_ADDR=0.0.0.0:8080
ENV AWAPI_DATA_DIR=/data
ENV AWAPI_SESSION_STORAGE=unified
ENV AWAPI_LOG_LEVEL=info,awapi_server=debug

EXPOSE 8080
VOLUME ["/data"]

USER awapi

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/health || exit 1

ENTRYPOINT ["awapi-server"]
