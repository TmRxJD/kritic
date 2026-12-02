//! Required, independently usable companions. Pins establish reviewed byte identity, not truth.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

const LIMIT: u64 = 1_000_000;
const REPAIR: &str = "Install the compatible standalone WSNH v1 companion and Researcher skill, then record reviewed absolute paths and SHA-256 pins in <kritic-home>/companions.json (docs/configuration.md). Run kritic doctor; help, setup and uninstall remain available. Never replace mismatched pins without reviewing the source.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub path: PathBuf,
    pub sha256: String,
}
/// Normalize Windows canonical local drive paths without accepting UNC or device paths.
pub fn local_path(path: &Path) -> Result<PathBuf, String> {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix("\\\\?\\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return Ok(PathBuf::from(rest));
        }
        return Err("companion pins refuse UNC and device paths".into());
    }
    Ok(path.to_owned())
}
impl Pin {
    pub fn read(&self) -> Result<Vec<u8>, String> {
        let path = local_path(&self.path)?;
        if !path.is_absolute()
            || path.to_string_lossy().starts_with("//")
            || path.to_string_lossy().starts_with("\\\\")
        {
            return Err("companion pins require absolute local file paths".into());
        }
        if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("companion SHA-256 must be 64 lowercase hexadecimal characters".into());
        }
        let raw = read(&path)?;
        if digest(&raw) != self.sha256 {
            return Err(format!(
                "required companion hash mismatch: {}",
                self.path.display()
            ));
        }
        Ok(raw)
    }
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wsnh {
    skill: Pin,
    companion: Pin,
    validator: Pin,
    schema: Pin,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Researcher {
    skill: Pin,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    wsnh_contract: u32,
    researcher_contract: u32,
    python: PathBuf,
    wsnh: Wsnh,
    researcher: Researcher,
}

#[derive(Debug, Clone)]
pub struct Verified {
    manifest: Manifest,
    identity: String,
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let file =
        File::open(path).map_err(|e| format!("required companion {}: {e}", path.display()))?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("required companion must be a regular file".into());
    }
    let mut raw = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut raw)
        .map_err(|e| e.to_string())?;
    if raw.len() as u64 > LIMIT {
        return Err("required companion exceeds 1 MB".into());
    }
    Ok(raw)
}
fn digest(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn repair(error: String) -> String {
    format!("Kritic required companions unavailable: {error}. {REPAIR}")
}

/// Observe every actual pin on every use; only completed protocol probes may be cached.
pub fn observe(home: &Path) -> Result<Verified, String> {
    let path = home.join("companions.json");
    let result = (|| {
        let raw = read(&path)?;
        let m: Manifest =
            serde_json::from_slice(&raw).map_err(|e| format!("companions.json: {e}"))?;
        if m.version != 1 || m.wsnh_contract != 1 || m.researcher_contract != 1 {
            return Err(
                "requires companion manifest v1, WSNH contract v1 and Researcher contract v1"
                    .into(),
            );
        }
        if !m.python.is_absolute() || !m.python.is_file() {
            return Err("companion python must be an existing absolute interpreter path".into());
        }
        let pins = [
            &m.wsnh.skill,
            &m.wsnh.companion,
            &m.wsnh.validator,
            &m.wsnh.schema,
            &m.researcher.skill,
        ];
        let mut identity = raw;
        identity.extend_from_slice(
            path.canonicalize()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .as_bytes(),
        );
        for pin in pins {
            pin.read()?;
            identity.extend_from_slice(
                pin.path
                    .canonicalize()
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .as_bytes(),
            );
            identity.extend_from_slice(pin.sha256.as_bytes());
        }
        if m.wsnh.companion.path.parent() != m.wsnh.validator.path.parent()
            || m.wsnh.companion.path.file_name().and_then(|v| v.to_str()) != Some("companion.py")
            || m.wsnh.validator.path.file_name().and_then(|v| v.to_str()) != Some("validator.py")
        {
            return Err("WSNH companion.py and validator.py must be the matched standalone pair in one directory".into());
        }
        let schema: Value =
            serde_json::from_slice(&m.wsnh.schema.read()?).map_err(|e| e.to_string())?;
        compatible_schema(&schema)?;
        Ok(Verified {
            manifest: m,
            identity: digest(&identity),
        })
    })();
    result.map_err(repair)
}
fn compatible_schema(schema: &Value) -> Result<(), String> {
    if schema.pointer("/properties/version/const") != Some(&json!(1))
        || schema.pointer("/properties/research").is_none()
        || schema
            .pointer("/properties/authority/properties/researcher")
            .is_none()
    {
        return Err("standalone WSNH schema lacks required v1 Researcher evidence contract".into());
    }
    Ok(())
}

/// Verify the standalone protocol without a model. Cache keyed by observed source and manifest identity.
pub async fn require(home: &Path) -> Result<Verified, String> {
    static PASSED: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    let verified = observe(home)?;
    let cache = PASSED.get_or_init(|| Mutex::new(BTreeSet::new()));
    if cache
        .lock()
        .map_err(|_| repair("dependency cache unavailable".into()))?
        .contains(&verified.identity)
    {
        return Ok(verified);
    }
    let schema = verified.invoke(Some("--schema"), &json!({})).await?;
    compatible_schema(&schema).map_err(repair)?;
    let expected: Value = serde_json::from_slice(&verified.manifest.wsnh.schema.read()?)
        .map_err(|e| repair(e.to_string()))?;
    if schema != expected {
        return Err(repair(
            "WSNH runtime schema differs from its reviewed schema pin".into(),
        ));
    }
    // Re-observe after execution, so a changed source cannot earn a cached positive observation.
    if observe(home)?.identity != verified.identity {
        return Err(repair(
            "companion changed during protocol verification".into(),
        ));
    }
    let mut entries = cache
        .lock()
        .map_err(|_| repair("dependency cache unavailable".into()))?;
    if entries.len() >= 64 {
        entries.clear();
    }
    entries.insert(verified.identity.clone());
    Ok(verified)
}
impl Verified {
    pub fn researcher(&self) -> &Pin {
        &self.manifest.researcher.skill
    }
    pub fn wsnh_skill(&self) -> &Pin {
        &self.manifest.wsnh.skill
    }
    pub fn identity(&self) -> &str {
        &self.identity
    }
    async fn invoke(&self, arg: Option<&str>, input: &Value) -> Result<Value, String> {
        let mut cmd = tokio::process::Command::new(&self.manifest.python);
        // Load the exact pinned source pair, so an unrelated stale/tampered .pyc cannot replace validator bytes.
        const BOOTSTRAP: &str = "import sys,types,io,json\nfrom pathlib import Path\nv=Path(sys.argv[1]);c=Path(sys.argv[2]);m=types.ModuleType('validator');m.__file__=str(v)\nexec(compile(v.read_bytes(),str(v),'exec'),m.__dict__);sys.modules['validator']=m\nsys.argv=[str(c)]+sys.argv[3:];output=io.StringIO();stdout=sys.stdout;sys.stdout=output\ntry:\n exec(compile(c.read_bytes(),str(c),'exec'),{'__name__':'__main__','__file__':str(c)})\nexcept SystemExit as e:\n if e.code not in (None,0):\n  sys.stdout=stdout;print(json.dumps({'error':'standalone WSNH exited '+str(e.code)+': '+output.getvalue().strip()}));raise\nfinally:\n sys.stdout=stdout\nprint(output.getvalue(),end='')\n";
        cmd.arg("-I")
            .arg("-B")
            .arg("-c")
            .arg(BOOTSTRAP)
            .arg(&self.manifest.wsnh.validator.path)
            .arg(&self.manifest.wsnh.companion.path);
        if let Some(arg) = arg {
            cmd.arg(arg);
        }
        let output = crate::proc::run_streaming(cmd, input, 10, "required_companions")
            .await
            .map_err(repair)?;
        let value: Value = serde_json::from_str(&output.stdout)
            .map_err(|e| repair(format!("WSNH protocol JSON: {e}; {}", output.stderr_tail)))?;
        if let Some(error) = value.get("error") {
            return Err(repair(format!("WSNH validator: {error}")));
        }
        Ok(value)
    }
    /// Reuse the standalone WSNH validator; this is evidence validation, not task admission.
    pub async fn validate_plan(&self, plan: &Value) -> Result<(), String> {
        let result = self
            .invoke(None, &json!({"action":"validate","plan":plan}))
            .await?;
        if result.get("valid") != Some(&json!(true))
            || result.get("contract_version") != Some(&json!(1))
            || result.get("admitted") != Some(&json!(false))
        {
            return Err(repair(
                "WSNH did not return a valid standalone v1 evidence result".into(),
            ));
        }
        Ok(())
    }
}
#[cfg(test)]
pub(crate) mod tests;
