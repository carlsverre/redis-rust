use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::fmt::{Display, Formatter};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};

type DynError = Box<dyn Error + Send + Sync>;

const DEFAULT_NODE_LIST: &str = "redis-node-0:6379,redis-node-1:6379,redis-node-2:6379";
const DEFAULT_PREFIX: &str = "ant";
const READY_TIMEOUT_SECS: u64 = 45;
const CONVERGENCE_TIMEOUT_SECS: u64 = 20;
const IO_TIMEOUT_SECS: u64 = 5;
const RETRY_ATTEMPTS: usize = 6;
const RETRY_DELAY_MS: u64 = 250;

#[derive(Debug, Clone, PartialEq, Eq)]
enum RespValue {
    Simple(String),
    Error(String),
    Integer(i64),
    Bulk(Option<Vec<u8>>),
    Array(Option<Vec<RespValue>>),
}

#[derive(Debug)]
struct WorkloadError(String);

impl Display for WorkloadError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for WorkloadError {}

#[derive(Clone)]
struct WorkloadConfig {
    nodes: Vec<String>,
    prefix: String,
    seed: u64,
}

impl WorkloadConfig {
    fn from_env() -> Result<Self, DynError> {
        let nodes = env::var("REDIS_CLUSTER_NODES")
            .unwrap_or_else(|_| DEFAULT_NODE_LIST.to_string())
            .split(',')
            .map(str::trim)
            .filter(|addr| !addr.is_empty())
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();

        if nodes.is_empty() {
            return Err(Box::new(WorkloadError(
                "REDIS_CLUSTER_NODES must contain at least one host:port".to_string(),
            )));
        }

        let prefix = env::var("WORKLOAD_PREFIX").unwrap_or_else(|_| DEFAULT_PREFIX.to_string());
        let seed = env::var("WORKLOAD_SEED")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0xA11CE55);

        Ok(Self {
            nodes,
            prefix,
            seed,
        })
    }

    fn key(&self, category: &str, idx: usize) -> String {
        format!("{}:{}:{}", self.prefix, category, idx)
    }

    fn string_key(&self, owner: usize, idx: usize) -> String {
        format!("{}:string:{}:{}", self.prefix, owner, idx)
    }

    fn hot_key(&self, owner: usize, idx: usize) -> String {
        format!("{}:hot:{}:{}", self.prefix, owner, idx)
    }

    fn hash_key(&self, owner: usize, idx: usize) -> String {
        format!("{}:hash:{}:{}", self.prefix, owner, idx)
    }

    fn counter_key(&self, owner: usize, idx: usize) -> String {
        format!("{}:counter:{}:{}", self.prefix, owner, idx)
    }
}

#[tokio::main]
async fn main() -> Result<(), DynError> {
    let config = WorkloadConfig::from_env()?;
    let action = infer_action()?;

    match action.as_str() {
        "wait-ready" => wait_ready(&config).await,
        "first_initialize_cluster" => initialize_cluster(&config).await,
        "parallel_driver_string_workload" => string_workload(&config).await,
        "parallel_driver_hot_key_contention" => hot_key_contention(&config).await,
        "parallel_driver_counter_workload" => counter_workload(&config).await,
        "parallel_driver_hash_set_workload" => hash_set_workload(&config).await,
        "anytime_check_cluster_health" => check_cluster_health(&config).await,
        "eventually_verify_replication" => verify_replication(&config).await,
        "finally_verify_replication" => verify_replication(&config).await,
        "debug_cross_node_overwrite_repro" => debug_cross_node_overwrite_repro(&config).await,
        other => {
            Err(Box::new(WorkloadError(format!("unknown workload action: {}", other))) as DynError)
        }
    }
}

fn infer_action() -> Result<String, DynError> {
    if let Some(action) = env::args().nth(1) {
        return Ok(action);
    }

    let exe = env::current_exe()?;
    let file_name = exe
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| WorkloadError("failed to inspect executable name".to_string()))?;
    Ok(file_name.to_string())
}

async fn wait_ready(config: &WorkloadConfig) -> Result<(), DynError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(READY_TIMEOUT_SECS);
    while tokio::time::Instant::now() < deadline {
        let mut all_ready = true;
        for node in &config.nodes {
            match run_command(node, &["PING"]).await {
                Ok(RespValue::Simple(value)) if value == "PONG" => {}
                Ok(other) => {
                    all_ready = false;
                    println!("node {} not ready yet: {:?}", node, other);
                    break;
                }
                Err(err) => {
                    all_ready = false;
                    println!("node {} not ready yet: {}", node, err);
                    break;
                }
            }
        }

        if all_ready {
            println!("all nodes ready: {:?}", config.nodes);
            return Ok(());
        }

        sleep(Duration::from_millis(500)).await;
    }

    Err(Box::new(WorkloadError(format!(
        "cluster did not become ready within {} seconds",
        READY_TIMEOUT_SECS
    ))))
}

async fn initialize_cluster(config: &WorkloadConfig) -> Result<(), DynError> {
    wait_ready(config).await?;

    for node in &config.nodes {
        expect_ok(run_command(node, &["FLUSHALL"]).await?, "FLUSHALL")?;
    }

    for idx in 0..24 {
        let node = &config.nodes[idx % config.nodes.len()];
        let key = config.key("seed", idx);
        let value = format!("value-{}", idx);
        expect_ok(run_command(node, &["SET", &key, &value]).await?, "SET")?;
        assert_string_eq(
            run_command(node, &["GET", &key]).await?,
            &value,
            "GET after SET",
        )?;
    }

    for idx in 0..8 {
        let node = &config.nodes[idx % config.nodes.len()];
        let owner = idx % config.nodes.len();
        let hash_key = config.hash_key(owner, idx);
        expect_integer(
            run_command(
                node,
                &["HSET", &hash_key, "owner", &format!("node-{}", idx)],
            )
            .await?,
            "HSET owner",
        )?;
        expect_integer(
            run_command(node, &["HSET", &hash_key, "epoch", &idx.to_string()]).await?,
            "HSET epoch",
        )?;
    }

    for idx in 0..8 {
        let node = &config.nodes[idx % config.nodes.len()];
        let owner = idx % config.nodes.len();
        let counter_key = config.counter_key(owner, idx);
        expect_ok(
            run_command(node, &["SET", &counter_key, "0"]).await?,
            "counter seed SET",
        )?;
    }

    verify_replication(config).await?;
    println!("cluster initialized");
    Ok(())
}

async fn string_workload(config: &WorkloadConfig) -> Result<(), DynError> {
    let mut rng = StdRng::seed_from_u64(config.seed ^ 0x5151_0001);

    for step in 0..160 {
        let owner = step % config.nodes.len();
        let node = &config.nodes[owner];
        let idx = rng.gen_range(0..16);
        let key = config.string_key(owner, idx);
        let value = format!("string-{}-{}-{}", owner, step, idx);
        expect_ok(
            run_command(node, &["SET", &key, &value]).await?,
            "SET string",
        )?;

        if step % 4 == 0 {
            assert_string_eq(
                run_command(node, &["GET", &key]).await?,
                &value,
                "GET string",
            )?;
        }

        if step % 9 == 0 {
            let key_b = config.key("seed", step % 24);
            match run_command(node, &["MGET", &key, &key_b]).await? {
                RespValue::Array(Some(values)) if values.len() == 2 => {}
                other => {
                    return Err(Box::new(WorkloadError(format!(
                        "unexpected MGET response: {:?}",
                        other
                    ))))
                }
            }
        }
    }

    Ok(())
}

async fn hot_key_contention(config: &WorkloadConfig) -> Result<(), DynError> {
    let mut rng = StdRng::seed_from_u64(config.seed ^ 0xCAFE_0002);

    for step in 0..120 {
        let owner = (step + 1) % config.nodes.len();
        let node = &config.nodes[owner];
        let hot_key = config.hot_key(owner, rng.gen_range(0..4));
        let value = format!("writer:{}:step:{}", owner, step);
        expect_ok(
            run_command(node, &["SET", &hot_key, &value]).await?,
            "SET hot key",
        )?;

        if step % 7 == 0 {
            let _ = run_command(node, &["GET", &hot_key]).await?;
        }
    }

    Ok(())
}

async fn counter_workload(config: &WorkloadConfig) -> Result<(), DynError> {
    let mut rng = StdRng::seed_from_u64(config.seed ^ 0xBEEF_0003);

    for step in 0..180 {
        let owner = step % config.nodes.len();
        let node = &config.nodes[owner];
        let counter = config.counter_key(owner, rng.gen_range(0..4));
        expect_integer(
            run_command(node, &["INCR", &counter]).await?,
            "INCR counter",
        )?;

        if step % 10 == 0 {
            let value = run_command(node, &["GET", &counter]).await?;
            match value {
                RespValue::Bulk(Some(bytes)) if parse_i64(&bytes).is_ok() => {}
                other => {
                    return Err(Box::new(WorkloadError(format!(
                        "counter {} is not readable as integer: {:?}",
                        counter, other
                    ))))
                }
            }
        }
    }

    Ok(())
}

async fn hash_set_workload(config: &WorkloadConfig) -> Result<(), DynError> {
    let mut rng = StdRng::seed_from_u64(config.seed ^ 0xDEAD_0004);

    for step in 0..140 {
        let owner = (step + 2) % config.nodes.len();
        let node = &config.nodes[owner];
        let idx = rng.gen_range(0..4);
        let hash_key = config.hash_key(owner, idx);
        let field = format!("field-{}", step % 5);
        let value = format!("value-{}-{}", owner, step);
        expect_integer(
            run_command(node, &["HSET", &hash_key, &field, &value]).await?,
            "HSET",
        )?;

        if step % 11 == 0 {
            match run_command(node, &["HGETALL", &hash_key]).await? {
                RespValue::Array(Some(_)) => {}
                other => {
                    return Err(Box::new(WorkloadError(format!(
                        "unexpected HGETALL response: {:?}",
                        other
                    ))))
                }
            }
        }
    }

    Ok(())
}

async fn check_cluster_health(config: &WorkloadConfig) -> Result<(), DynError> {
    wait_ready(config).await?;
    for node in &config.nodes {
        match run_command(node, &["PING"]).await? {
            RespValue::Simple(value) if value == "PONG" => {}
            other => {
                return Err(Box::new(WorkloadError(format!(
                    "unexpected PING response from {}: {:?}",
                    node, other
                ))))
            }
        }

        match run_command(node, &["INFO"]).await? {
            RespValue::Bulk(Some(bytes)) if !bytes.is_empty() => {}
            other => {
                return Err(Box::new(WorkloadError(format!(
                    "unexpected INFO response from {}: {:?}",
                    node, other
                ))))
            }
        }
    }
    Ok(())
}

async fn debug_cross_node_overwrite_repro(config: &WorkloadConfig) -> Result<(), DynError> {
    wait_ready(config).await?;

    for node in &config.nodes {
        expect_ok(run_command(node, &["FLUSHALL"]).await?, "FLUSHALL")?;
    }

    let key = format!("{}:debug:overwrite", config.prefix);
    let rounds = 12usize;

    for round in 0..rounds {
        for (owner, node) in config.nodes.iter().enumerate() {
            let value = format!("round-{}-node-{}", round, owner);
            expect_ok(
                run_command(node, &["SET", &key, &value]).await?,
                "debug SET",
            )?;
        }
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while tokio::time::Instant::now() < deadline {
        let mut values = Vec::with_capacity(config.nodes.len());
        for node in &config.nodes {
            values.push(normalize_bulk(run_command(node, &["GET", &key]).await?)?);
        }

        println!("debug overwrite values: {:?}", values);

        if values.windows(2).all(|pair| pair[0] == pair[1]) {
            println!("debug overwrite converged to {:?} within 60s", values[0]);
            return Ok(());
        }

        sleep(Duration::from_millis(500)).await;
    }

    Err(Box::new(WorkloadError(format!(
        "debug overwrite failed to converge within 60s for key {}",
        key
    ))))
}

async fn verify_replication(config: &WorkloadConfig) -> Result<(), DynError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(CONVERGENCE_TIMEOUT_SECS);
    let mut last_error = String::new();

    while tokio::time::Instant::now() < deadline {
        match compare_cluster_state(config).await {
            Ok(()) => {
                println!("replication converged across {:?}", config.nodes);
                return Ok(());
            }
            Err(err) => {
                last_error = err.to_string();
                sleep(Duration::from_millis(500)).await;
            }
        }
    }

    Err(Box::new(WorkloadError(format!(
        "replication did not converge within {} seconds: {}",
        CONVERGENCE_TIMEOUT_SECS, last_error
    ))))
}

async fn compare_cluster_state(config: &WorkloadConfig) -> Result<(), DynError> {
    let baseline_node = &config.nodes[0];
    let baseline = snapshot_node(config, baseline_node).await?;

    for node in config.nodes.iter().skip(1) {
        let current = snapshot_node(config, node).await?;
        if baseline != current {
            for (key, baseline_value) in &baseline {
                let current_value = current.get(key).map(String::as_str).unwrap_or("<missing>");
                if current_value != baseline_value {
                    println!(
                        "mismatch key={} baseline_node={} baseline_value={:?} node={} node_value={:?}",
                        key, baseline_node, baseline_value, node, current_value
                    );
                    break;
                }
            }
            return Err(Box::new(WorkloadError(format!(
                "state mismatch between {} and {}",
                baseline_node, node
            ))));
        }
    }

    Ok(())
}

async fn snapshot_node(
    config: &WorkloadConfig,
    node: &str,
) -> Result<BTreeMap<String, String>, DynError> {
    let mut snapshot = BTreeMap::new();

    for idx in 0..24 {
        let key = config.key("seed", idx);
        snapshot.insert(
            key.clone(),
            normalize_bulk(run_command(node, &["GET", &key]).await?)?,
        );
    }

    for owner in 0..config.nodes.len() {
        for idx in 0..16 {
            let key = config.string_key(owner, idx);
            snapshot.insert(
                key.clone(),
                normalize_bulk(run_command(node, &["GET", &key]).await?)?,
            );
        }
    }

    for owner in 0..config.nodes.len() {
        for idx in 0..4 {
            let key = config.hot_key(owner, idx);
            snapshot.insert(
                key.clone(),
                normalize_bulk(run_command(node, &["GET", &key]).await?)?,
            );
        }
    }

    for owner in 0..config.nodes.len() {
        for idx in 0..4 {
            let key = config.counter_key(owner, idx);
            snapshot.insert(
                key.clone(),
                normalize_bulk(run_command(node, &["GET", &key]).await?)?,
            );
        }
    }

    for owner in 0..config.nodes.len() {
        for idx in 0..4 {
            let key = config.hash_key(owner, idx);
            snapshot.insert(
                key.clone(),
                normalize_hgetall(run_command(node, &["HGETALL", &key]).await?)?,
            );
        }
    }

    Ok(snapshot)
}

async fn run_command(node: &str, args: &[&str]) -> Result<RespValue, DynError> {
    let payload = encode_command(args);
    let mut last_error = String::new();

    for attempt in 0..RETRY_ATTEMPTS {
        match timeout(
            Duration::from_secs(IO_TIMEOUT_SECS),
            TcpStream::connect(node),
        )
        .await
        {
            Ok(Ok(mut stream)) => {
                if let Err(err) = stream.write_all(&payload).await {
                    last_error = err.to_string();
                } else if let Err(err) = stream.flush().await {
                    last_error = err.to_string();
                } else {
                    match timeout(Duration::from_secs(IO_TIMEOUT_SECS), read_resp(&mut stream))
                        .await
                    {
                        Ok(Ok(RespValue::Error(err))) => {
                            return Err(Box::new(WorkloadError(format!(
                                "redis error from {} on {:?}: {}",
                                node, args, err
                            ))))
                        }
                        Ok(Ok(value)) => return Ok(value),
                        Ok(Err(err)) => last_error = err.to_string(),
                        Err(_) => last_error = "timed out reading response".to_string(),
                    }
                }
            }
            Ok(Err(err)) => last_error = err.to_string(),
            Err(_) => last_error = "timed out opening connection".to_string(),
        }

        if attempt + 1 < RETRY_ATTEMPTS {
            sleep(Duration::from_millis(RETRY_DELAY_MS)).await;
        }
    }

    Err(Box::new(WorkloadError(format!(
        "command {:?} against {} failed after {} attempts: {}",
        args, node, RETRY_ATTEMPTS, last_error
    ))))
}

fn encode_command(args: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(format!("*{}\r\n", args.len()).as_bytes());
    for arg in args {
        out.extend_from_slice(format!("${}\r\n", arg.len()).as_bytes());
        out.extend_from_slice(arg.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out
}

async fn read_resp(stream: &mut TcpStream) -> Result<RespValue, DynError> {
    let prefix = read_byte(stream).await?;
    match prefix {
        b'+' => Ok(RespValue::Simple(read_line(stream).await?)),
        b'-' => Ok(RespValue::Error(read_line(stream).await?)),
        b':' => Ok(RespValue::Integer(read_line(stream).await?.parse::<i64>()?)),
        b'$' => {
            let len = read_line(stream).await?.parse::<isize>()?;
            if len < 0 {
                Ok(RespValue::Bulk(None))
            } else {
                let bytes = read_exact(stream, len as usize).await?;
                expect_crlf(stream).await?;
                Ok(RespValue::Bulk(Some(bytes)))
            }
        }
        b'*' => {
            let len = read_line(stream).await?.parse::<isize>()?;
            if len < 0 {
                Ok(RespValue::Array(None))
            } else {
                let mut items = Vec::with_capacity(len as usize);
                for _ in 0..len {
                    items.push(Box::pin(read_resp(stream)).await?);
                }
                Ok(RespValue::Array(Some(items)))
            }
        }
        other => Err(Box::new(WorkloadError(format!(
            "unsupported RESP prefix byte: {}",
            other
        )))),
    }
}

async fn read_byte(stream: &mut TcpStream) -> Result<u8, DynError> {
    let mut buf = [0u8; 1];
    stream.read_exact(&mut buf).await?;
    Ok(buf[0])
}

async fn read_line(stream: &mut TcpStream) -> Result<String, DynError> {
    let mut out = Vec::new();
    loop {
        let byte = read_byte(stream).await?;
        if byte == b'\r' {
            let next = read_byte(stream).await?;
            if next != b'\n' {
                return Err(Box::new(WorkloadError(
                    "malformed RESP line terminator".to_string(),
                )));
            }
            return Ok(String::from_utf8(out)?);
        }
        out.push(byte);
    }
}

async fn read_exact(stream: &mut TcpStream, len: usize) -> Result<Vec<u8>, DynError> {
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await?;
    Ok(buf)
}

async fn expect_crlf(stream: &mut TcpStream) -> Result<(), DynError> {
    let mut crlf = [0u8; 2];
    stream.read_exact(&mut crlf).await?;
    if crlf == [b'\r', b'\n'] {
        Ok(())
    } else {
        Err(Box::new(WorkloadError(
            "missing CRLF after bulk string".to_string(),
        )))
    }
}

fn expect_ok(value: RespValue, context: &str) -> Result<(), DynError> {
    match value {
        RespValue::Simple(msg) if msg == "OK" => Ok(()),
        other => Err(Box::new(WorkloadError(format!(
            "{} expected +OK, got {:?}",
            context, other
        )))),
    }
}

fn expect_integer(value: RespValue, context: &str) -> Result<i64, DynError> {
    match value {
        RespValue::Integer(n) => Ok(n),
        other => Err(Box::new(WorkloadError(format!(
            "{} expected integer response, got {:?}",
            context, other
        )))),
    }
}

fn assert_string_eq(value: RespValue, expected: &str, context: &str) -> Result<(), DynError> {
    match value {
        RespValue::Bulk(Some(bytes)) if bytes == expected.as_bytes() => Ok(()),
        other => Err(Box::new(WorkloadError(format!(
            "{} expected {:?}, got {:?}",
            context, expected, other
        )))),
    }
}

fn normalize_bulk(value: RespValue) -> Result<String, DynError> {
    match value {
        RespValue::Bulk(Some(bytes)) => Ok(String::from_utf8(bytes)?),
        RespValue::Bulk(None) => Ok("<nil>".to_string()),
        other => Err(Box::new(WorkloadError(format!(
            "expected bulk response, got {:?}",
            other
        )))),
    }
}

fn normalize_hgetall(value: RespValue) -> Result<String, DynError> {
    match value {
        RespValue::Array(Some(items)) => {
            let mut pairs = Vec::new();
            let mut iter = items.into_iter();
            while let Some(field) = iter.next() {
                let Some(val) = iter.next() else {
                    return Err(Box::new(WorkloadError(
                        "HGETALL returned odd number of elements".to_string(),
                    )));
                };
                pairs.push(format!(
                    "{}={}",
                    bulk_to_string(field)?,
                    bulk_to_string(val)?
                ));
            }
            pairs.sort();
            Ok(pairs.join("|"))
        }
        RespValue::Array(None) => Ok(String::new()),
        other => Err(Box::new(WorkloadError(format!(
            "expected HGETALL array response, got {:?}",
            other
        )))),
    }
}

fn bulk_to_string(value: RespValue) -> Result<String, DynError> {
    match value {
        RespValue::Bulk(Some(bytes)) => Ok(String::from_utf8(bytes)?),
        RespValue::Bulk(None) => Ok("<nil>".to_string()),
        other => Err(Box::new(WorkloadError(format!(
            "expected bulk value, got {:?}",
            other
        )))),
    }
}

fn parse_i64(bytes: &[u8]) -> Result<i64, DynError> {
    let s = std::str::from_utf8(bytes)?;
    Ok(s.parse::<i64>()?)
}
