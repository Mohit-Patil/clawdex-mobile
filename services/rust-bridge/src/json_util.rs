use crate::*;

pub(crate) fn parse_internal_id(value: Option<&Value>) -> Option<u64> {
    let value = value?;

    if let Some(number) = value.as_u64() {
        return Some(number);
    }

    if let Some(number) = value.as_i64() {
        if number >= 0 {
            return Some(number as u64);
        }
    }

    if let Some(raw) = value.as_str() {
        return raw.parse::<u64>().ok();
    }

    None
}

pub(crate) fn read_string(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

pub(crate) fn parse_string_array_strict(value: Option<&Value>) -> Option<Vec<String>> {
    let entries = value.and_then(Value::as_array)?;
    if entries.is_empty() {
        return None;
    }

    let mut parsed = Vec::with_capacity(entries.len());
    for entry in entries {
        let text = entry.as_str()?;
        parsed.push(text.to_string());
    }

    Some(parsed)
}

pub(crate) fn read_string_array(value: Option<&Value>) -> Option<Vec<String>> {
    parse_string_array_strict(value)
}

pub(crate) fn read_shell_command(value: Option<&Value>) -> Option<String> {
    if let Some(command) = read_string(value) {
        return Some(command);
    }

    read_string_array(value).map(|parts| parts.join(" "))
}

pub(crate) fn read_bool(value: Option<&Value>) -> Option<bool> {
    value.and_then(Value::as_bool)
}

pub(crate) fn now_iso() -> String {
    Utc::now().to_rfc3339()
}
