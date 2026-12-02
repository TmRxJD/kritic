//! Bounded, content-free feature telemetry. Bytes are never represented as billed tokens.
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::Config;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Off,
    Aggregate,
    Features,
    Stages,
}

impl Level {
    pub fn parse(value: &str) -> Self {
        match value {
            "off" => Self::Off,
            "aggregate" => Self::Aggregate,
            "stages" => Self::Stages,
            _ => Self::Features,
        }
    }
}

#[derive(Default)]
struct Counters {
    emitted: AtomicU64,
    dropped: AtomicU64,
    write_errors: AtomicU64,
    persisted: AtomicU64,
}

enum Message {
    Event(Value),
    Flush(mpsc::Sender<()>),
}

struct Inner {
    level: Level,
    sender: Option<mpsc::SyncSender<Message>>,
    counters: Arc<Counters>,
    sequence: AtomicU64,
    instance: String,
}

#[derive(Clone)]
pub struct Telemetry(Arc<Inner>);

pub struct CallContext {
    telemetry: Telemetry,
    id: String,
    parent: Option<String>,
    feature: String,
    surface: &'static str,
    host: &'static str,
    sequence: AtomicU64,
    scope_hash: Option<String>,
    session_hash: Option<String>,
}

tokio::task_local! { static CURRENT: Arc<CallContext>; }

pub fn current_call_id() -> Option<String> {
    CURRENT.try_with(|c| c.id.clone()).ok()
}

pub struct CallGuard {
    context: Arc<CallContext>,
    start: Instant,
    input_bytes: Option<u64>,
    done: bool,
    cancelled: Box<dyn Fn() -> bool + Send + Sync>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn serialized_bytes(value: &impl Serialize) -> Option<u64> {
    struct Count(u64);
    impl Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len() as u64);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value).ok()?;
    Some(count.0)
}

impl Telemetry {
    pub fn enabled(&self) -> bool {
        self.0.level != Level::Off
    }
    pub fn new(cfg: &Config) -> Self {
        let level = Level::parse(&cfg.telemetry_level);
        let counters = Arc::new(Counters::default());
        let instance = format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let sender = if level == Level::Off {
            None
        } else {
            let (tx, rx) = mpsc::sync_channel(256);
            let dir = cfg.log_path.parent().unwrap_or(&cfg.home).join("features");
            let counts = counters.clone();
            let name = instance.clone();
            let max_bytes = cfg.telemetry_segment_bytes.clamp(16_384, 16_777_216);
            let max_segments = cfg.telemetry_max_segments.clamp(1, 64);
            match std::thread::Builder::new()
                .name("kritic-telemetry".into())
                .spawn(move || {
                    writer(rx, dir, name, counts, max_bytes, max_segments);
                }) {
                Ok(_) => Some(tx),
                Err(_) => {
                    counters.write_errors.fetch_add(1, Ordering::Relaxed);
                    None
                }
            }
        };
        Self(Arc::new(Inner {
            level,
            sender,
            counters,
            sequence: AtomicU64::new(0),
            instance,
        }))
    }

    fn emit(&self, value: Value) {
        if self.0.level == Level::Off {
            return;
        }
        self.0.counters.emitted.fetch_add(1, Ordering::Relaxed);
        if self
            .0
            .sender
            .as_ref()
            .is_none_or(|tx| tx.try_send(Message::Event(value)).is_err())
        {
            self.0.counters.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn health(&self) -> Value {
        let c = &self.0.counters;
        json!({"level":format!("{:?}",self.0.level).to_lowercase(),
            "emitted":c.emitted.load(Ordering::Relaxed),"persisted":c.persisted.load(Ordering::Relaxed),
            "dropped":c.dropped.load(Ordering::Relaxed),"write_errors":c.write_errors.load(Ordering::Relaxed),
            "content_recorded":false,"token_estimation":false,
            "coverage":"All MCP dispatch attempts; instrumented CLI, model and internal stage boundaries. External host events require enrollment."})
    }

    /// A bounded flush, never an unbounded shutdown wait or a new model call.
    pub fn flush(&self) -> bool {
        let Some(sender) = &self.0.sender else {
            return self.0.level == Level::Off;
        };
        let (tx, rx) = mpsc::channel();
        sender.try_send(Message::Flush(tx)).is_ok()
            && rx.recv_timeout(Duration::from_secs(2)).is_ok()
    }

    pub fn begin(
        &self,
        feature: &str,
        surface: &'static str,
        host: &'static str,
        input: &impl Serialize,
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> CallGuard {
        self.begin_scoped(feature, surface, host, input, None, cancelled)
    }

    pub fn begin_scoped(
        &self,
        feature: &str,
        surface: &'static str,
        host: &'static str,
        input: &impl Serialize,
        scope: Option<&str>,
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> CallGuard {
        let parent = CURRENT.try_with(|context| context.id.clone()).ok();
        let id = format!(
            "{}-{}",
            self.0.instance,
            self.0.sequence.fetch_add(1, Ordering::Relaxed)
        );
        let context = Arc::new(CallContext {
            telemetry: self.clone(),
            id,
            parent,
            feature: feature.into(),
            surface,
            host,
            sequence: AtomicU64::new(0),
            scope_hash: scope.map(identifier_hash),
            session_hash: std::env::var("KRITIC_TELEMETRY_SESSION_ID")
                .ok()
                .filter(|s| !s.is_empty())
                .map(|s| identifier_hash(&s)),
        });
        let guard = CallGuard {
            context,
            start: Instant::now(),
            input_bytes: if self.0.level == Level::Off {
                None
            } else {
                serialized_bytes(input)
            },
            done: false,
            cancelled: Box::new(cancelled),
        };
        guard.record("start", None, None, None);
        guard
    }
}

impl CallGuard {
    pub async fn scope<F: std::future::Future>(&self, future: F) -> F::Output {
        CURRENT.scope(self.context.clone(), future).await
    }

    pub fn sync_scope<T>(&self, f: impl FnOnce() -> T) -> T {
        CURRENT.sync_scope(self.context.clone(), f)
    }

    fn record(
        &self,
        phase: &str,
        outcome: Option<&str>,
        output: Option<u64>,
        domain: Option<bool>,
    ) {
        let c = &self.context;
        c.telemetry.emit(json!({"schema":1,"call_id":c.id,"parent_call_id":c.parent,
            "event_index":c.sequence.fetch_add(1,Ordering::Relaxed),"ts_ms":now_ms(),
            "surface":c.surface,"host":c.host,"feature":if c.telemetry.0.level==Level::Aggregate {None} else {Some(&c.feature)},
            "scope_hash":c.scope_hash,"session_hash":c.session_hash,"host_evidence":"client-supplied identity; not authentication",
            "phase":phase,"outcome":outcome,"duration_ms":self.start.elapsed().as_millis() as u64,
            "input_bytes":self.input_bytes,"output_bytes":output,"domain_approval":domain,
            "measurement_scope":"serialized_payload; excludes transport framing",
            "cancellation_requested":(self.cancelled)()}));
    }

    pub fn finish(&mut self, outcome: &str, output: Option<u64>, domain: Option<bool>) {
        self.record("end", Some(outcome), output, domain);
        self.done = true;
    }
}

fn identifier_hash(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        if !self.done {
            let outcome = if std::thread::panicking() {
                "panic"
            } else if (self.cancelled)() {
                "cancelled"
            } else {
                "abandoned"
            };
            self.record("end", Some(outcome), None, None);
        }
    }
}

fn writer(
    rx: mpsc::Receiver<Message>,
    dir: PathBuf,
    name: String,
    counters: Arc<Counters>,
    max_bytes: u64,
    max_segments: u64,
) {
    let mut file = None;
    let mut segment = 0;
    let mut bytes = 0;
    for message in rx {
        match message {
            Message::Flush(reply) => {
                if let Some(ref mut f) = file {
                    let _ = Write::flush(f);
                }
                let _ = reply.send(());
            }
            Message::Event(value) => {
                let Ok(mut data) = serde_json::to_vec(&value) else {
                    counters.write_errors.fetch_add(1, Ordering::Relaxed);
                    continue;
                };
                data.push(b'\n');
                if data.len() as u64 > max_bytes {
                    counters.dropped.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                if file.is_none() || bytes + data.len() as u64 > max_bytes {
                    if segment >= max_segments {
                        counters.dropped.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let opened = std::fs::create_dir_all(&dir).and_then(|()| {
                        std::fs::OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(dir.join(format!("feature-{name}-{segment}.jsonl")))
                    });
                    match opened {
                        Ok(opened) => {
                            file = Some(opened);
                            bytes = 0;
                            segment += 1;
                        }
                        Err(_) => {
                            counters.write_errors.fetch_add(1, Ordering::Relaxed);
                            counters.dropped.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    }
                }
                if let Some(f) = &mut file {
                    if f.write_all(&data).is_ok() {
                        bytes += data.len() as u64;
                        counters.persisted.fetch_add(1, Ordering::Relaxed);
                    } else {
                        counters.write_errors.fetch_add(1, Ordering::Relaxed);
                        counters.dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
    }
}

/// Attach only known scalar measurements; no raw errors, arguments, paths or outputs.
pub fn stage(name: &str, phase: &str, metrics: &Value) {
    let _ = CURRENT.try_with(|c| {
        if c.telemetry.0.level != Level::Stages {
            return;
        }
        let name = if name.len() <= 80
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_./-".contains(&b))
        {
            name
        } else {
            "unknown_stage"
        };
        let mut safe = serde_json::Map::new();
        for key in [
            "duration_ms",
            "latency_ms",
            "exit_code",
            "success",
            "approval",
            "returned_output_chars",
            "input_tokens",
            "output_tokens",
            "cached_input_tokens",
            "cache_write_input_tokens",
            "rows",
            "count",
        ] {
            if let Some(value) = metrics.get(key)
                && (value.is_number() || value.is_boolean() || value.is_null())
            {
                safe.insert(key.into(), value.clone());
            }
        }
        c.telemetry
            .emit(json!({"schema":1,"call_id":c.id,"parent_call_id":c.parent,
            "event_index":c.sequence.fetch_add(1,Ordering::Relaxed),"ts_ms":now_ms(),
            "surface":c.surface,"host":c.host,"feature":c.feature,"phase":"stage",
            "stage":name,"stage_phase":phase,"metrics":safe}));
    });
}

/// Provider counts are nullable and distinct from bytes and outer-host token accounting.
pub fn model_usage(rec: &Value) {
    let _ = CURRENT.try_with(|c| {
        if matches!(c.telemetry.0.level, Level::Off | Level::Aggregate) {
            return;
        }
        c.telemetry.emit(json!({"schema":1,"call_id":c.id,
            "event_index":c.sequence.fetch_add(1,Ordering::Relaxed),"ts_ms":now_ms(),
            "surface":c.surface,"host":c.host,"feature":c.feature,"phase":"model_usage",
            "input_tokens":rec.get("input_tokens").and_then(Value::as_u64),
            "output_tokens":rec.get("output_tokens").and_then(Value::as_u64),
            "latency_ms":rec.get("latency_ms").and_then(Value::as_u64),
            "attribution":"provider_reported; not host subscription billing"}));
    });
}

/// Preserve correlation across explicit blocking-task boundaries without changing work semantics.
pub fn spawn_blocking<F, T>(f: F) -> tokio::task::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let context = CURRENT.try_with(Arc::clone).ok();
    tokio::task::spawn_blocking(move || match context {
        Some(context) => CURRENT.sync_scope(context, f),
        None => f(),
    })
}

/// Async children retain call correlation, without adding cancellation or retry behavior.
pub fn spawn<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    let context = CURRENT.try_with(Arc::clone).ok();
    tokio::spawn(async move {
        match context {
            Some(context) => CURRENT.scope(context, future).await,
            None => future.await,
        }
    })
}

/// Read bounded telemetry only, with coverage/loss caveats; never ingest conversations.
pub fn report(cfg: &Config) -> Value {
    let dir = cfg.log_path.parent().unwrap_or(&cfg.home).join("features");
    let mut totals = std::collections::BTreeMap::<String, Value>::new();
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut malformed = 0u64;
    let mut partial = false;
    let mut starts = std::collections::BTreeSet::new();
    let mut ends = std::collections::BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut paths: Vec<_> = entries
            .take(4096)
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with("feature-") && s.ends_with(".jsonl"))
            })
            .collect();
        paths.sort();
        paths.reverse();
        partial |= paths.len() >= 4096;
        for path in paths {
            if files >= 128 || bytes >= 32_000_000 {
                partial = true;
                break;
            }
            use std::io::Read;
            files += 1;
            let Ok(file) = std::fs::File::open(&path) else {
                partial = true;
                continue;
            };
            let mut raw = Vec::new();
            let limit = 16_777_216usize.min(32_000_000usize.saturating_sub(bytes as usize));
            if file
                .metadata()
                .is_ok_and(|m| !m.is_file() || m.len() > limit as u64)
            {
                partial = true;
                continue;
            }
            let read = file.take(limit as u64).read_to_end(&mut raw);
            bytes += raw.len() as u64;
            if read.is_err() || raw.len() == limit {
                partial = true;
            }
            let Ok(data) = String::from_utf8(raw) else {
                partial = true;
                malformed += 1;
                continue;
            };
            for line in data.lines() {
                let Ok(v) = serde_json::from_str::<Value>(line) else {
                    malformed += 1;
                    continue;
                };
                let id = v["call_id"].as_str().unwrap_or("").to_owned();
                if v["phase"] == "start" {
                    starts.insert(id);
                    continue;
                }
                if !matches!(v["phase"].as_str(), Some("end" | "model_usage")) {
                    continue;
                }
                let feature = v["feature"].as_str().unwrap_or("aggregate");
                let total = totals.entry(feature.into()).or_insert_with(||json!({"calls":0,"input_bytes":0,"output_bytes":0,
                    "input_bytes_unknown":0,"output_bytes_unknown":0,"duration_ms":0,"errors":0,"domain_rejections":0,
                    "model_requests":0,"model_input_tokens_known":0,"model_output_tokens_known":0,
                    "model_input_tokens_unknown":0,"model_output_tokens_unknown":0}));
                if v["phase"] == "model_usage" {
                    total["model_requests"] =
                        json!(total["model_requests"].as_u64().unwrap_or(0) + 1);
                    for (source, known, unknown) in [
                        (
                            "input_tokens",
                            "model_input_tokens_known",
                            "model_input_tokens_unknown",
                        ),
                        (
                            "output_tokens",
                            "model_output_tokens_known",
                            "model_output_tokens_unknown",
                        ),
                    ] {
                        if let Some(n) = v[source].as_u64() {
                            total[known] =
                                json!(total[known].as_u64().unwrap_or(0).saturating_add(n));
                        } else {
                            total[unknown] = json!(total[unknown].as_u64().unwrap_or(0) + 1);
                        }
                    }
                    continue;
                }
                ends.insert(id);
                for (key, amount) in [
                    ("calls", 1),
                    ("input_bytes", v["input_bytes"].as_u64().unwrap_or(0)),
                    ("output_bytes", v["output_bytes"].as_u64().unwrap_or(0)),
                    ("duration_ms", v["duration_ms"].as_u64().unwrap_or(0)),
                    ("input_bytes_unknown", u64::from(v["input_bytes"].is_null())),
                    (
                        "output_bytes_unknown",
                        u64::from(v["output_bytes"].is_null()),
                    ),
                    (
                        "domain_rejections",
                        u64::from(v["domain_approval"] == false),
                    ),
                    (
                        "errors",
                        u64::from(matches!(
                            v["outcome"].as_str(),
                            Some(
                                "protocol_error"
                                    | "tool_error"
                                    | "panic"
                                    | "cancelled"
                                    | "abandoned"
                                    | "command_failed"
                                    | "input_error"
                            )
                        )),
                    ),
                ] {
                    total[key] = json!(total[key].as_u64().unwrap_or(0).saturating_add(amount));
                }
            }
        }
    }
    json!({"tool":"feature_metrics","schema":1,"features":totals,"files":files,"bytes_read":bytes,
        "partial":partial,"malformed_rows":malformed,"token_savings":null,
        "incomplete_calls":starts.difference(&ends).count(),"host_token_attribution":null,"durations_are_inclusive":true,
        "coverage":"Retained feature segments only; missing completion records and other processes may be incomplete.",
        "evidence_dir":dir})
}
