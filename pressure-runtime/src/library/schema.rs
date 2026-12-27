// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//! The local allowlist defines legal settings. A connected tool can offer fewer.
use super::*;

#[derive(Debug)]
pub(super) struct Unsupported;

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Unavailable")
    }
}

impl std::error::Error for Unsupported {}

fn advertised(tool: &V) -> bool {
    tool.is_object() && tool.get("enabled").is_none_or(|enabled| enabled == true)
}

pub(super) fn available(tools: &V) -> R<V> {
    let entries = tools.as_object().ok_or("Missing tools")?;
    Ok(json!(entries.iter().filter(|(_, definition)| advertised(definition)).map(|(name, _)| name).collect::<Vec<_>>()))
}

// Resolve local references and nullable wrappers only. Never fetch a remote schema,
// combine the permissions of different branches, or follow a cycle indefinitely.
fn concrete<'a>(root: &'a V, mut node: &'a V) -> Option<&'a V> {
    for _ in 0..8 {
        if let Some(reference) = node.get("$ref") {
            let pointer = reference.as_str()?.strip_prefix('#')?;
            node = root.pointer(pointer)?;
        } else if let Some(options) = node.get("anyOf").or_else(|| node.get("oneOf")) {
            let mut choices = options.as_array()?.iter().filter(|item| item["type"] != "null");
            node = choices.next()?;
            if choices.next().is_some() {
                return None;
            }
        } else {
            return node.as_object().map(|_| node);
        }
    }
    None
}

fn slider(root: &V, definition: &V, value: &V) -> bool {
    let (Some(schema), Some(n)) = (concrete(root, definition), value.as_f64()) else { return false };
    let numeric = match schema["type"].as_str() {
        Some("number") => true,
        Some("integer") => n.fract() == 0.,
        _ => false,
    };
    numeric
        && schema.get("minimum").is_none_or(|min| min.as_f64().is_some_and(|m| n >= m))
        && schema.get("maximum").is_none_or(|max| max.as_f64().is_some_and(|m| n <= m))
        && schema
            .get("enum")
            .is_none_or(|values| values.as_array().is_some_and(|items| items.iter().any(|v| v.as_f64() == Some(n))))
}

pub(super) fn require(tools: &V, name: &str, args: &V) -> R<()> {
    let tool = &tools[name];
    if !advertised(tool) {
        return Err(Unsupported.into());
    }
    if !matches!(name, "audio-create" | "audio-covers-create" | "audio-extensions-create" | "audio-mashups-create") {
        return Ok(());
    }
    let root = &tool["inputSchema"];
    let fields = concrete(root, root).and_then(|s| s["properties"].as_object()).ok_or(Unsupported)?;
    let supplied = args.as_object().ok_or(Unsupported)?;
    if supplied.keys().any(|k| !fields.get(k).is_some_and(V::is_object)) {
        return Err(Unsupported.into());
    }
    if let Some(controls) = supplied.get("controls") {
        let sliders =
            concrete(root, &fields["controls"]).and_then(|s| s["properties"].as_object()).ok_or(Unsupported)?;
        for (key, value) in controls.as_object().ok_or(Unsupported)? {
            if !sliders.get(key).is_some_and(|schema| slider(root, schema, value)) {
                return Err(Unsupported.into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> V {
        json!({"inputSchema":{"type":"object","properties":{
            "description":{"type":"string"},"idempotency_key":{"type":"string"},
            "controls":{"anyOf":[{"$ref":"#/$defs/Controls"},{"type":"null"}]}
        },"$defs":{"Controls":{"type":"object","properties":{
            "weirdness":{"type":"number","minimum":0,"maximum":0.6},
            "variety":{"type":"integer","enum":[0,2,4]}
        }}}}})
    }

    #[test]
    fn unavailable_tools_are_neither_advertised_nor_callable() {
        let tools = json!({"audio-create":null,"audio-covers-create":{"enabled":false},"audio-mashups-create":false,"account-usage":{"inputSchema":{}}});
        assert_eq!(available(&tools).unwrap(), json!(["account-usage"]));
        for name in ["audio-create", "audio-covers-create", "audio-mashups-create", "audio-extensions-create"] {
            assert!(require(&tools, name, &json!({})).unwrap_err().is::<Unsupported>());
        }
        require(&tools, "account-usage", &json!({})).unwrap();
    }

    #[test]
    fn enforce_the_selected_route_even_for_zero_values() {
        let mut tools = json!({});
        for name in ["audio-create", "audio-covers-create", "audio-extensions-create", "audio-mashups-create"] {
            tools[name] = fixture();
            require(&tools, name, &json!({"controls":{"weirdness":0,"variety":4}})).unwrap();
            for controls in [
                json!({"audio_influence":0}),
                json!({"weirdness":0.61}),
                json!({"variety":1}),
                json!({"style_influence":1}),
            ] {
                assert!(require(&tools, name, &json!({"controls":controls})).is_err());
            }
        }
        let v = json!({"provider":"suno","suno":{"description":"fixture","controls":{"weirdness":0}}});
        let (name, args) = create::payload(&v, "key").unwrap();
        require(&tools, name, &args).unwrap();
        assert_eq!(args["controls"], json!({"weirdness":0}));
        tools[name]["inputSchema"]["properties"]["controls"] = json!({"type":"object","additionalProperties":true});
        assert!(require(&tools, name, &args).is_err());
        require(&tools, name, &json!({"description":"fixture","idempotency_key":"key"})).unwrap();
        assert!(require(&tools, name, &json!({"max_mode":false})).is_err());
    }

    #[test]
    fn malformed_or_recursive_control_schemas_cannot_grant_access() {
        let mut tools = json!({"audio-create":fixture()});
        let args = json!({"controls":{"weirdness":0.2}});
        for bad in [
            json!({"$ref":"#/properties/controls"}),
            json!({"$ref":"https://example.invalid"}),
            json!({"properties":{"weirdness":{"type":"string"}}}),
            V::Null,
        ] {
            tools["audio-create"]["inputSchema"]["properties"]["controls"] = bad;
            assert!(require(&tools, "audio-create", &args).is_err());
        }
    }
}
