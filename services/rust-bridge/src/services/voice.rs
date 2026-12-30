//! Dictation. The bridge hands a recording to OpenAI, because the phone has no key of its own
//! (docs/voice-transcription.md).

use crate::{
    config::read_non_empty_env,
    core::{
        error::{CoreError, Result},
        model::ErrorCode,
    },
    cut,
    error::BridgeError,
    legacy::protocol::{VoiceTranscribeRequest, VoiceTranscribeResponse},
    services::{
        blocking, bug,
        uploads::{decode_base64, safe_name},
    },
    state_dir::home_dir,
};
use reqwest::{
    multipart::{Form, Part},
    Client,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

pub(crate) const DEFAULT_MAX_VOICE_TRANSCRIPTION_BYTES: usize = 100 * 1024 * 1024;

/// The shipped apps wait 180 seconds for an answer.
const TIME: Duration = Duration::from_secs(120);

/// `bridge/voice/transcribe` of the shipped apps.
pub(crate) async fn transcribe_voice(
    request: VoiceTranscribeRequest,
) -> std::result::Result<Value, BridgeError> {
    let audio = decode_base64(&request.data_base64)?;
    let name = request.file_name.as_deref();
    let mime = request.mime_type.as_deref();
    let text = transcribe(audio, name, mime, request.prompt.as_deref()).await?;
    Ok(json!(VoiceTranscribeResponse { text }))
}

/// What is said in a recording. The service spells names as they are in `prompt`.
pub(crate) async fn transcribe(
    audio: Vec<u8>,
    name: Option<&str>,
    mime: Option<&str>,
    prompt: Option<&str>,
) -> Result<String> {
    let limit = resolve_max_voice_transcription_bytes();
    if audio.len() > limit {
        let message = format!("The recording is larger than {limit} bytes.");
        let error = CoreError::new(ErrorCode::TooLarge, message);
        return Err(error.with(|data| data.limit = Some(limit as u64)));
    }
    let access = blocking(resolve_transcription_auth).await?;
    ask(access, audio, name, mime, prompt).await
}

/// Where to send a recording, with which token, and whether that is the public API.
type Access = (String, String, bool);

async fn ask(
    (url, token, is_public_api): Access,
    audio: Vec<u8>,
    name: Option<&str>,
    mime: Option<&str>,
    prompt: Option<&str>,
) -> Result<String> {
    let mime = normalize_transcription_mime_type(mime);
    let file = Part::bytes(audio).file_name(normalize_transcription_file_name(name, &mime));
    let file = file.mime_str(&mime).map_err(|error| bug(&error))?;
    let mut form = Form::new().part("file", file);
    if is_public_api {
        form = form.text("model", "gpt-4o-transcribe");
    }
    if let Some(prompt) = prompt.map(str::trim).filter(|prompt| !prompt.is_empty()) {
        form = form.text("prompt", prompt.to_string());
    }

    static CLIENT: OnceLock<Client> = OnceLock::new();
    let request = CLIENT.get_or_init(Client::new).post(url);
    let request = request.bearer_auth(token).multipart(form).timeout(TIME);
    let answer = request.send().await.map_err(no_answer)?;
    let status = answer.status();
    let body = answer.text().await.map_err(no_answer)?;
    let body: Value = serde_json::from_str(&body).unwrap_or_default();
    if status.is_success() {
        let text = body["text"].as_str().map(str::to_string);
        return text.ok_or_else(|| failed("The transcription service sent no text."));
    }
    if matches!(status.as_u16(), 401 | 403) {
        let message = "The transcription service does not accept the sign-in of this computer.";
        return Err(CoreError::new(ErrorCode::TranscriptionUnavailable, message));
    }
    let reasons = [&body["error"]["message"], &body["detail"]];
    let reason = reasons.into_iter().find_map(Value::as_str);
    let reason = cut::raw_start(reason.unwrap_or_default(), 300);
    let message = format!("The transcription service answered {status}. {reason}");
    Err(failed(message.trim_end()))
}

fn failed(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::Internal, message)
}

fn no_answer(error: reqwest::Error) -> CoreError {
    if error.is_timeout() {
        let seconds = TIME.as_secs();
        let message = format!("The transcription service did not answer within {seconds} seconds.");
        let error = CoreError::new(ErrorCode::Timeout, message);
        return error.with(|data| data.timeout_ms = Some(TIME.as_millis() as u64));
    }
    failed(format!(
        "The transcription service cannot be reached: {error}."
    ))
}

pub(crate) fn resolve_transcription_auth() -> Result<Access> {
    if let Some(key) = read_non_empty_env("OPENAI_API_KEY") {
        return Ok(public_api(key));
    }
    // What the person set for the bridge, or signed in to with a shipped app.
    let set = read_non_empty_env("BRIDGE_CHATGPT_ACCESS_TOKEN");
    if let Some(token) = set.or_else(|| home_dir().ok().and_then(|home| kept_token(&home))) {
        return Ok(chatgpt(token));
    }
    let access = codex_login().and_then(|login| access_of(&login));
    access.ok_or_else(|| {
        let message = "Voice transcription is not set up on this computer.";
        CoreError::new(ErrorCode::TranscriptionUnavailable, message)
    })
}

fn public_api(key: String) -> Access {
    let url = "https://api.openai.com/v1/audio/transcriptions";
    (url.to_string(), key, true)
}

fn chatgpt(token: String) -> Access {
    let url = "https://chatgpt.com/backend-api/transcribe";
    (url.to_string(), token, false)
}

/// Bridges before version 6 kept the token of a shipped app that signed in to ChatGPT.
fn kept_token(home: &Path) -> Option<String> {
    let file = fs::read(home.join(".clawdex/chatgpt-auth.json")).ok()?;
    let kept: Value = serde_json::from_slice(&file).ok()?;
    kept["access_token"].as_str().map(str::to_string)
}

/// What Codex keeps about its sign-in.
fn codex_login() -> Option<Value> {
    let set = read_non_empty_env("CODEX_HOME").map(PathBuf::from);
    let home = home_dir().ok().map(|home| home.join(".codex"));
    let mut files = set.into_iter().chain(home);
    let login = files.find_map(|folder| fs::read(folder.join("auth.json")).ok())?;
    serde_json::from_slice(&login).ok()
}

fn access_of(login: &Value) -> Option<Access> {
    let text = |value: &Value| {
        let text = value.as_str().map(str::trim);
        text.filter(|text| !text.is_empty()).map(str::to_string)
    };
    if let Some(key) = text(&login["OPENAI_API_KEY"]) {
        return Some(public_api(key));
    }
    let token = text(&login["tokens"]["access_token"]);
    token
        .filter(|_| login["auth_mode"] == "chatgpt")
        .map(chatgpt)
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

/// The service goes by the end of the name.
pub(crate) fn normalize_transcription_file_name(raw_name: Option<&str>, mime_type: &str) -> String {
    safe_name(raw_name.unwrap_or("audio"), mime_type)
}

#[cfg(test)]
mod tests;
