#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "Usage: $0 [--duration minutes] [--desc <description>]" >&2
}

DURATION="60"
USER_DESCRIPTION=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --duration)
      if [[ $# -lt 2 ]]; then
        echo "Missing value for --duration" >&2
        usage
        exit 2
      fi
      DURATION="$2"
      shift 2
      ;;
    --desc)
      if [[ $# -lt 2 ]]; then
        echo "Missing value for --desc" >&2
        usage
        exit 2
      fi
      USER_DESCRIPTION="$2"
      shift 2
      ;;
    -*)
      echo "Unknown option: $1" >&2
      usage
      exit 2
      ;;
    *)
      echo "Unexpected argument: $1" >&2
      usage
      exit 2
      ;;
  esac
done

if [[ -z "${ANTITHESIS_REPOSITORY:-}" ]]; then
  echo "ANTITHESIS_REPOSITORY must be set in the environment." >&2
  exit 1
fi

if ! command -v snouty >/dev/null 2>&1; then
  echo "snouty is required to launch Antithesis runs. Install it from https://github.com/orbitinghail/snouty" >&2
  exit 1
fi

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
GIT_REV="$(git rev-parse --short=12 HEAD)"
NODE_IMAGE="${ANTITHESIS_REPOSITORY}/redis-rust-antithesis-node"
WORKLOAD_IMAGE="${ANTITHESIS_REPOSITORY}/redis-rust-antithesis-workload"

docker build -f "${SCRIPT_DIR}/Dockerfile" --target server -t "${NODE_IMAGE}:${GIT_REV}" "${REPO_ROOT}"
docker build -f "${SCRIPT_DIR}/Dockerfile" --target workload -t "${WORKLOAD_IMAGE}:${GIT_REV}" "${REPO_ROOT}"

PROJECT_NAME="redis-rust-replication"
RUN_DESCRIPTION="$PROJECT_NAME (rev ${GIT_REV})"
if [[ -n "$USER_DESCRIPTION" ]]; then
  RUN_DESCRIPTION="${RUN_DESCRIPTION} - ${USER_DESCRIPTION}"
fi

NODE_IMAGE="${NODE_IMAGE}" \
WORKLOAD_IMAGE="${WORKLOAD_IMAGE}" \
IMAGE_TAG="${GIT_REV}" \
snouty run \
  --webhook basic_test \
  --config antithesis/config \
  --test-name "$PROJECT_NAME" \
  --description "$RUN_DESCRIPTION" \
  --duration "$DURATION"
