# Components

## Services

- `redis-node-0`
- `redis-node-1`
- `redis-node-2`

Each service runs the real `server-persistent` binary with:

- `REPLICATION_ENABLED=true`
- `CLUSTER_SIZE=3`
- `REPLICATION_PEERS=<other two gossip endpoints>`
- `REDIS_PORT=6379`
- `GOSSIP_PORT=7000`
- `REDIS_STORE_TYPE=memory`

## Client / workload

- `workload`

Runs `antithesis-workload wait-ready`, emits `setup_complete`, then sleeps.
The same compiled binary is copied into Test Composer command filenames so commands are Rust executables, not shell logic.

## Test template

Single template: `redis-cluster`

Commands:

- `first_initialize_cluster`
- `parallel_driver_string_workload`
- `parallel_driver_hot_key_contention`
- `parallel_driver_counter_workload`
- `parallel_driver_hash_set_workload`
- `anytime_check_cluster_health`
- `eventually_verify_replication`
- `finally_verify_replication`

## Local validation

`antithesis/test.sh` will:

- build the node and workload images
- start the compose deployment
- run representative commands in a sensible order
- tear the deployment down
