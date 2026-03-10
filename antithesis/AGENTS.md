This directory contains the Antithesis harness for `redis-rust`.

- `Dockerfile`: multi-stage build for the replicated redis-rust node image and the workload image.
- `config/docker-compose.yaml`: three-node compose deployment plus the workload container used by Test Composer.
- `config/Dockerfile`: scratch config image for Snouty uploads.
- `entrypoint-workload.sh`: waits for the cluster to become healthy, emits `setup_complete`, then stays alive for Test Composer.
- `setup-complete.sh`: JSONL fallback setup signal emitter.
- `test.sh`: local dry-run harness for compose plus representative Test Composer commands.
- `submit.sh`: builds images, tags them, and launches an Antithesis run via `snouty`.
- `test-composer/redis-cluster/`: command files copied into `/opt/antithesis/test/v1/redis-cluster/`.
- `notebook/`: implementation notes and deployment decisions.
