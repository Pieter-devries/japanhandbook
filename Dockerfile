# Multi-stage Pure-Rust build for JapanHandbook (japanhandbook-server + japanhandbook CLI)
FROM rust:1-bookworm@sha256:348bbd81d9ca743b08e1093f830fb4c0460cedbf34e99689bb8f68872a33efd8 AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev libsqlite3-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src

# Cache crate dependencies separately so UI/source rebuilds take ~5 seconds
COPY Cargo.toml Cargo.lock build.rs ./
RUN mkdir -p src/bin && \
    echo "pub fn _stub() {}" > src/lib.rs && \
    echo "fn main() {}" > src/main.rs && \
    echo "fn main() {}" > src/bin/japanhandbook.rs && \
    cargo build --release --locked --bins && \
    rm -rf src

COPY src ./src
COPY web ./web
RUN touch src/lib.rs src/main.rs src/bin/japanhandbook.rs && cargo build --release --locked --bins

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS runtime

RUN apt-get update && apt-get upgrade -y --no-install-recommends && apt-get install -y --no-install-recommends \
    libsqlite3-0 sqlite3 libssl3 ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 10001 japanhandbook

WORKDIR /app
COPY --from=builder /src/target/release/japanhandbook-server /usr/local/bin/japanhandbook-server
COPY --from=builder /src/target/release/japanhandbook /usr/local/bin/japanhandbook
COPY web /app/web
COPY guides /app/guides
COPY areas /app/areas
COPY packets /app/packets
COPY data_sources /app/data_sources
COPY translations /app/translations

RUN mkdir -p /data && chown -R root:root /app && chmod -R a-w /app && chown -R japanhandbook:japanhandbook /data

USER japanhandbook
ENV HOST=0.0.0.0 \
    PORT=3000 \
    DATA_DIR=/data \
    WEB_DIR=/app/web \
    CONTENT_DIR=/app \
    TMPDIR=/tmp \
    TRUST_PROXY=false \
    TRUST_CF_CONNECTING_IP=false \
    RATE_LIMIT_MAX_REQUESTS=240 \
    AUTH_RATE_LIMIT_MAX=20 \
    NOT_FOUND_RATE_LIMIT_MAX=30 \
    LOG_LEVEL=info

EXPOSE 3000
CMD ["/usr/local/bin/japanhandbook-server"]
