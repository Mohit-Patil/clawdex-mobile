use crate::*;

pub(crate) const DEFAULT_MAX_VOICE_TRANSCRIPTION_BYTES: usize = 100 * 1024 * 1024;

pub(crate) async fn transcribe_voice(
    request: VoiceTranscribeRequest,
) -> Result<Value, BridgeError> {
    let max_voice_transcription_bytes = resolve_max_voice_transcription_bytes();
    let estimated_size = estimate_base64_decoded_size(&request.data_base64)?;
    if estimated_size > max_voice_transcription_bytes {
        return Err(BridgeError::invalid_params(&format!(
            "audio payload exceeds max size of {max_voice_transcription_bytes} bytes",
        )));
    }

    let audio_bytes = decode_base64_payload(&request.data_base64)?;

    // Minimum ~16KB — roughly 0.5s at 16kHz 16-bit mono.
    if audio_bytes.len() < 16_000 {
        return Err(BridgeError::invalid_params(
            "audio payload too short (minimum ~0.5 seconds required)",
        ));
    }
    if audio_bytes.len() > max_voice_transcription_bytes {
        return Err(BridgeError::invalid_params(&format!(
            "audio payload exceeds max size of {max_voice_transcription_bytes} bytes",
        )));
    }

    // Resolve auth: env vars first, then ~/.codex/auth.json.
    let (endpoint, bearer_token, include_model) = resolve_transcription_auth()?;
    let normalized_mime_type = normalize_transcription_mime_type(request.mime_type.as_deref());
    let normalized_file_name =
        normalize_transcription_file_name(request.file_name.as_deref(), &normalized_mime_type);

    let file_part = reqwest::multipart::Part::bytes(audio_bytes)
        .file_name(normalized_file_name)
        .mime_str(&normalized_mime_type)
        .map_err(|e| BridgeError::server(&e.to_string()))?;

    let mut form = reqwest::multipart::Form::new().part("file", file_part);

    if include_model {
        form = form.text("model", "gpt-4o-transcribe");
    }

    if let Some(prompt) = request.prompt {
        let trimmed = prompt.trim().to_string();
        if !trimmed.is_empty() {
            form = form.text("prompt", trimmed);
        }
    }

    let response = transcription_http_client()
        .post(&endpoint)
        .bearer_auth(&bearer_token)
        .multipart(form)
        .send()
        .await
        .map_err(|e| BridgeError::server(&e.to_string()))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "<unreadable>".to_string());
        return Err(BridgeError {
            code: -32000,
            message: format!("transcription API returned HTTP {status}"),
            data: Some(json!({ "status": status, "body": body })),
        });
    }

    let body: Value = response
        .json()
        .await
        .map_err(|e| BridgeError::server(&e.to_string()))?;

    let text = body["text"].as_str().unwrap_or("").to_string();

    Ok(serde_json::to_value(VoiceTranscribeResponse { text })
        .map_err(|e| BridgeError::server(&e.to_string()))?)
}

pub(crate) fn transcription_http_client() -> &'static HttpClient {
    static CLIENT: OnceLock<HttpClient> = OnceLock::new();
    CLIENT.get_or_init(HttpClient::new)
}

pub(crate) fn resolve_transcription_auth() -> Result<(String, String, bool), BridgeError> {
    // Path 1: OPENAI_API_KEY env var → OpenAI direct API.
    if let Some(api_key) = read_non_empty_env("OPENAI_API_KEY") {
        return Ok((
            "https://api.openai.com/v1/audio/transcriptions".to_string(),
            api_key,
            true,
        ));
    }

    // Path 2: bridge ChatGPT auth (env, cached legacy mobile login, or persisted bridge cache)
    // → ChatGPT backend.
    if let Some(access_token) = resolve_bridge_chatgpt_access_token_for_transcription() {
        return Ok((
            "https://chatgpt.com/backend-api/transcribe".to_string(),
            access_token,
            false,
        ));
    }

    // Fall back to ~/.codex/auth.json.
    let auth_path = resolve_codex_auth_json_path();
    if let Some(path) = auth_path {
        if let Ok(contents) = std::fs::read_to_string(&path) {
            if let Ok(auth) = serde_json::from_str::<Value>(&contents) {
                // Check for OPENAI_API_KEY field.
                if let Some(key) = auth.get("OPENAI_API_KEY").and_then(|v| v.as_str()) {
                    let trimmed = key.trim();
                    if !trimmed.is_empty() {
                        return Ok((
                            "https://api.openai.com/v1/audio/transcriptions".to_string(),
                            trimmed.to_string(),
                            true,
                        ));
                    }
                }

                // Check for chatgpt auth mode with access_token.
                let is_chatgpt_mode = auth
                    .get("auth_mode")
                    .and_then(|v| v.as_str())
                    .map(|m| m == "chatgpt")
                    .unwrap_or(false);

                if is_chatgpt_mode {
                    if let Some(token) = auth
                        .get("tokens")
                        .and_then(|t| t.get("access_token"))
                        .and_then(|v| v.as_str())
                    {
                        let trimmed = token.trim();
                        if !trimmed.is_empty() {
                            return Ok((
                                "https://chatgpt.com/backend-api/transcribe".to_string(),
                                trimmed.to_string(),
                                false,
                            ));
                        }
                    }
                }
            }
        }
    }

    Err(BridgeError {
        code: -32002,
        message:
            "no transcription credentials found: set OPENAI_API_KEY or BRIDGE_CHATGPT_ACCESS_TOKEN, or finish Codex-managed ChatGPT login so auth.json exists"
                .to_string(),
        data: None,
    })
}

pub(crate) fn resolve_codex_auth_json_path() -> Option<PathBuf> {
    if let Some(codex_home) = read_non_empty_env("CODEX_HOME") {
        let path = PathBuf::from(codex_home).join("auth.json");
        if path.is_file() {
            return Some(path);
        }
    }
    let home = read_non_empty_env("HOME")?;
    let path = PathBuf::from(home).join(".codex").join("auth.json");
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

pub(crate) fn resolve_max_voice_transcription_bytes() -> usize {
    read_non_empty_env("BRIDGE_MAX_VOICE_TRANSCRIPTION_BYTES")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_MAX_VOICE_TRANSCRIPTION_BYTES)
}

pub(crate) fn normalize_transcription_mime_type(raw_mime_type: Option<&str>) -> String {
    let Some(raw_mime_type) = raw_mime_type
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return "audio/wav".to_string();
    };

    let base_mime = raw_mime_type
        .split(';')
        .next()
        .map(str::trim)
        .unwrap_or("")
        .to_ascii_lowercase();

    match base_mime.as_str() {
        "audio/wav" | "audio/x-wav" | "audio/wave" => "audio/wav".to_string(),
        "audio/mp4" => "audio/mp4".to_string(),
        "audio/m4a" | "audio/x-m4a" => "audio/m4a".to_string(),
        "audio/aac" => "audio/aac".to_string(),
        "audio/mpeg" | "audio/mp3" | "audio/mpga" => "audio/mpeg".to_string(),
        "audio/webm" => "audio/webm".to_string(),
        "audio/ogg" => "audio/ogg".to_string(),
        "audio/flac" | "audio/x-flac" => "audio/flac".to_string(),
        _ => "audio/wav".to_string(),
    }
}

pub(crate) fn normalize_transcription_file_name(raw_name: Option<&str>, mime_type: &str) -> String {
    let mut file_name = raw_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(sanitize_filename)
        .unwrap_or_else(|| "audio".to_string());

    if !file_name.contains('.') {
        file_name.push('.');
        file_name.push_str(infer_transcription_extension_from_mime(mime_type));
    }

    file_name
}

pub(crate) fn infer_transcription_extension_from_mime(mime_type: &str) -> &'static str {
    match mime_type {
        "audio/wav" => "wav",
        "audio/mp4" | "audio/m4a" => "m4a",
        "audio/aac" => "aac",
        "audio/mpeg" => "mp3",
        "audio/webm" => "webm",
        "audio/ogg" => "ogg",
        "audio/flac" => "flac",
        _ => "wav",
    }
}
