//! Pull-based local mailbox. Progress is coalesced for delivery, never deleted from history.
mod message;
#[cfg(test)]
mod tests;

use crate::{config::Config, jobs::store};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

fn default_limit() -> usize {
    8
}
fn default_budget() -> usize {
    6000
}
fn default_wait() -> u64 {
    30_000
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Schema,
    Get {
        room: String,
        recipient: String,
        message_id: String,
    },
    Post {
        room: String,
        recipient: String,
        sender: String,
        task_id: String,
        message_id: String,
        message: String,
    },
    Read {
        room: String,
        recipient: String,
        #[serde(default)]
        after: u64,
        #[serde(default = "default_limit")]
        limit: usize,
        #[serde(default = "default_budget")]
        max_output_chars: usize,
    },
    Wait {
        room: String,
        recipient: String,
        after: u64,
        #[serde(default = "default_wait")]
        wait_ms: u64,
    },
    Ack {
        room: String,
        recipient: String,
        through: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct Event {
    sequence: u64,
    message_id: String,
    sender: String,
    task_id: String,
    message: Value,
    superseded_by: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct Journal {
    // Keep this first: bounded waits inspect only this committed-file header
    // between changes instead of reparsing up to18MiB every100ms.
    #[serde(default)]
    revision: u64,
    events: Vec<Event>,
    acknowledged: u64,
}

fn directory(cfg: &Config, room: &str, recipient: &str) -> Result<PathBuf, String> {
    store::id(room)?;
    store::id(recipient)?;
    let root = cfg.runs_dir.join("mailbox");
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let room_dir = root.join(room);
    if room_dir.exists()
        && !room_dir
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(root.canonicalize().map_err(|e| e.to_string())?)
    {
        return Err("mailbox room escapes configured storage".into());
    }
    let path = room_dir.join(recipient);
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    if !path
        .canonicalize()
        .map_err(|e| e.to_string())?
        .starts_with(root.canonicalize().map_err(|e| e.to_string())?)
    {
        return Err("mailbox path escapes configured storage".into());
    }
    Ok(path)
}

fn load(dir: &std::path::Path) -> Result<Journal, String> {
    if dir.join("journal.json").exists() {
        store::read(&dir.join("journal.json"))
    } else {
        Ok(Journal::default())
    }
}

fn post(
    cfg: &Config,
    room: &str,
    recipient: &str,
    sender: &str,
    task: &str,
    id: &str,
    raw: &str,
) -> Result<Value, String> {
    store::id(sender)?;
    store::id(task)?;
    store::id(id)?;
    let message = message::validate(raw)?;
    let dir = directory(cfg, room, recipient)?;
    let _guard = store::lock(&dir)?;
    let mut j = load(&dir)?;
    if let Some(old) = j.events.iter().find(|e| e.message_id == id) {
        if old.sender != sender || old.task_id != task || old.message != message {
            return Err("message ID reused with different content".into());
        }
        return Ok(
            json!({"sequence":old.sequence,"deduplicated":true,"journal_path":dir.join("journal.json")}),
        );
    }
    if j.events.len() >= 4096 {
        return Err("mailbox journal full; retain it and explicitly choose a new room; no message was dropped".into());
    }
    let sequence = j.events.last().map_or(1, |e| e.sequence + 1);
    // Only progress can be superseded. Results, questions and blockers survive.
    let pending = j
        .events
        .iter()
        .filter(|e| e.sequence > j.acknowledged && e.superseded_by.is_none())
        .count();
    let replace = j.events.iter().any(|e| {
        e.sequence > j.acknowledged
            && e.superseded_by.is_none()
            && e.sender == sender
            && e.task_id == task
            && e.message["kind"] == "update"
    });
    if pending >= 256 && !replace {
        return Err("mailbox pending limit reached; consume/ack or use the host's urgent channel; no message was dropped".into());
    }
    for e in &mut j.events {
        if e.sequence > j.acknowledged
            && e.superseded_by.is_none()
            && e.sender == sender
            && e.task_id == task
            && e.message["kind"] == "update"
        {
            e.superseded_by = Some(sequence);
        }
    }
    j.events.push(Event {
        sequence,
        message_id: id.into(),
        sender: sender.into(),
        task_id: task.into(),
        message,
        superseded_by: None,
    });
    j.revision = j
        .revision
        .checked_add(1)
        .ok_or("mailbox revision exhausted")?;
    if serde_json::to_vec(&j).map_err(|e| e.to_string())?.len() > 18 * 1024 * 1024 {
        return Err("mailbox storage budget reached; no message was published".into());
    }
    store::atomic_json(&dir.join("journal.json"), &j)?;
    Ok(
        json!({"sequence":sequence,"deduplicated":false,"journal_path":dir.join("journal.json"),"delivery":"available to bounded readers; does not inject into native sessions"}),
    )
}

fn read(
    cfg: &Config,
    room: &str,
    recipient: &str,
    after: u64,
    limit: usize,
    budget: usize,
) -> Result<Value, String> {
    if !(1..=16).contains(&limit) || !(5000..=16000).contains(&budget) {
        return Err("mailbox limit=1..16 and max_output_chars=5000..16000".into());
    }
    let dir = directory(cfg, room, recipient)?;
    let j = load(&dir)?;
    let last = j.events.last().map_or(0, |e| e.sequence);
    if after > last {
        return Err(
            "cursor exceeds this recipient journal; do not reuse another room's cursor".into(),
        );
    }
    let mut selected = Vec::new();
    let mut cursor = after;
    let mut used = 0;
    for e in j.events.iter().filter(|e| e.sequence > after) {
        if e.sequence <= j.acknowledged || e.superseded_by.is_some() {
            cursor = e.sequence;
            continue;
        }
        let chars = serde_json::to_string(e)
            .map_err(|e| e.to_string())?
            .chars()
            .count();
        if selected.len() >= limit || used + chars > budget {
            break;
        }
        used += chars;
        cursor = e.sequence;
        selected.push(e);
    }
    let urgent:Vec<Value>=j.events.iter().filter(|e|e.sequence>j.acknowledged&&e.superseded_by.is_none()&&e.message["kind"]!="update")
        .take(8).map(|e|json!({"sequence":e.sequence,"message_id":e.message_id,"sender":e.sender,"kind":e.message["kind"]})).collect();
    Ok(
        json!({"tool":"agent_mailbox","room":room,"recipient":recipient,"events":selected,"cursor":cursor,"urgent_pending":urgent,
        "changed":cursor!=after,"has_more":cursor<last,"returned_event_chars":used,"journal_path":dir.join("journal.json"),
        "identities":"caller-declared metadata, not authenticated principals","approval":null}),
    )
}

pub fn schema() -> Value {
    json!({"tool":"agent_mailbox","input_schema":schemars::schema_for!(Request),"message_schema":message::schema(),"contract":"Explicit pull-based enrollment. Immutable message identity; validate agent-message v1 without rewriting. Coalesce progress in delivery only; retain complete history and all results/blockers/questions. Separate cursor per room/recipient. No native session interception, sending, ownership transfer or automatic restart."})
}

pub async fn run(cfg: &Config, request: Request) -> Result<Value, String> {
    match request {
        Request::Schema => Ok(schema()),
        Request::Get {
            room,
            recipient,
            message_id,
        } => {
            store::id(&message_id)?;
            let dir = directory(cfg, &room, &recipient)?;
            let j = load(&dir)?;
            let event = j
                .events
                .iter()
                .find(|e| e.message_id == message_id)
                .ok_or("message ID not found in this room/recipient")?;
            Ok(
                json!({"event":event,"cursor_unchanged":true,"journal_path":dir.join("journal.json")}),
            )
        }
        Request::Post {
            room,
            recipient,
            sender,
            task_id,
            message_id,
            message,
        } => post(
            cfg,
            &room,
            &recipient,
            &sender,
            &task_id,
            &message_id,
            &message,
        ),
        Request::Read {
            room,
            recipient,
            after,
            limit,
            max_output_chars,
        } => read(cfg, &room, &recipient, after, limit, max_output_chars),
        Request::Ack {
            room,
            recipient,
            through,
        } => {
            let dir = directory(cfg, &room, &recipient)?;
            let _guard = store::lock(&dir)?;
            let mut j = load(&dir)?;
            if through > j.events.last().map_or(0, |e| e.sequence) {
                return Err("cannot acknowledge a future cursor".into());
            }
            j.acknowledged = j.acknowledged.max(through);
            j.revision = j
                .revision
                .checked_add(1)
                .ok_or("mailbox revision exhausted")?;
            store::atomic_json(&dir.join("journal.json"), &j)?;
            Ok(json!({"acknowledged":j.acknowledged,"history_retained":true}))
        }
        Request::Wait {
            room,
            recipient,
            after,
            wait_ms,
        } => {
            if !(1..=60_000).contains(&wait_ms) {
                return Err("wait_ms must be1..60000 (default30000)".into());
            }
            let start = tokio::time::Instant::now();
            let dir = directory(cfg, &room, &recipient)?;
            let mut observed = None;
            loop {
                let revision = revision(&dir)?;
                let elapsed = start.elapsed().as_millis() >= u128::from(wait_ms);
                if revision.is_some() && observed == revision && !elapsed {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    continue;
                }
                observed = revision;
                let packet = read(cfg, &room, &recipient, after, 8, 6000)?;
                let actionable = packet["events"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|e| e["message"]["kind"] != "update");
                let urgent = packet["urgent_pending"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty());
                if actionable || urgent || start.elapsed().as_millis() >= u128::from(wait_ms) {
                    return Ok(packet);
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}

fn revision(dir: &std::path::Path) -> Result<Option<u64>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(dir.join("journal.json")) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Some(0)),
        Err(e) => return Err(e.to_string()),
    };
    let mut prefix = String::new();
    file.take(64)
        .read_to_string(&mut prefix)
        .map_err(|e| e.to_string())?;
    // Atomic JSON publication makes the header and body one committed revision.
    // Legacy/unrecognized headers fall back to a complete read, never to stale data.
    Ok(prefix
        .strip_prefix("{\"revision\":")
        .and_then(|s| s.split(',').next())
        .and_then(|s| s.parse().ok()))
}
