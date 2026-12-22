FROM rust:1.100.0-slim-bookworm AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY app/src-tauri ./app/src-tauri
RUN cargo build --locked --release -p furnace-server

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl sqlite3 iputils-ping iputils-arping iproute2 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home furnace \
    && mkdir -p /data \
    && chown furnace:furnace /data

WORKDIR /data
COPY --from=builder /src/target/release/furnace-server /usr/local/bin/furnace-server
COPY docker/entrypoint.sh /usr/local/bin/furnace-entrypoint.sh
RUN chmod 755 /usr/local/bin/furnace-entrypoint.sh

USER furnace
VOLUME ["/data"]
EXPOSE 8787

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl --fail --silent http://127.0.0.1:8787/api/health || exit 1

ENTRYPOINT ["/usr/local/bin/furnace-entrypoint.sh"]
CMD ["/data/furnace-server.json"]
