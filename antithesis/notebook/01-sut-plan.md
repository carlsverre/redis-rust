# Antithesis SUT Plan

## Goal

Exercise the real `server-persistent` multi-node replication path under Antithesis with a dense workload, not the Maelstrom demo path and not the deterministic simulator.

## Selected topology

- 3 `server-persistent` nodes
- in-memory storage (`REDIS_STORE_TYPE=memory`)
- replication enabled on every node
- one workload container that stays up and hosts the Test Composer commands

This is the smallest topology that still validates the production gossip/CRDT replication path and exposes inter-node network faults.

## Why this topology

- The project already has DST and simulator coverage, so Antithesis should focus on the runtime distributed deployment.
- A 3-node cluster is enough to expose asymmetric packet loss, partitions, hangs, and restarts across replicas.
- In-memory mode removes MinIO/S3 noise from the first harness and keeps CPU budget on replication behavior.

## Properties targeted in the first harness

- Safety: Redis commands used by the workload should continue to return well-formed successful responses despite transient faults and reconnects.
- Safety: nodes should remain reachable via `PING` and `INFO` often enough for workload progress.
- Liveness: after a quiet period, all replicas should converge on the same observable values for the workload namespace.
- Liveness: seeded data written during setup should eventually be visible and consistent on all replicas.

## Minimal production code change

`server-persistent` already supports replication, but peer discovery assumed Kubernetes StatefulSet DNS only.
Added `REPLICATION_PEERS` so compose/Antithesis can use explicit service hostnames while preserving the Kubernetes path.
