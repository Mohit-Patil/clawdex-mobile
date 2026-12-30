use super::*;
use crate::services::testing::{Folder, Server};
use axum::{
    http::{HeaderMap, StatusCode, Uri},
    Json, Router,
};
use tokio::time::Instant;

fn service(server: &Server, path: &str) -> Access {
    (server.url(path), "secret".to_string(), true)
}

#[tokio::test]
async fn a_recording_is_sent_as_the_service_wants_it() {
    // It hears what it was sent.
    let echo = |headers: HeaderMap, form: String| async move {
        let token = headers["Authorization"].to_str().unwrap();
        Json(json!({ "text": format!("{token}\n{form}") }))
    };
    let server = Server::start(Router::new().fallback(echo)).await;
    let (url, token, _) = service(&server, "/");
    let ask = |is_public_api, name, mime, prompt| {
        let access = (url.clone(), token.clone(), is_public_api);
        ask(access, b"sound".to_vec(), name, mime, prompt)
    };

    let sent = ask(true, None, Some("audio/x-m4a"), Some(" Clawdex \n")).await;
    let sent = sent.unwrap();
    for part in [
        "Bearer secret",
        "name=\"file\"; filename=\"audio.m4a\"\r\nContent-Type: audio/m4a\r\n\r\nsound\r\n",
        "name=\"model\"\r\n\r\ngpt-4o-transcribe\r\n",
        "name=\"prompt\"\r\n\r\nClawdex\r\n",
    ] {
        assert!(sent.contains(part), "{part} is not in {sent}");
    }

    let sent = ask(
        false,
        Some("../memo.webm"),
        Some("audio/webm;codecs=opus"),
        Some(" "),
    )
    .await;
    let sent = sent.unwrap();
    let file = "filename=\"memo.webm\"\r\nContent-Type: audio/webm\r\n";
    assert!(sent.contains(file), "{sent}");
    assert!(!sent.contains("name=\"model\""), "{sent}");
    assert!(!sent.contains("name=\"prompt\""), "{sent}");
}

#[tokio::test]
async fn the_service_answers_with_words_or_a_reason() {
    let answer = |uri: Uri| async move {
        let (status, body) = match uri.path() {
            "/words" => (200, r#"{"text": "Run the tests.", "usage": {}}"#),
            "/silence" => (200, r#"{"text": ""}"#),
            "/nothing" => (200, "{}"),
            "/expired" => (401, r#"{"error": {"message": "Incorrect key: sec***"}}"#),
            "/country" => (403, "<html>"),
            "/short" => (400, r#"{"error": {"message": "The audio is too short."}}"#),
            "/format" => (415, r#"{"detail": "Unknown format."}"#),
            _ => (502, "<html>"),
        };
        (StatusCode::from_u16(status).unwrap(), body)
    };
    let server = Server::start(Router::new().fallback(answer)).await;
    let ask = |path| ask(service(&server, path), b"sound".to_vec(), None, None, None);
    assert_eq!(ask("/words").await.unwrap(), "Run the tests.");
    assert_eq!(ask("/silence").await.unwrap(), "");

    let refused = "does not accept the sign-in of this computer.";
    for (path, code, message) in [
        ("/nothing", ErrorCode::Internal, "sent no text."),
        ("/expired", ErrorCode::TranscriptionUnavailable, refused),
        ("/country", ErrorCode::TranscriptionUnavailable, refused),
        (
            "/short",
            ErrorCode::Internal,
            "answered 400 Bad Request. The audio is too short.",
        ),
        (
            "/format",
            ErrorCode::Internal,
            "answered 415 Unsupported Media Type. Unknown format.",
        ),
        ("/down", ErrorCode::Internal, "answered 502 Bad Gateway."),
    ] {
        let error = ask(path).await.unwrap_err();
        assert_eq!(error.code(), code, "{path}");
        let message = format!("The transcription service {message}");
        assert_eq!(error.message, message);
    }
}

#[tokio::test(start_paused = true)]
async fn a_service_that_does_not_answer_is_given_up() {
    let silent = || std::future::pending::<()>();
    let server = Server::start(Router::new().fallback(silent)).await;
    let started = Instant::now();
    let error = ask(service(&server, "/"), b"sound".to_vec(), None, None, None).await;
    let error = error.unwrap_err();
    assert_eq!(error.code(), ErrorCode::Timeout);
    assert_eq!(error.data.timeout_ms, Some(120_000));
    assert_eq!(started.elapsed().as_secs(), 120);
}

#[tokio::test]
async fn a_service_that_cannot_be_reached_is_an_error() {
    // Nobody listens there. A port that is only reserved would not do: macOS lets the caller wait.
    let url = "http://127.0.0.1:1".to_string();
    let access = (url, "secret".to_string(), true);
    let error = ask(access, b"sound".to_vec(), None, None, None).await;
    let error = error.unwrap_err();
    assert_eq!(error.code(), ErrorCode::Internal);
    let start = "The transcription service cannot be reached: ";
    assert!(error.message.starts_with(start), "{}", error.message);
}

#[tokio::test]
async fn a_recording_that_is_too_large_is_not_sent() {
    let audio = vec![0; DEFAULT_MAX_VOICE_TRANSCRIPTION_BYTES + 1];
    let error = transcribe(audio, None, None, None).await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::TooLarge);
    assert_eq!(error.data.limit, Some(104_857_600));
}

#[test]
fn a_sign_in_of_codex_can_be_a_key_or_an_account() {
    let access = |login: Value| access_of(&login).map(|(url, token, _)| (url, token));
    let token = json!({"access_token": " token ", "refresh_token": "other"});
    let api = "https://api.openai.com/v1/audio/transcriptions";
    let account = "https://chatgpt.com/backend-api/transcribe";
    for (login, expected) in [
        (
            json!({"OPENAI_API_KEY": "key", "tokens": token}),
            Some((api, "key")),
        ),
        (
            json!({"OPENAI_API_KEY": null, "auth_mode": "chatgpt", "tokens": token}),
            Some((account, "token")),
        ),
        (
            json!({"OPENAI_API_KEY": " ", "auth_mode": "apikey", "tokens": token}),
            None,
        ),
        (json!({"auth_mode": "chatgpt", "tokens": null}), None),
        (json!("broken"), None),
    ] {
        let expected = expected.map(|(url, token)| (url.to_string(), token.to_string()));
        assert_eq!(access(login.clone()), expected, "{login}");
    }
}

#[test]
fn the_token_that_an_older_bridge_kept_is_used() {
    let home = Folder::new();
    assert_eq!(kept_token(&home.at("")), None);
    let kept = json!({ "access_token": "token", "account_id": "account", "plan_type": null });
    home.write(".clawdex/chatgpt-auth.json", kept.to_string());
    assert_eq!(kept_token(&home.at("")).as_deref(), Some("token"));
}

#[test]
fn transcription_mime_normalization_accepts_known_values_and_falls_back() {
    assert_eq!(
        normalize_transcription_mime_type(Some(" audio/MP4 ")),
        "audio/mp4".to_string()
    );
    assert_eq!(
        normalize_transcription_mime_type(Some("audio/webm;codecs=opus")),
        "audio/webm".to_string()
    );
    assert_eq!(
        normalize_transcription_mime_type(Some("audio/mpga")),
        "audio/mpeg".to_string()
    );
    assert_eq!(
        normalize_transcription_mime_type(Some("application/octet-stream")),
        "audio/wav".to_string()
    );
    assert_eq!(
        normalize_transcription_mime_type(None),
        "audio/wav".to_string()
    );
}

#[test]
fn transcription_file_name_normalization_sanitizes_and_sets_extension() {
    assert_eq!(
        normalize_transcription_file_name(Some("../voice note"), "audio/mp4"),
        "voice_note.m4a".to_string()
    );
    assert_eq!(
        normalize_transcription_file_name(None, "audio/wav"),
        "audio.wav".to_string()
    );
    assert_eq!(
        normalize_transcription_file_name(Some("meeting"), "audio/webm"),
        "meeting.webm".to_string()
    );
}
