//! Agent-message v1 validation. contract.json is generated from the canonical
//! integrations/agent-messages/contract.py; a parity test prevents schema drift.
use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON without duplicate keys")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> Result<Unique, M::Error> {
                let mut out = serde_json::Map::new();
                while let Some(key) = m.next_key::<String>()? {
                    if out.contains_key(&key) {
                        return Err(serde::de::Error::custom("duplicate message field"));
                    }
                    out.insert(key, m.next_value::<Unique>()?.0);
                }
                Ok(Unique(Value::Object(out)))
            }
            fn visit_seq<S: SeqAccess<'de>>(self, mut s: S) -> Result<Unique, S::Error> {
                let mut out = Vec::new();
                while let Some(v) = s.next_element::<Unique>()? {
                    out.push(v.0);
                }
                Ok(Unique(Value::Array(out)))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Unique, E> {
                Ok(Unique(json!(v)))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Unique, E> {
                Ok(Unique(json!(v)))
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Unique, E> {
                Ok(Unique(json!(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Unique, E> {
                Ok(Unique(json!(v)))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Unique, E> {
                Ok(Unique(json!(v)))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Unique, E> {
                Ok(Unique(json!(v)))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
        }
        d.deserialize_any(V)
    }
}

pub(super) fn schema() -> Value {
    serde_json::from_str(include_str!("contract.json")).unwrap_or(Value::Null)
}

fn check(value: &Value, spec: &Value) -> Result<(), String> {
    if let Some(values) = spec["enum"].as_array()
        && !values.contains(value)
    {
        return Err("message contains an invalid enum value".into());
    }
    match spec["type"].as_str() {
        Some("object") => {
            let o = value.as_object().ok_or("message field must be an object")?;
            if spec["required"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|k| k.as_str().is_some_and(|k| !o.contains_key(k)))
            {
                return Err("message is missing required fields".into());
            }
            for (key, v) in o {
                let child = &spec["properties"][key];
                if child.is_null() {
                    return Err(format!("unknown message field: {key}"));
                }
                check(v, child)?;
            }
        }
        Some("array") => {
            let a = value.as_array().ok_or("message field must be an array")?;
            if a.len() < spec["minItems"].as_u64().unwrap_or(0) as usize
                || a.len() > spec["maxItems"].as_u64().unwrap_or(8) as usize
            {
                return Err("message list length is outside contract".into());
            }
            for item in a {
                check(item, &spec["items"])?;
            }
        }
        Some("string") => {
            let s = value.as_str().ok_or("message field must be a string")?;
            if s.trim().is_empty()
                || s.chars().count() > spec["maxLength"].as_u64().unwrap_or(300) as usize
            {
                return Err("message string is empty or exceeds contract length".into());
            }
        }
        _ => {}
    }
    Ok(())
}

fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => {
            for v in a {
                strings(v, out);
            }
        }
        Value::Object(o) => {
            for v in o.values() {
                strings(v, out);
            }
        }
        _ => {}
    }
}

pub(super) fn validate(raw: &str) -> Result<Value, String> {
    if raw.len() > 4096 {
        return Err("message exceeds 4096 UTF-8 bytes; cite permanent evidence instead".into());
    }
    let value = serde_json::from_str::<Unique>(raw)
        .map_err(|e| format!("message must be one JSON object without duplicate keys: {e}"))?
        .0;
    let schema = schema();
    let kind = value["kind"].as_str().ok_or("message kind is required")?;
    let spec = schema["oneOf"]
        .as_array()
        .ok_or("embedded message schema invalid")?
        .iter()
        .find(|s| s["properties"]["kind"]["enum"][0] == kind)
        .ok_or("unknown message kind")?;
    check(&value, spec)?;
    let mut text = Vec::new();
    strings(&value, &mut text);
    if text.iter().any(|s| {
        matches!(
            s.trim().to_lowercase().as_str(),
            "..." | "…" | "todo" | "tbd" | "n/a" | "<...>"
        )
    }) {
        return Err("message placeholders are not accepted".into());
    }
    let words = text
        .iter()
        .map(|s| s.split_whitespace().count())
        .sum::<usize>();
    if words > schema["x-word-limits"][kind].as_u64().unwrap_or(0) as usize {
        return Err("message exceeds its kind's word budget".into());
    }
    let polite=regex::Regex::new(r"(?i)^(?:(?:hi|hello|hey|dear)\b[ ,!:.-]*|please\b|(?:thanks|thank you)\b)|(?:thanks|thank you)[.! ]*$").map_err(|e|e.to_string())?;
    for key in ["goal", "summary", "problem", "question", "next"] {
        if value[key].as_str().is_some_and(|s| polite.is_match(s)) {
            return Err("omit agent greetings, pleasantries and sign-offs; preserve facts".into());
        }
    }
    for c in value["checks"].as_array().into_iter().flatten() {
        if matches!(c["status"].as_str(), Some("fail" | "not_run"))
            && c["detail"].as_str().is_none_or(|s| s.trim().is_empty())
        {
            return Err("failed or unrun checks require detail".into());
        }
    }
    Ok(value)
}
