//! Chat components sent as JSON (the login phase still uses JSON).

use serde_json::Value;

use crate::proto::text::{strip_legacy_codes, translate};

pub fn component_text(json: &str) -> String {
    match serde_json::from_str::<Value>(json) {
        Ok(v) => {
            let mut out = String::new();
            append(&v, &mut out, 0);
            strip_legacy_codes(&out)
        }
        Err(_) => strip_legacy_codes(json),
    }
}

fn append(v: &Value, out: &mut String, depth: usize) {
    if depth > 64 {
        return;
    }
    match v {
        Value::String(s) => out.push_str(s),
        Value::Array(items) => {
            for item in items {
                append(item, out, depth + 1);
            }
        }
        Value::Object(map) => {
            if let Some(Value::String(t)) = map.get("text") {
                out.push_str(t);
            } else if let Some(Value::String(key)) = map.get("translate") {
                let args: Vec<String> = match map.get("with") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|a| {
                            let mut s = String::new();
                            append(a, &mut s, depth + 1);
                            s
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let fallback = map.get("fallback").and_then(Value::as_str);
                out.push_str(&translate(key, fallback, &args));
            } else if let Some(Value::String(k)) = map.get("keybind") {
                out.push_str(k);
            }
            if let Some(Value::Array(extra)) = map.get("extra") {
                for item in extra {
                    append(item, out, depth + 1);
                }
            }
        }
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Null => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_whitelist_kick() {
        assert_eq!(
            component_text(r#"{"translate":"multiplayer.disconnect.not_whitelisted"}"#),
            "You are not white-listed on this server!"
        );
        assert_eq!(component_text(r#""plain""#), "plain");
        assert_eq!(component_text(r#"{"text":"a","extra":[{"text":"b"},"c"]}"#), "abc");
    }
}
