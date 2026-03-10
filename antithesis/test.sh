#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
COMPOSE_FILE="${SCRIPT_DIR}/config/docker-compose.yaml"
COMPOSE_WAIT_TIMEOUT_SECONDS="60"
NODE_IMAGE="${NODE_IMAGE:-redis-rust-antithesis-node}"
WORKLOAD_IMAGE="${WORKLOAD_IMAGE:-redis-rust-antithesis-workload}"
IMAGE_TAG="${IMAGE_TAG:-dev}"

compose() {
  if command -v podman &>/dev/null; then
    podman compose -f "${COMPOSE_FILE}" "$@"
  else
    docker compose -f "${COMPOSE_FILE}" "$@"
  fi
}

build_images() {
  docker build -f "${SCRIPT_DIR}/Dockerfile" --target server -t "${NODE_IMAGE}:${IMAGE_TAG}" "${REPO_ROOT}"
  docker build -f "${SCRIPT_DIR}/Dockerfile" --target workload -t "${WORKLOAD_IMAGE}:${IMAGE_TAG}" "${REPO_ROOT}"
}

run_cmd() {
  compose exec -T workload "$@"
}

cleanup() {
  compose down -v >/dev/null 2>&1 || true
}

trap cleanup EXIT

build_images

if ! compose up -d --wait --wait-timeout "${COMPOSE_WAIT_TIMEOUT_SECONDS}"; then
  echo "Timed out waiting for compose services to become ready." >&2
  compose logs --no-color --tail=200 >&2 || true
  exit 1
fi

run_cmd /opt/antithesis/test/v1/redis-cluster/first_initialize_cluster
run_cmd /opt/antithesis/test/v1/redis-cluster/parallel_driver_string_workload
run_cmd /opt/antithesis/test/v1/redis-cluster/eventually_verify_replication
run_cmd /opt/antithesis/test/v1/redis-cluster/parallel_driver_hot_key_contention
run_cmd /opt/antithesis/test/v1/redis-cluster/eventually_verify_replication
run_cmd /opt/antithesis/test/v1/redis-cluster/parallel_driver_counter_workload
run_cmd /opt/antithesis/test/v1/redis-cluster/eventually_verify_replication
run_cmd /opt/antithesis/test/v1/redis-cluster/parallel_driver_hash_set_workload
run_cmd /opt/antithesis/test/v1/redis-cluster/eventually_verify_replication
run_cmd /opt/antithesis/test/v1/redis-cluster/anytime_check_cluster_health
run_cmd /opt/antithesis/test/v1/redis-cluster/finally_verify_replication
