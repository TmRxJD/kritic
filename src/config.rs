//! Runtime configuration.
//!
//! Every setting is resolved in this order: environment variable (`KRITIC_*`), then the config
//! file, then the built-in default. The config file is `$KRITIC_CONFIG` if set, else
//! `<home>/kritic.toml`, where `<home>` is `$KRITIC_HOME` or `~/.kritic`. See
//! `examples/kritic.toml` for every key with its default and meaning.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Config {
    /// Data directory: models, logs, run artifacts and optional tool binaries default to it.
    pub home: PathBuf,
    /// The config file that was read, if any.
    pub config_file: Option<PathBuf>,
    /// Problems reading the config file (bad TOML, unknown keys). Reported by `status`.
    pub config_errors: Vec<String>,
    /// Allowlisted source and typed values captured by the startup resolver.
    pub config_resolution: NativeConfigResolution,
    /// Who answers Kev questions: `auto` (local Kev when installed, else cloud Jev when a key is
    /// configured), `local`, `cloud`, or `off` (deterministic tools only).
    pub backend: String,
    pub review_follow_up: String,
    pub review_follow_up_target: String,
    /// Explicit CPU-only Kev service: never acquire its GPU lease or stop its process.
    pub kev_cpu_only: bool,
    /// A separately supervised laya service: never spawn or stop it.
    pub kev_externally_managed: bool,
    /// Explicit paired GPU placement. Both UUIDs must be configured and distinct.
    pub kev_gpu_uuid: Option<String>,
    pub vision_gpu_uuid: Option<String>,
    pub laya_device: String,
    pub laya_max_batch: Option<usize>,
    /// Vulkan ordinal from laya's device discovery (not a CUDA ordinal).
    pub vulkan_visible_devices: Option<String>,
    /// Agent reply style kritic installs: "concise" (default) or "default" (leave the agent alone).
    pub output_style: String,
    /// Cloud Jev (TypeSafe's model through an AI Gateway `/v1/evaluate` endpoint).
    pub cloud_url: String,
    pub cloud_model: String,
    pub cloud_provider: String,
    pub prompt_backend: String,
    pub prompt_model: String,
    pub prompt_cloud_format: String,
    pub prompt_codex_exe: PathBuf,
    pub prompt_timeout_s: u64,
    pub cloud_max_tokens: u32,
    /// File holding the gateway key when `AI_GATEWAY_API_KEY` is not set.
    pub cloud_key_file: PathBuf,
    pub cloud_key_env: String,
    /// An explicit file is an intentional credential selection; default saved keys are origin-bound.
    pub cloud_key_file_explicit: bool,
    /// Local protocol/runtime: legacy laya or upstream native MLX (externally managed).
    pub local_runtime: String,
    pub native_url: String,
    pub native_run: String,
    pub native_base: String,
    pub native_dtype: String,
    pub laya_url: String,
    pub laya_exe: PathBuf,
    pub kev_gguf: PathBuf,
    pub laya_port: u16,
    pub model: String,
    /// Characters per code chunk. Kev's tokenizer sees ~1.6 chars/token on code and the
    /// sequence limit is 2,048 tokens, so ~1,300 chars leaves room for task + instructions.
    pub chunk_chars: usize,
    /// Max rows x tokens per laya request. Latency is flat below ~3k and falls off a cliff
    /// above ~3.7k on an RTX 5070 (measured: 2.8k -> 0.65s, 3.8k -> 4.8s, 4.7k -> 19s).
    pub token_budget: usize,
    pub max_seq_tokens: usize,
    pub max_revisions: u32,
    pub command_timeout_s: u64,
    pub log_path: PathBuf,
    pub telemetry_level: String,
    pub telemetry_segment_bytes: u64,
    pub telemetry_max_segments: u64,
    pub cuda_cache: PathBuf,
    // ---- vision + UI testing
    pub ollama_url: String,
    pub ollama_exe: PathBuf,
    pub vision_model: String,
    pub vision_backend: String,
    pub vision_externally_managed: bool,
    pub vision_cloud_model: String,
    pub capabilities: std::collections::BTreeMap<String, bool>,
    /// Requested craft target; scores remain provisional, never a calibrated approval.
    pub visual_quality_target: String,
    /// Additional score floor (0-10); cannot lower the selected craft target's minimum.
    pub visual_min: f64,
    /// Chrome or Edge for the native web tester. `None` finds an installed one.
    pub browser: Option<PathBuf>,
    pub runs_dir: PathBuf,
    pub ui_timeout_s: u64,
    // ---- analyzers, desktop + resource harness
    pub tools_bin: PathBuf,
    pub cargo_tools_bin: PathBuf,
    pub scan_timeout_s: u64,
    pub semgrep_config: String,
    pub max_triage: usize,
    pub max_hotspots: usize,
    pub uv_exe: String,
    pub harness_py: PathBuf,
    pub ws_port: u16,
    pub gpu_wait_s: u64,
    /// One Kev request, start to finish. The slowest of 6,399 logged requests took 5.3 s.
    pub kev_request_s: u64,
    /// A whole critic pass (every chunk plus completeness): past this it returns what it has.
    pub critic_deadline_s: u64,
    pub unity_editor: Option<PathBuf>,
    pub unity_hub_editors: PathBuf,
    pub context_limit: u64,
    /// MCP tools not offered to the client. Default: `map_eval`, the Beat Saber domain pack.
    pub disabled_tools: Vec<String>,
    /// A second Kev (laya) on the vision GPU. Used instead of `laya_url` whenever the vision
    /// model is not loaded; stopped before vision work. None: always `laya_url`.
    pub vision_gpu_kev_url: Option<String>,
    /// Command that launches the vision-GPU Kev detached when it does not answer (run hidden).
    pub vision_gpu_kev_start: Option<String>,
    /// Command that stops the vision-GPU Kev before vision work (run hidden).
    pub vision_gpu_kev_stop: Option<String>,
    /// GPU of the vision-GPU Kev: only a router lane on this GPU counts as vision work.
    pub vision_gpu_kev_uuid: Option<String>,
    /// Stop the vision-GPU Kev after this many seconds without a request (0: never).
    pub vision_gpu_kev_idle_s: u64,
}

/// Every key the config file accepts, as `section.key`, with the environment variable that
/// overrides it. `examples/kritic.toml` documents each one; `tests/unit.rs` keeps them in sync.
pub const KEYS: &[(&str, &str)] = &[
    ("telemetry.level", "KRITIC_TELEMETRY_LEVEL"),
    ("telemetry.segment_bytes", "KRITIC_TELEMETRY_SEGMENT_BYTES"),
    ("telemetry.max_segments", "KRITIC_TELEMETRY_MAX_SEGMENTS"),
    ("review.backend", "KRITIC_BACKEND"),
    ("review.follow_up", "KRITIC_REVIEW_FOLLOW_UP"),
    ("review.follow_up_target", "KRITIC_REVIEW_FOLLOW_UP_TARGET"),
    ("kev.backend", "KRITIC_KEV_BACKEND"),
    ("kev.cpu_only", "KRITIC_KEV_CPU_ONLY"),
    ("kev.externally_managed", "KRITIC_KEV_EXTERNALLY_MANAGED"),
    ("cloud.provider", "KRITIC_CLOUD_PROVIDER"),
    ("cloud.max_output_tokens", "KRITIC_CLOUD_MAX_OUTPUT_TOKENS"),
    ("kev.gpu_uuid", "KRITIC_KEV_GPU_UUID"),
    ("kev.device", "KRITIC_LAYA_DEVICE"),
    ("kev.max_batch", "KRITIC_LAYA_MAX_BATCH"),
    (
        "kev.vulkan_visible_devices",
        "KRITIC_VULKAN_VISIBLE_DEVICES",
    ),
    ("vision.gpu_uuid", "KRITIC_VISION_GPU_UUID"),
    ("cloud.url", "KRITIC_CLOUD_URL"),
    ("cloud.model", "KRITIC_CLOUD_MODEL"),
    ("cloud.key_env", "KRITIC_CLOUD_KEY_ENV"),
    ("cloud.key_file", "KRITIC_CLOUD_KEY_FILE"),
    ("kev.local_runtime", "KRITIC_LOCAL_RUNTIME"),
    ("kev.native_url", "KRITIC_NATIVE_URL"),
    ("kev.native_run", "KRITIC_NATIVE_RUN"),
    ("kev.native_base", "KRITIC_NATIVE_BASE"),
    ("kev.native_dtype", "KRITIC_NATIVE_DTYPE"),
    ("kev.laya_url", "KRITIC_LAYA_URL"),
    ("kev.laya_port", "KRITIC_LAYA_PORT"),
    ("kev.laya_exe", "KRITIC_LAYA_EXE"),
    ("kev.gguf", "KRITIC_KEV_GGUF"),
    ("kev.model", "KRITIC_KEV_MODEL"),
    ("kev.cuda_cache", "KRITIC_CUDA_CACHE"),
    ("kev.chunk_chars", "KRITIC_CHUNK_CHARS"),
    ("kev.token_budget", "KRITIC_TOKEN_BUDGET"),
    ("kev.max_seq_tokens", "KRITIC_MAX_SEQ_TOKENS"),
    ("kev.request_s", "KRITIC_KEV_REQUEST_S"),
    ("kev.critic_deadline_s", "KRITIC_CRITIC_DEADLINE_S"),
    ("vision.ollama_url", "KRITIC_OLLAMA_URL"),
    ("vision.ollama_exe", "KRITIC_OLLAMA_EXE"),
    ("vision.model", "KRITIC_VISION_MODEL"),
    ("vision.backend", "KRITIC_VISION_BACKEND"),
    (
        "vision.externally_managed",
        "KRITIC_VISION_EXTERNALLY_MANAGED",
    ),
    ("vision.cloud_model", "KRITIC_VISION_CLOUD_MODEL"),
    ("vision.quality_target", "KRITIC_VISUAL_QUALITY_TARGET"),
    ("vision.visual_min", "KRITIC_VISUAL_MIN"),
    ("review.max_revisions", "KRITIC_MAX_REVISIONS"),
    ("review.command_timeout_s", "KRITIC_COMMAND_TIMEOUT"),
    ("review.context_limit", "KRITIC_CONTEXT_LIMIT"),
    ("ui.browser", "KRITIC_BROWSER"),
    ("output.style", "KRITIC_OUTPUT_STYLE"),
    ("ui.timeout_s", "KRITIC_UI_TIMEOUT"),
    ("scan.tools_bin", "KRITIC_TOOLS_BIN"),
    ("scan.cargo_tools_bin", "KRITIC_CARGO_TOOLS_BIN"),
    ("scan.timeout_s", "KRITIC_SCAN_TIMEOUT"),
    ("scan.semgrep_config", "KRITIC_SEMGREP_CONFIG"),
    ("scan.max_triage", "KRITIC_MAX_TRIAGE"),
    ("scan.max_hotspots", "KRITIC_MAX_HOTSPOTS"),
    ("desktop.uv", "KRITIC_UV"),
    ("desktop.harness_py", "KRITIC_HARNESS_PY"),
    ("unity.editor", "KRITIC_UNITY_EDITOR"),
    ("unity.hub_editors", "KRITIC_UNITY_HUB_EDITORS"),
    ("server.ws_port", "KRITIC_WS_PORT"),
    ("server.gpu_wait_s", "KRITIC_GPU_WAIT"),
    ("server.log", "KRITIC_LOG"),
    ("server.runs_dir", "KRITIC_RUNS_DIR"),
    ("tools.disabled", "KRITIC_DISABLED_TOOLS"),
    ("capabilities.web", "KRITIC_CAP_WEB"),
    ("capabilities.ux", "KRITIC_CAP_UX"),
    ("capabilities.security", "KRITIC_CAP_SECURITY"),
    ("capabilities.quality", "KRITIC_CAP_QUALITY"),
    ("capabilities.desktop", "KRITIC_CAP_DESKTOP"),
    ("capabilities.resources", "KRITIC_CAP_RESOURCES"),
    ("capabilities.contracts", "KRITIC_CAP_CONTRACTS"),
    ("capabilities.repository", "KRITIC_CAP_REPOSITORY"),
    ("capabilities.git_ci", "KRITIC_CAP_GIT_CI"),
    ("capabilities.history", "KRITIC_CAP_HISTORY"),
    ("capabilities.debt", "KRITIC_CAP_DEBT"),
    ("capabilities.framing", "KRITIC_CAP_FRAMING"),
    ("capabilities.focus", "KRITIC_CAP_FOCUS"),
    ("capabilities.architecture", "KRITIC_CAP_ARCHITECTURE"),
    ("capabilities.staleness", "KRITIC_CAP_STALENESS"),
    ("capabilities.config", "KRITIC_CAP_CONFIG"),
    ("capabilities.invariants", "KRITIC_CAP_INVARIANTS"),
    ("capabilities.sessions", "KRITIC_CAP_SESSIONS"),
    ("capabilities.prompts", "KRITIC_CAP_PROMPTS"),
    ("prompt.backend", "KRITIC_PROMPT_BACKEND"),
    ("prompt.model", "KRITIC_PROMPT_MODEL"),
    ("prompt.cloud_format", "KRITIC_PROMPT_CLOUD_FORMAT"),
    ("prompt.codex_exe", "KRITIC_PROMPT_CODEX_EXE"),
    ("prompt.timeout_s", "KRITIC_PROMPT_TIMEOUT_S"),
    ("capabilities.plugins", "KRITIC_CAP_PLUGINS"),
    ("capabilities.context", "KRITIC_CAP_CONTEXT"),
    ("capabilities.domain_maps", "KRITIC_CAP_DOMAIN_MAPS"),
    ("kev.vision_gpu_laya_url", "KRITIC_VISION_GPU_KEV_URL"),
    ("kev.vision_gpu_start", "KRITIC_VISION_GPU_KEV_START"),
    ("kev.vision_gpu_stop", "KRITIC_VISION_GPU_KEV_STOP"),
    ("kev.vision_gpu_uuid", "KRITIC_VISION_GPU_KEV_UUID"),
    ("kev.vision_gpu_idle_s", "KRITIC_VISION_GPU_KEV_IDLE_S"),
];

/// Tools off unless the config turns them on: domain packs that most projects don't need.
pub const DEFAULT_DISABLED: &[&str] = &[];

pub const TOOL_NAMES: &[&str] = &[
    "policy_schema",
    "policy_run",
    "trajectory_diagnose",
    "status",
    "artifact_validate",
    "contract_critic",
    "repository_critic",
    "builder_critic",
    "review_history",
    "technical_debt_critic",
    "framing_critic",
    "focus_critic",
    "architecture_critic",
    "compartment_activate",
    "continuity_critic",
    "architecture_trace",
    "staleness_critic",
    "config_critic",
    "invariant_critic",
    "session_critic",
    "handoff_critic",
    "prompt_critic",
    "critic_score",
    "decide",
    "visual_critic",
    "cloud_critique",
    "ui_test",
    "ux_critic",
    "security_critic",
    "code_quality_critic",
    "desktop_test",
    "unity_tests",
    "resource_critic",
    "hygiene_critic",
    "plugin_list",
    "plugin_run",
    "cli_run",
    "workflow_discover",
    "workflow_run",
    "spec_lint",
    "token_metrics",
    "feature_metrics",
    "token_critic",
    "job_run",
    "agent_mailbox",
    "route",
    "context_trim",
    "locate",
    "map_eval",
];

/// An environment variable, treating set-but-empty (`KRITIC_HOME=`) as unset.
pub fn env_var(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn user_home() -> PathBuf {
    env_var("USERPROFILE")
        .or_else(|| env_var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// `$KRITIC_HOME`, else `~/.kritic`.
pub fn kritic_home() -> PathBuf {
    let home = env_var("KRITIC_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home().join(".kritic"));
    // A relative KRITIC_HOME would scatter files wherever kritic happens to be started.
    if home.is_absolute() {
        home
    } else {
        std::env::current_dir()
            .map(|d| d.join(&home))
            .unwrap_or(home)
    }
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// First `name` on PATH.
pub fn which(name: &str) -> Option<PathBuf> {
    let exe = exe_name(name);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(&exe))
        .find(|p| p.is_file())
}

/// The harness directory: `harness/` beside the binary (release archives), else the source tree
/// the binary was built from.
fn default_harness_dir() -> PathBuf {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.join("harness")))
        && dir.join("py").join("ux_adapter.py").is_file()
    {
        return dir;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("harness")
}

/// `<home>/laya/laya[.exe]`, or one directory below it (archives unpacked into a folder).
fn default_laya(home: &Path) -> PathBuf {
    let dir = home.join("laya");
    let direct = dir.join(exe_name("laya"));
    if direct.is_file() {
        return direct;
    }
    std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join(exe_name("laya")))
        .find(|p| p.is_file())
        .unwrap_or(direct)
}

fn default_ollama_exe() -> PathBuf {
    if let Some(p) = which("ollama") {
        return p;
    }
    if cfg!(windows) {
        let local = env_var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_default();
        local.join("Programs").join("Ollama").join("ollama.exe")
    } else {
        PathBuf::from("/usr/local/bin/ollama")
    }
}

fn default_unity_hub() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\Program Files\Unity\Hub\Editor")
    } else if cfg!(target_os = "macos") {
        PathBuf::from("/Applications/Unity/Hub/Editor")
    } else {
        user_home().join("Unity").join("Hub").join("Editor")
    }
}

/// Resolves one key: env, then file, then nothing.
struct Source {
    file: toml::Table,
    errors: std::cell::RefCell<Vec<String>>,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(tag = "kind", content = "selector", rename_all = "snake_case")]
enum Origin {
    Default,
    File,
    Environment(&'static str),
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
struct Resolved<T> {
    value: T,
    source: Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    rejected_source: Option<Origin>,
}

/// Typed allowlist for `kritic config-critic native`. No environment dumps or secret values.
#[derive(Debug, Clone, serde::Serialize)]
pub struct NativeConfigResolution {
    #[serde(rename = "kev.laya_port")]
    laya_port: Resolved<u16>,
    #[serde(rename = "vision.externally_managed")]
    vision_externally_managed: Resolved<bool>,
}

impl Source {
    fn get(&self, key: &str) -> Option<String> {
        self.get_with_origin(key).map(|(value, _)| value)
    }

    fn get_with_origin(&self, key: &str) -> Option<(String, Origin)> {
        let env = KEYS
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, e)| *e)
            .expect("key listed in KEYS");
        if let Some(v) = env_var(env) {
            return Some((v, Origin::Environment(env)));
        }
        // Compatibility with the dedicated-GPU profile spelling; canonical vision setting wins.
        if key == "vision.externally_managed"
            && let Some(value) = env_var("KRITIC_OLLAMA_EXTERNALLY_MANAGED")
        {
            return Some((
                value,
                Origin::Environment("KRITIC_OLLAMA_EXTERNALLY_MANAGED"),
            ));
        }
        let (section, name) = key.split_once('.').expect("section.key");
        let value = match self.file.get(section)?.get(name)? {
            toml::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        Some((value, Origin::File))
    }
    fn str(&self, key: &str, default: impl Into<String>) -> String {
        self.get(key).unwrap_or_else(|| default.into())
    }
    fn path(&self, key: &str, default: impl Into<PathBuf>) -> PathBuf {
        self.get(key)
            .map(PathBuf::from)
            .unwrap_or_else(|| default.into())
    }
    /// A list: a TOML array in the file, comma-separated in the environment.
    fn list(&self, key: &str, default: &[&str]) -> Vec<String> {
        let env = KEYS
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, e)| *e)
            .expect("key listed in KEYS");
        if let Some(v) = env_var(env) {
            return v
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
        }
        let (section, name) = key.split_once('.').expect("section.key");
        match self.file.get(section).and_then(|t| t.get(name)) {
            Some(toml::Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => default.iter().map(|s| s.to_string()).collect(),
        }
    }
    fn num<T: std::str::FromStr>(&self, key: &str, default: T) -> T {
        self.num_with_origin(key, default).value
    }

    fn num_with_origin<T: std::str::FromStr>(&self, key: &str, default: T) -> Resolved<T> {
        parse_with_origin(self.get_with_origin(key), default, || {
            self.errors
                .borrow_mut()
                .push(format!("{key}: invalid numeric value (using default)"));
        })
    }
}

fn parse_with_origin<T: std::str::FromStr>(
    raw: Option<(String, Origin)>,
    default: T,
    on_error: impl FnOnce(),
) -> Resolved<T> {
    let Some((raw, source)) = raw else {
        return Resolved {
            value: default,
            source: Origin::Default,
            rejected_source: None,
        };
    };
    match raw.parse() {
        Ok(value) => Resolved {
            value,
            source,
            rejected_source: None,
        },
        Err(_) => {
            on_error();
            Resolved {
                value: default,
                source: Origin::Default,
                rejected_source: Some(source),
            }
        }
    }
}

/// Reads the config file, collecting every problem instead of stopping at the first.
fn read_file(path: &Path) -> (toml::Table, Vec<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return (toml::Table::new(), vec![format!("{}: {e}", path.display())]),
    };
    let table: toml::Table = match text.parse() {
        Ok(t) => t,
        Err(e) => return (toml::Table::new(), vec![format!("{}: {e}", path.display())]),
    };
    let mut errors = Vec::new();
    for (section, value) in &table {
        let Some(inner) = value.as_table() else {
            errors.push(format!(
                "{}: `{section}` must be a [section]",
                path.display()
            ));
            continue;
        };
        for name in inner.keys() {
            let key = format!("{section}.{name}");
            if !KEYS.iter().any(|(k, _)| *k == key) {
                errors.push(format!("{}: unknown key `{key}`", path.display()));
            }
        }
    }
    (table, errors)
}

fn bool_setting(s: &Source, key: &str, default: bool, errors: &mut Vec<String>) -> bool {
    bool_with_origin(s, key, default, errors).value
}

fn bool_with_origin(
    s: &Source,
    key: &str,
    default: bool,
    errors: &mut Vec<String>,
) -> Resolved<bool> {
    parse_with_origin(s.get_with_origin(key), default, || {
        errors.push(format!("{key}: expected true or false (using {default})"));
    })
}

fn choice_setting(
    s: &Source,
    key: &str,
    choices: &[&str],
    default: &str,
    errors: &mut Vec<String>,
) -> String {
    let value = s.str(key, default);
    if choices.contains(&value.as_str()) {
        value
    } else {
        errors.push(format!(
            "{key}: expected {} (using {default})",
            choices.join(" or ")
        ));
        default.into()
    }
}

fn review_backend(s: &Source, config_errors: &mut Vec<String>) -> String {
    let canonical_backend = s.get("review.backend");
    let legacy_backend = s.get("kev.backend");
    let mut backend = canonical_backend
        .clone()
        .or(legacy_backend.clone())
        .unwrap_or_else(|| "off".into());
    if canonical_backend.is_some()
        && legacy_backend.is_some()
        && canonical_backend != legacy_backend
    {
        config_errors.push("review.backend conflicts with legacy kev.backend (using off)".into());
        backend = "off".into();
    }
    if !["auto", "local", "cloud", "off"].contains(&backend.as_str()) {
        config_errors.push(format!(
            "review.backend = \"{backend}\": expected auto, local, cloud or off (using off)"
        ));
    }
    if ["auto", "local", "cloud", "off"].contains(&backend.as_str()) {
        backend
    } else {
        "off".into()
    }
}

fn capability_settings(
    s: &Source,
    config_errors: &mut Vec<String>,
) -> std::collections::BTreeMap<String, bool> {
    let mut capabilities = std::collections::BTreeMap::new();
    for name in [
        "web",
        "ux",
        "security",
        "quality",
        "desktop",
        "resources",
        "contracts",
        "repository",
        "git_ci",
        "history",
        "debt",
        "framing",
        "focus",
        "architecture",
        "staleness",
        "config",
        "invariants",
        "sessions",
        "prompts",
        "plugins",
        "context",
        "domain_maps",
    ] {
        let enabled = match s.get(&format!("capabilities.{name}")) {
            None => !matches!(
                name,
                "context"
                    | "domain_maps"
                    | "history"
                    | "debt"
                    | "framing"
                    | "focus"
                    | "architecture"
                    | "staleness"
                    | "config"
                    | "invariants"
                    | "sessions"
                    | "prompts"
                    | "git_ci"
            ),
            Some(v) => v.parse::<bool>().unwrap_or_else(|_| {
                config_errors.push(format!(
                    "capabilities.{name}: expected true or false (using false)"
                ));
                false
            }),
        };
        capabilities.insert(name.into(), enabled);
    }
    capabilities
}

fn cloud_defaults(s: &Source) -> (String, &'static str, &'static str, bool) {
    let legacy_jev = s.get("cloud.url").is_some_and(|u| u.ends_with("/evaluate"))
        || s.get("cloud.model").is_some_and(|m| m == "typesafe-ai/jev");
    let cloud_provider = s.str(
        "cloud.provider",
        if legacy_jev {
            "jev"
        } else {
            "openai-compatible"
        },
    );
    let default_url = match cloud_provider.as_str() {
        "jev" => "https://ai-gateway.vercel.sh/v1/evaluate",
        "anthropic" => "https://api.anthropic.com/v1/messages",
        "gemini" => "", // Model is part of the endpoint; require an explicit matching URL.
        _ => "https://api.openai.com/v1/chat/completions",
    };
    let default_env = match cloud_provider.as_str() {
        "jev" => "AI_GATEWAY_API_KEY",
        "anthropic" => "ANTHROPIC_API_KEY",
        "gemini" => "GEMINI_API_KEY",
        _ => "OPENAI_API_KEY",
    };
    (cloud_provider, default_url, default_env, legacy_jev)
}

impl Config {
    /// Environment, then `kritic.toml`, then defaults.
    pub fn load() -> Self {
        let home = kritic_home();
        let explicit = env_var("KRITIC_CONFIG").map(PathBuf::from);
        let candidate = explicit.clone().unwrap_or_else(|| home.join("kritic.toml"));
        let (file, config_errors, config_file) = if candidate.is_file() || explicit.is_some() {
            let (t, e) = read_file(&candidate);
            (t, e, Some(candidate))
        } else {
            (toml::Table::new(), Vec::new(), None)
        };
        let s = Source {
            file,
            errors: std::cell::RefCell::new(Vec::new()),
        };
        let port: Resolved<u16> = s.num_with_origin("kev.laya_port", 8089);
        let harness_dir = default_harness_dir();
        let mut config_errors = config_errors;
        let kev_cpu_only = bool_setting(&s, "kev.cpu_only", false, &mut config_errors);
        let kev_externally_managed =
            bool_setting(&s, "kev.externally_managed", false, &mut config_errors);
        let vision_origin =
            bool_with_origin(&s, "vision.externally_managed", false, &mut config_errors);
        let backend = review_backend(&s, &mut config_errors);
        let output_style = choice_setting(
            &s,
            "output.style",
            &["concise", "default"],
            "concise",
            &mut config_errors,
        );
        let capabilities = capability_settings(&s, &mut config_errors);
        let vision_backend = choice_setting(
            &s,
            "vision.backend",
            &["off", "local", "cloud"],
            "off",
            &mut config_errors,
        );
        let (cloud_provider, default_url, default_env, legacy_jev) = cloud_defaults(&s);
        let cloud_model = s.str(
            "cloud.model",
            if cloud_provider == "jev" {
                "typesafe-ai/jev"
            } else {
                ""
            },
        );
        let mut cfg = Config {
            review_follow_up: choice_setting(
                &s,
                "review.follow_up",
                &["always", "fallback", "off"],
                "always",
                &mut config_errors,
            ),
            review_follow_up_target: choice_setting(
                &s,
                "review.follow_up_target",
                &["session", "cloud", "codex"],
                "session",
                &mut config_errors,
            ),
            cloud_key_file_explicit: s.get("cloud.key_file").is_some(),
            capabilities,
            vision_backend,
            vision_cloud_model: s.str("vision.cloud_model", &cloud_model),
            cloud_provider,
            prompt_backend: choice_setting(
                &s,
                "prompt.backend",
                &["off", "local", "cloud", "codex"],
                "off",
                &mut config_errors,
            ),
            prompt_model: s.str("prompt.model", ""),
            prompt_cloud_format: choice_setting(
                &s,
                "prompt.cloud_format",
                &["prompt", "json_object", "json_schema"],
                "prompt",
                &mut config_errors,
            ),
            prompt_codex_exe: PathBuf::from(s.str("prompt.codex_exe", "codex")),
            prompt_timeout_s: s.num("prompt.timeout_s", 12),
            cloud_max_tokens: s.num("cloud.max_output_tokens", 4096),
            kev_cpu_only,
            kev_externally_managed,
            kev_gpu_uuid: s.get("kev.gpu_uuid").filter(|v| !v.trim().is_empty()),
            vision_gpu_uuid: s.get("vision.gpu_uuid").filter(|v| !v.trim().is_empty()),
            laya_device: s.str("kev.device", "auto"),
            laya_max_batch: s.get("kev.max_batch").map(|v| v.parse().unwrap_or(0)),
            vulkan_visible_devices: s
                .get("kev.vulkan_visible_devices")
                .filter(|v| !v.trim().is_empty()),
            vision_externally_managed: vision_origin.value,
            output_style,
            backend,
            cloud_url: s.str("cloud.url", default_url),
            cloud_model,
            cloud_key_file: s.path(
                "cloud.key_file",
                home.join(if legacy_jev || default_env == "AI_GATEWAY_API_KEY" {
                    "ai-gateway.key"
                } else {
                    "cloud.key"
                }),
            ),
            cloud_key_env: s.str("cloud.key_env", default_env),
            local_runtime: choice_setting(
                &s,
                "kev.local_runtime",
                &["laya", "mlx"],
                "laya",
                &mut config_errors,
            ),
            native_url: s.str("kev.native_url", "http://127.0.0.1:8009"),
            native_run: s.str("kev.native_run", "jaredpalmer/kev-0.8b"),
            native_base: s.str("kev.native_base", "Qwen/Qwen3.5-0.8B-Base"),
            native_dtype: s.str("kev.native_dtype", "bfloat16"),
            laya_url: s.str("kev.laya_url", format!("http://127.0.0.1:{}", port.value)),
            laya_exe: s.path(
                "kev.laya_exe",
                which("laya").unwrap_or_else(|| default_laya(&home)),
            ),
            kev_gguf: s.path("kev.gguf", home.join("models").join("kev_4b_q8_0.gguf")),
            laya_port: port.value,
            model: s.str("kev.model", "kev-4b"),
            chunk_chars: s.num("kev.chunk_chars", 1300),
            token_budget: s.num("kev.token_budget", 2900),
            max_seq_tokens: s.num("kev.max_seq_tokens", 2048),
            max_revisions: s.num("review.max_revisions", 2),
            command_timeout_s: s.num("review.command_timeout_s", 300),
            log_path: s.path("server.log", home.join("logs").join("calls.jsonl")),
            telemetry_level: choice_setting(
                &s,
                "telemetry.level",
                &["off", "aggregate", "features", "stages"],
                "features",
                &mut config_errors,
            ),
            telemetry_segment_bytes: s.num("telemetry.segment_bytes", 2_000_000),
            telemetry_max_segments: s.num("telemetry.max_segments", 8),
            cuda_cache: s.path("kev.cuda_cache", home.join("cuda-cache")),
            ollama_url: s.str("vision.ollama_url", "http://127.0.0.1:11434"),
            ollama_exe: s.path("vision.ollama_exe", default_ollama_exe()),
            vision_model: s.str("vision.model", "qwen2.5vl:7b"),
            visual_quality_target: s.str("vision.quality_target", "professional"),
            visual_min: s.num("vision.visual_min", 6.0),
            browser: s.get("ui.browser").map(PathBuf::from),
            runs_dir: s.path("server.runs_dir", home.join("runs")),
            ui_timeout_s: s.num("ui.timeout_s", 300),
            tools_bin: s.path("scan.tools_bin", home.join("bin")),
            cargo_tools_bin: s.path(
                "scan.cargo_tools_bin",
                env_var("CARGO_HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| user_home().join(".cargo"))
                    .join("bin"),
            ),
            scan_timeout_s: s.num("scan.timeout_s", 600),
            semgrep_config: s.str("scan.semgrep_config", "p/default"),
            max_triage: s.num("scan.max_triage", 25),
            max_hotspots: s.num("scan.max_hotspots", 10),
            uv_exe: s.str("desktop.uv", "uv"),
            harness_py: s.path("desktop.harness_py", harness_dir.join("py")),
            ws_port: s.num("server.ws_port", 8790),
            gpu_wait_s: s.num("server.gpu_wait_s", 900),
            kev_request_s: s.num("kev.request_s", 60),
            // 60 chunks at the measured ~2 s each is ~2 min; ten minutes means something stalled.
            // Leave room to return partial evidence before common 300s MCP call limits.
            critic_deadline_s: s.num("kev.critic_deadline_s", 240),
            unity_editor: s.get("unity.editor").map(PathBuf::from),
            unity_hub_editors: s.path("unity.hub_editors", default_unity_hub()),
            context_limit: s.num("review.context_limit", 1_000_000),
            disabled_tools: s.list("tools.disabled", DEFAULT_DISABLED),
            vision_gpu_kev_url: s
                .get("kev.vision_gpu_laya_url")
                .map(|v| v.trim().trim_end_matches('/').to_string())
                .filter(|v| !v.is_empty()),
            vision_gpu_kev_start: s
                .get("kev.vision_gpu_start")
                .filter(|v| !v.trim().is_empty()),
            vision_gpu_kev_stop: s
                .get("kev.vision_gpu_stop")
                .filter(|v| !v.trim().is_empty()),
            vision_gpu_kev_uuid: s
                .get("kev.vision_gpu_uuid")
                .filter(|v| !v.trim().is_empty()),
            vision_gpu_kev_idle_s: s.num("kev.vision_gpu_idle_s", 120),
            home,
            config_file,
            config_errors,
            config_resolution: NativeConfigResolution {
                laya_port: port,
                vision_externally_managed: vision_origin,
            },
        };
        cfg.config_errors.extend(s.errors.into_inner());
        cfg.validate_settings();
        cfg
    }

    fn validate_settings(&mut self) {
        if self.local_runtime == "mlx" {
            let local = reqwest::Url::parse(&self.native_url).ok().is_some_and(|u| {
                u.scheme() == "http"
                    && matches!(u.host_str(), Some("127.0.0.1" | "[::1]"))
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.path() == "/"
                    && u.query().is_none()
                    && u.fragment().is_none()
            });
            if !local {
                self.config_errors
                    .push("kev.native_url must be an HTTP loopback origin".into());
            }
            if self.kev_cpu_only {
                self.config_errors
                    .push("MLX requires Metal; kev.cpu_only is incompatible".into());
            }
            if self.native_run.is_empty()
                || self.native_base.is_empty()
                || self.native_dtype.is_empty()
            {
                self.config_errors
                    .push("MLX requires explicit run, base and dtype identity".into());
            }
        }
        self.visual_quality_target = self.visual_quality_target.to_ascii_lowercase();
        if self.visual_quality_target == "aaa" {
            self.visual_quality_target = "showcase".into();
        }
        if !matches!(
            self.visual_quality_target.as_str(),
            "functional" | "professional" | "showcase"
        ) {
            self.config_errors.push(
                "vision.quality_target: expected functional, professional, showcase or aaa".into(),
            );
            self.visual_quality_target = "professional".into();
        }
        if !self.visual_min.is_finite() || !(0.0..=10.0).contains(&self.visual_min) {
            self.config_errors.push(
                "vision.visual_min: expected a finite threshold from 0 to 10 (using 6)".into(),
            );
            self.visual_min = 6.0;
        }
        if !(1..=120).contains(&self.prompt_timeout_s) {
            self.config_errors
                .push("prompt.timeout_s must be in 1..=120 (using 12)".into());
            self.prompt_timeout_s = 12;
        }
        for name in &self.disabled_tools {
            if !TOOL_NAMES.contains(&name.as_str()) {
                self.config_errors
                    .push(format!("tools.disabled: unknown tool {name}"));
            }
        }
        if self.chunk_chars == 0
            || self.token_budget == 0
            || self.max_seq_tokens == 0
            || self.command_timeout_s == 0
            || self.kev_request_s == 0
        {
            self.config_errors
                .push("chunk/token/time budgets must be positive (using safe defaults)".into());
            self.chunk_chars = self.chunk_chars.max(1);
            self.token_budget = self.token_budget.max(1);
            self.max_seq_tokens = self.max_seq_tokens.max(1);
            self.command_timeout_s = self.command_timeout_s.max(1);
            self.kev_request_s = self.kev_request_s.max(1);
        }
        if let Err(error) = self.validate_gpu_placement() {
            self.config_errors.push(error);
        }
    }

    /// The explicitly configured cloud key environment, else `cloud.key_file`. Never
    /// stored in `kritic.toml`, never logged.
    pub fn cloud_key(&self) -> Option<String> {
        if let Ok(k) = std::env::var(&self.cloud_key_env)
            && !k.trim().is_empty()
        {
            return Some(k.trim().to_string());
        }
        if !self.cloud_key_file_explicit {
            let metadata: serde_json::Value = serde_json::from_slice(
                &std::fs::read(self.cloud_key_file.with_extension("key-scope.json")).ok()?,
            )
            .ok()?;
            if metadata != self.credential_scope()? {
                return None;
            }
        }
        std::fs::read_to_string(&self.cloud_key_file)
            .ok()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
    }

    pub fn credential_scope(&self) -> Option<serde_json::Value> {
        let url = reqwest::Url::parse(&self.cloud_url).ok()?;
        Some(
            serde_json::json!({"provider":self.cloud_provider, "origin":url.origin().ascii_serialization()}),
        )
    }

    pub fn save_cloud_key(&self, key: &str) -> Result<(), String> {
        let scope = self
            .credential_scope()
            .ok_or("configure cloud.url before saving a key")?;
        crate::cli::setup::write_key(&self.cloud_key_file, key)?;
        std::fs::write(
            self.cloud_key_file.with_extension("key-scope.json"),
            scope.to_string(),
        )
        .map_err(|e| format!("could not bind saved credential to endpoint origin: {e}"))
    }

    pub fn capability(&self, name: &str) -> bool {
        self.capabilities.get(name).copied().unwrap_or(false)
    }

    /// Calibration identity includes transport and quantization. Cloud outputs never inherit
    /// local thresholds, even when a provider calls its model "kev-4b".
    pub fn decision_identity(&self) -> String {
        match self.backend.as_str() {
            "cloud" => format!("cloud:{}:{}", self.cloud_provider, self.cloud_model),
            "off" => "disabled".into(),
            _ if self.local_runtime == "mlx" => format!(
                "unverified-mlx:{}:{}:{}:{}",
                self.model, self.native_run, self.native_base, self.native_dtype
            ),
            _ => format!(
                "unverified-local:{}:{}",
                self.model,
                self.kev_gguf
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
        }
    }

    /// Tool toggles combine coarse capabilities and explicit per-tool exclusions.
    pub fn tool_enabled(&self, name: &str) -> bool {
        if self.disabled_tools.iter().any(|n| n == name) {
            return false;
        }
        match name {
            "critic_score" | "decide" => self.backend != "off",
            "visual_critic" => self.vision_backend != "off" || self.review_follow_up != "off",
            "cloud_critique" => {
                self.review_follow_up != "off" && self.review_follow_up_target == "cloud"
            }
            "ui_test" => self.capability("web"),
            "ux_critic" => self.capability("ux"),
            "security_critic" => self.capability("security"),
            "code_quality_critic" => self.capability("quality"),
            "desktop_test" | "unity_tests" => self.capability("desktop"),
            "resource_critic" | "hygiene_critic" => self.capability("resources"),
            "contract_critic" => self.capability("contracts"),
            "repository_critic" | "builder_critic" => self.capability("repository"),
            "workflow_discover" | "workflow_run" => self.capability("git_ci"),
            "review_history" => self.capability("history"),
            "technical_debt_critic" => self.capability("debt"),
            "framing_critic" => self.capability("framing"),
            "focus_critic" => self.capability("focus"),
            "architecture_critic" => self.capability("architecture"),
            "compartment_activate" | "continuity_critic" | "architecture_trace" => {
                self.capability("architecture")
            }
            "staleness_critic" => self.capability("staleness"),
            "config_critic" => self.capability("config"),
            "invariant_critic" => self.capability("invariants"),
            "session_critic" | "handoff_critic" => self.capability("sessions"),
            "prompt_critic" => self.capability("prompts"),
            "plugin_list" | "plugin_run" => self.capability("plugins"),
            "route" | "context_trim" | "locate" => {
                self.capability("context") && self.backend != "off"
            }
            "map_eval" => self.capability("domain_maps"),
            _ => true,
        }
    }

    /// Alias of [`Config::load`]: environment variables still override the file.
    pub fn from_env() -> Self {
        Self::load()
    }

    /// Fail closed on partial or ambiguous dedicated placement.
    pub fn validate_gpu_placement(&self) -> Result<(), String> {
        if self.laya_max_batch == Some(0) {
            return Err("kev.max_batch: expected a positive integer".into());
        }
        if self.laya_device == "cpu" && !self.kev_cpu_only {
            return Err(
                "kev.device=cpu requires kev.cpu_only=true for correct GPU coordination".into(),
            );
        }
        if !["auto", "cpu", "cuda", "cuda:0", "vulkan", "vulkan:0"]
            .contains(&self.laya_device.as_str())
        {
            return Err("kev.device: expected auto, cpu, cuda, cuda:0, vulkan or vulkan:0".into());
        }
        match (&self.kev_gpu_uuid, &self.vision_gpu_uuid) {
            (None, None) => Ok(()),
            (Some(kev), Some(vision)) if !kev.eq_ignore_ascii_case(vision) && valid_gpu_uuid(kev) && valid_gpu_uuid(vision) => {
                if self.kev_cpu_only || !["cuda:0", "vulkan:0"].contains(&self.laya_device.as_str()) {
                    return Err("dedicated GPUs require an explicit Kev cuda:0 or vulkan:0 device and cpu_only=false".into());
                }
                if self.laya_device.starts_with("vulkan") && !self.vulkan_visible_devices.as_ref().is_some_and(|v| v.parse::<u32>().is_ok()) {
                    return Err("dedicated Vulkan requires kev.vulkan_visible_devices: one verified Vulkan ordinal".into());
                }
                Ok(())
            }
            _ => Err("dedicated GPUs require kev.gpu_uuid and vision.gpu_uuid as distinct full NVIDIA GPU UUIDs".into()),
        }
    }

    pub fn dedicated_gpus(&self) -> bool {
        self.kev_gpu_uuid.is_some() && self.validate_gpu_placement().is_ok()
    }
}

fn valid_gpu_uuid(value: &str) -> bool {
    let Some(id) = value.strip_prefix("GPU-") else {
        return false;
    };
    id.len() == 36
        && id.chars().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}
