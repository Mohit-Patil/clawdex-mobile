use crate::*;

pub(crate) const BRIDGE_THREAD_LIST_CURSOR_PREFIX: &str = "bridge:";

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BridgeRuntimeEngine {
    Codex,
    Opencode,
    Cursor,
}

impl BridgeRuntimeEngine {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Opencode => "opencode",
            Self::Cursor => "cursor",
        }
    }
}

pub(crate) fn parse_bridge_runtime_engine(value: &str) -> Option<BridgeRuntimeEngine> {
    match value.trim().to_ascii_lowercase().as_str() {
        "codex" => Some(BridgeRuntimeEngine::Codex),
        "opencode" => Some(BridgeRuntimeEngine::Opencode),
        "cursor" => Some(BridgeRuntimeEngine::Cursor),
        _ => None,
    }
}

pub(crate) fn is_known_engine(value: &str) -> bool {
    matches!(value, "codex" | "opencode" | "cursor")
}

pub(crate) fn decode_engine_qualified_id(value: &str) -> String {
    let trimmed = value.trim();
    match trimmed.split_once(':') {
        Some(("codex", raw)) | Some(("opencode", raw)) | Some(("cursor", raw))
            if !raw.trim().is_empty() =>
        {
            raw.trim().to_string()
        }
        _ => trimmed.to_string(),
    }
}

pub(crate) fn encode_engine_qualified_id(engine: BridgeRuntimeEngine, value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    match trimmed.split_once(':') {
        Some((prefix, raw)) if is_known_engine(prefix) && !raw.trim().is_empty() => {
            format!("{prefix}:{}", raw.trim())
        }
        _ => format!("{}:{trimmed}", engine.as_str()),
    }
}

pub(crate) fn normalize_forwarded_ids(value: Value) -> Value {
    normalize_forwarded_ids_for_key(None, value)
}

pub(crate) fn normalize_forwarded_params(value: Value) -> Value {
    strip_bridge_routing_fields(normalize_forwarded_ids(value))
}

pub(crate) fn normalize_forwarded_ids_for_key(key: Option<&str>, value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let normalized = object
                .into_iter()
                .map(|(child_key, child_value)| {
                    let normalized_value =
                        normalize_forwarded_ids_for_key(Some(child_key.as_str()), child_value);
                    (child_key, normalized_value)
                })
                .collect();
            Value::Object(normalized)
        }
        Value::Array(values) => Value::Array(
            values
                .into_iter()
                .map(|item| normalize_forwarded_ids_for_key(key, item))
                .collect(),
        ),
        Value::String(raw) if key.is_some_and(is_engine_id_field) => {
            Value::String(decode_engine_qualified_id(&raw))
        }
        other => other,
    }
}

pub(crate) fn strip_bridge_routing_fields(value: Value) -> Value {
    match value {
        Value::Object(mut object) => {
            object.remove("engine");
            Value::Object(object)
        }
        other => other,
    }
}

pub(crate) fn is_engine_id_field(key: &str) -> bool {
    matches!(
        key,
        "threadId"
            | "thread_id"
            | "conversationId"
            | "conversation_id"
            | "parentThreadId"
            | "parent_thread_id"
    )
}

pub(crate) fn normalize_forwarded_notification(
    method: &str,
    params: Value,
    engine: BridgeRuntimeEngine,
) -> Value {
    let normalized = qualify_engine_ids(params, engine);
    if method.starts_with("thread/") {
        return normalize_thread_payload_container(normalized, engine);
    }

    normalized
}

pub(crate) fn normalize_forwarded_result(
    method: &str,
    result: Value,
    engine: BridgeRuntimeEngine,
) -> Value {
    let normalized = qualify_engine_ids(result, engine);
    match method {
        "thread/list" => normalize_thread_list_result(normalized, engine),
        "thread/loaded/list" => normalize_loaded_thread_ids_result(normalized, engine),
        "thread/read" | "thread/start" | "thread/fork" => {
            normalize_thread_payload_container(normalized, engine)
        }
        _ => normalized,
    }
}

pub(crate) fn qualify_engine_ids(value: Value, engine: BridgeRuntimeEngine) -> Value {
    qualify_engine_ids_for_key(None, value, engine)
}

pub(crate) fn qualify_engine_ids_for_key(
    key: Option<&str>,
    value: Value,
    engine: BridgeRuntimeEngine,
) -> Value {
    match value {
        Value::Object(object) => {
            let normalized = object
                .into_iter()
                .map(|(child_key, child_value)| {
                    let normalized_value =
                        qualify_engine_ids_for_key(Some(child_key.as_str()), child_value, engine);
                    (child_key, normalized_value)
                })
                .collect();
            Value::Object(normalized)
        }
        Value::Array(values) => Value::Array(
            values
                .into_iter()
                .map(|item| qualify_engine_ids_for_key(key, item, engine))
                .collect(),
        ),
        Value::String(raw) if key.is_some_and(is_engine_id_field) => {
            Value::String(encode_engine_qualified_id(engine, &raw))
        }
        other => other,
    }
}

pub(crate) fn normalize_thread_list_result(value: Value, engine: BridgeRuntimeEngine) -> Value {
    let Value::Object(mut object) = value else {
        return value;
    };

    if let Some(Value::Array(entries)) = object.get_mut("data") {
        for entry in entries.iter_mut() {
            let next_value = match entry {
                Value::String(raw_id) => json!(encode_engine_qualified_id(engine, raw_id)),
                _ => normalize_thread_record(entry.take(), engine),
            };
            *entry = next_value;
        }
    }

    Value::Object(object)
}

pub(crate) fn normalize_loaded_thread_ids_result(
    value: Value,
    engine: BridgeRuntimeEngine,
) -> Value {
    let Value::Object(mut object) = value else {
        return value;
    };

    if let Some(Value::Array(entries)) = object.get_mut("data") {
        for entry in entries.iter_mut() {
            if let Some(id) = entry.as_str() {
                *entry = json!(encode_engine_qualified_id(engine, id));
            }
        }
    }

    Value::Object(object)
}

pub(crate) fn is_dual_engine_aggregate_method(method: &str) -> bool {
    matches!(method, "thread/list" | "thread/loaded/list")
}

pub(crate) fn route_engine_from_params(params: Option<&Value>) -> Option<BridgeRuntimeEngine> {
    let params = params?.as_object()?;
    let thread_id = read_string(
        params
            .get("threadId")
            .or_else(|| params.get("thread_id"))
            .or_else(|| params.get("conversationId"))
            .or_else(|| params.get("conversation_id"))
            .or_else(|| params.get("parentThreadId"))
            .or_else(|| params.get("parent_thread_id")),
    );
    if let Some(thread_id) = thread_id.as_deref() {
        if let Some((engine, _)) = parse_engine_qualified_id(&thread_id) {
            return Some(engine);
        }
    }

    let explicit_engine = params
        .get("engine")
        .and_then(Value::as_str)
        .and_then(parse_bridge_runtime_engine);
    if explicit_engine.is_some() {
        return explicit_engine;
    }

    thread_id
        .as_deref()
        .and_then(infer_unqualified_thread_engine)
}

pub(crate) fn parse_engine_qualified_id(value: &str) -> Option<(BridgeRuntimeEngine, String)> {
    let trimmed = value.trim();
    let (prefix, raw) = trimmed.split_once(':')?;
    let engine = parse_bridge_runtime_engine(prefix)?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    Some((engine, raw.to_string()))
}

pub(crate) fn infer_unqualified_thread_engine(value: &str) -> Option<BridgeRuntimeEngine> {
    let trimmed = value.trim();
    if trimmed.starts_with("agent-") {
        return Some(BridgeRuntimeEngine::Cursor);
    }
    None
}

pub(crate) fn extract_thread_list_entries(result: &Value) -> Vec<Value> {
    result
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn extract_thread_list_cursor(params: Option<&Value>) -> Option<String> {
    params
        .and_then(Value::as_object)
        .and_then(|object| object.get("cursor"))
        .and_then(|value| read_string(Some(value)))
}

pub(crate) fn thread_list_params_with_cursor(
    params: Option<&Value>,
    cursor: Option<&str>,
) -> Value {
    let mut object = params
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    match cursor {
        Some(cursor) if !cursor.trim().is_empty() => {
            object.insert("cursor".to_string(), json!(cursor.trim()));
        }
        _ => {
            object.insert("cursor".to_string(), Value::Null);
        }
    }

    Value::Object(object)
}

pub(crate) fn extract_next_cursor(result: &Value) -> Option<String> {
    read_string(result.get("nextCursor"))
}

pub(crate) fn extract_backwards_cursor(result: &Value) -> Option<String> {
    read_string(result.get("backwardsCursor"))
}

pub(crate) fn encode_bridge_thread_list_cursor(
    cursors: &[(BridgeRuntimeEngine, String)],
) -> Option<String> {
    if cursors.is_empty() {
        return None;
    }

    let mut object = serde_json::Map::new();
    for (engine, cursor) in cursors {
        let cursor = cursor.trim();
        if cursor.is_empty() {
            continue;
        }
        object.insert(engine.as_str().to_string(), json!(cursor));
    }

    if object.is_empty() {
        return None;
    }

    let raw = serde_json::to_vec(&Value::Object(object)).ok()?;
    Some(format!(
        "{BRIDGE_THREAD_LIST_CURSOR_PREFIX}{}",
        general_purpose::URL_SAFE_NO_PAD.encode(raw)
    ))
}

pub(crate) fn decode_bridge_thread_list_cursor(
    raw: &str,
) -> Option<HashMap<BridgeRuntimeEngine, String>> {
    let encoded = raw.trim().strip_prefix(BRIDGE_THREAD_LIST_CURSOR_PREFIX)?;
    let decoded = general_purpose::URL_SAFE_NO_PAD.decode(encoded).ok()?;
    let value: Value = serde_json::from_slice(&decoded).ok()?;
    let object = value.as_object()?;
    let mut cursors = HashMap::new();

    for (engine_key, cursor_value) in object {
        let Some(engine) = parse_bridge_runtime_engine(engine_key) else {
            continue;
        };
        let Some(cursor) = read_string(Some(cursor_value)).filter(|cursor| !cursor.is_empty())
        else {
            continue;
        };
        cursors.insert(engine, cursor);
    }

    (!cursors.is_empty()).then_some(cursors)
}

pub(crate) fn extract_loaded_thread_ids(result: &Value) -> Vec<String> {
    result
        .get("data")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

pub(crate) fn merge_thread_list_results(results: Vec<(BridgeRuntimeEngine, Value)>) -> Value {
    let mut entries = Vec::new();
    let mut next_cursors = Vec::new();
    let mut backwards_cursor = None;
    let result_count = results.len();

    for (engine, result) in results {
        let normalized = normalize_forwarded_result("thread/list", result, engine);
        if let Some(cursor) = extract_next_cursor(&normalized) {
            next_cursors.push((engine, cursor));
        }
        if result_count == 1 {
            backwards_cursor = extract_backwards_cursor(&normalized);
        }
        entries.extend(extract_thread_list_entries(&normalized));
    }

    entries.sort_by(|left, right| {
        let left_updated = parse_internal_id(left.get("updatedAt")).unwrap_or(0);
        let right_updated = parse_internal_id(right.get("updatedAt")).unwrap_or(0);
        right_updated.cmp(&left_updated).then_with(|| {
            read_string(left.get("id"))
                .unwrap_or_default()
                .cmp(&read_string(right.get("id")).unwrap_or_default())
        })
    });

    let next_cursor = if result_count == 1 {
        next_cursors.first().map(|(_, cursor)| cursor.clone())
    } else {
        encode_bridge_thread_list_cursor(&next_cursors)
    };

    json!({
        "data": entries,
        "nextCursor": next_cursor,
        "backwardsCursor": backwards_cursor,
    })
}

pub(crate) fn merge_loaded_thread_ids_results(results: Vec<(BridgeRuntimeEngine, Value)>) -> Value {
    let mut ids = Vec::new();

    for (engine, result) in results {
        let normalized = normalize_forwarded_result("thread/loaded/list", result, engine);
        ids.extend(extract_loaded_thread_ids(&normalized));
    }

    ids.sort();
    ids.dedup();
    json!({ "data": ids })
}

pub(crate) fn normalize_thread_payload_container(
    value: Value,
    engine: BridgeRuntimeEngine,
) -> Value {
    let Value::Object(mut object) = value else {
        return value;
    };

    if let Some(thread_value) = object.remove("thread") {
        object.insert(
            "thread".to_string(),
            normalize_thread_record(thread_value, engine),
        );
        return Value::Object(object);
    }

    if looks_like_thread_record(&object) {
        return normalize_thread_record(Value::Object(object), engine);
    }

    Value::Object(object)
}

pub(crate) fn normalize_thread_record(value: Value, engine: BridgeRuntimeEngine) -> Value {
    let value = qualify_engine_ids(value, engine);
    let Value::Object(mut object) = value else {
        return value;
    };

    if engine == BridgeRuntimeEngine::Codex {
        enrich_thread_record_with_rollout_mcp_media(&mut object);
    }

    if let Some(id) = object.get("id").and_then(Value::as_str) {
        object.insert(
            "id".to_string(),
            json!(encode_engine_qualified_id(engine, id)),
        );
    }
    object.insert("engine".to_string(), json!(engine.as_str()));
    Value::Object(object)
}

pub(crate) fn looks_like_thread_record(object: &serde_json::Map<String, Value>) -> bool {
    object.contains_key("id")
        || object.contains_key("turns")
        || object.contains_key("updatedAt")
        || object.contains_key("createdAt")
        || object.contains_key("cwd")
}
