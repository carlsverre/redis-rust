FROM rust:1.93-slim-bookworm AS builder

RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    build-essential \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY Cargo.toml Cargo.lock* ./

RUN mkdir -p src/bin benches && \
    echo "fn main() {}" > src/main.rs && \
    echo "fn main() {}" > src/bin/server_persistent.rs && \
    echo "fn main() {}" > src/bin/antithesis_workload.rs && \
    echo "fn main() {}" > benches/hot_paths.rs && \
    echo "" > src/lib.rs && \
    cargo build --release --features s3 --bin server-persistent --bin antithesis-workload 2>/dev/null || true && \
    rm -rf src benches target/release/.fingerprint/redis-sim-* \
           target/release/server-persistent target/release/antithesis-workload \
           target/release/deps/redis_sim-* target/release/deps/libredis_sim* \
           target/release/incremental/redis_sim-*

COPY src ./src
COPY benches ./benches
RUN cargo build --release --features s3 --bin server-persistent --bin antithesis-workload

FROM debian:bookworm-slim AS server

RUN apt-get update && apt-get install -y \
    ca-certificates \
    netcat-openbsd \
    && rm -rf /var/lib/apt/lists/*

RUN groupadd -r -g 999 redis && useradd -r -g redis -u 999 redis
RUN mkdir -p /data && chown redis:redis /data
WORKDIR /data

COPY --from=builder /app/target/release/server-persistent /usr/local/bin/server-persistent

ENV REDIS_PORT=6379 \
    REDIS_STORE_TYPE=memory \
    GOSSIP_PORT=7000 \
    CLUSTER_SIZE=3 \
    REPLICATION_ENABLED=true

USER redis

EXPOSE 6379 7000 6380

HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=10 \
    CMD printf '*1\r\n$4\r\nPING\r\n' | nc -q1 localhost 6379 | grep -q "PONG" || exit 1

ENTRYPOINT ["server-persistent"]

FROM debian:bookworm-slim AS workload

RUN apt-get update && apt-get install -y \
    bash \
    ca-certificates \
    curl \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/antithesis-workload /usr/local/bin/antithesis-workload
COPY antithesis/setup-complete.sh /opt/antithesis/setup-complete.sh
COPY antithesis/entrypoint-workload.sh /opt/antithesis/entrypoint-workload.sh
COPY --from=builder /app/target/release/antithesis-workload /opt/antithesis/test/v1/redis-cluster/first_initialize_cluster
COPY --from=builder /app/target/release/antithesis-workload /opt/antithesis/test/v1/redis-cluster/parallel_driver_string_workload
COPY --from=builder /app/target/release/antithesis-workload /opt/antithesis/test/v1/redis-cluster/parallel_driver_hot_key_contention
COPY --from=builder /app/target/release/antithesis-workload /opt/antithesis/test/v1/redis-cluster/parallel_driver_counter_workload
COPY --from=builder /app/target/release/antithesis-workload /opt/antithesis/test/v1/redis-cluster/parallel_driver_hash_set_workload
COPY --from=builder /app/target/release/antithesis-workload /opt/antithesis/test/v1/redis-cluster/anytime_check_cluster_health
COPY --from=builder /app/target/release/antithesis-workload /opt/antithesis/test/v1/redis-cluster/eventually_verify_replication
COPY --from=builder /app/target/release/antithesis-workload /opt/antithesis/test/v1/redis-cluster/finally_verify_replication

RUN chmod +x /opt/antithesis/setup-complete.sh \
    /opt/antithesis/entrypoint-workload.sh \
    /opt/antithesis/test/v1/redis-cluster/first_initialize_cluster \
    /opt/antithesis/test/v1/redis-cluster/parallel_driver_string_workload \
    /opt/antithesis/test/v1/redis-cluster/parallel_driver_hot_key_contention \
    /opt/antithesis/test/v1/redis-cluster/parallel_driver_counter_workload \
    /opt/antithesis/test/v1/redis-cluster/parallel_driver_hash_set_workload \
    /opt/antithesis/test/v1/redis-cluster/anytime_check_cluster_health \
    /opt/antithesis/test/v1/redis-cluster/eventually_verify_replication \
    /opt/antithesis/test/v1/redis-cluster/finally_verify_replication

ENV REDIS_CLUSTER_NODES=redis-node-0:6379,redis-node-1:6379,redis-node-2:6379 \
    WORKLOAD_PREFIX=ant

ENTRYPOINT ["/opt/antithesis/entrypoint-workload.sh"]
