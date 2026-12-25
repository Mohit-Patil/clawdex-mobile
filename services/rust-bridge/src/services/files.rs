//! The files of the computer over HTTP (docs/bridge-protocol.md, section 12.2), and the pictures
//! that shipped apps ask for.

use super::{
    blocking,
    content::Content,
    http::{invalid, percent_decode},
};
use crate::{
    core::{
        error::{CoreError, Result},
        model::ErrorCode,
    },
    paths::{path_to_string, PathRules, Purpose},
    state_dir::{home_dir, StateDir},
};
use axum::{
    body::{Body, Bytes},
    extract::Request,
    http::{header, HeaderMap, HeaderName, Method, StatusCode},
    response::{AppendHeaders, IntoResponse, Response},
    Json,
};
use chrono::DateTime;
use futures_util::stream;
use serde_json::json;
use std::{
    env, fs,
    io::{self, Seek, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use tokio::io::AsyncReadExt;

/// `limits.fileBytes`.
pub const FILE_BYTES: u64 = 64 * 1024 * 1024;

const CHUNK_BYTES: u64 = 64 * 1024;

const BINARY: HeaderName = HeaderName::from_static("x-clawdex-binary");
const WIDTH: HeaderName = HeaderName::from_static("x-image-width");
const HEIGHT: HeaderName = HeaderName::from_static("x-image-height");

/// What `PathRules` keep from every app: the tokens and the files of the bridge that works in the
/// folder `root` and has its own files in `state`.
pub fn private_paths(root: &Path, state: &StateDir) -> Vec<PathBuf> {
    let home = home_dir().map(|home| home.join(".clawdex"));
    // The launcher reads its settings, the token among them, in the folder that it names here.
    let workspace = env::var_os("CLAWDEX_WORKSPACE_ROOT").map(PathBuf::from);
    let settings = workspace.into_iter().chain([root.to_path_buf()]);
    let settings = settings.map(|folder| folder.join(".env.secure"));
    let own = home.into_iter().chain([state.path("")]);
    own.chain(settings).collect()
}

/// `GET` and `HEAD /v2/files`. The caller has checked the token. `in_session` says whether a path
/// lies in the folder of a session that the bridge knows.
pub async fn serve(
    rules: &PathRules,
    in_session: impl Fn(&Path) -> bool + Send + 'static,
    request: Request,
) -> Response {
    let (request, _) = request.into_parts();
    let rules = rules.clone();
    let query = request.uri.query().unwrap_or_default().to_string();
    let found = blocking(move || {
        let path = path_param(&query)?;
        Found::open(&check_file(&rules, &path, Purpose::ReadFile, &in_session)?)
    });
    match found.await {
        Ok(found) => found.answer(&request.method, &request.headers),
        Err(error) => error.into_response(),
    }
}

fn path_param(query: &str) -> Result<PathBuf> {
    let path = query
        .split('&')
        .find_map(|param| param.strip_prefix("path="));
    let path = percent_decode(path.unwrap_or_default().as_bytes());
    let path = String::from_utf8(path).ok().map(PathBuf::from);
    path.filter(|path| path.is_absolute())
        .ok_or_else(|| invalid("path", "path must be an absolute path."))
}

/// As `PathRules::check`, but a folder where a file is wanted is named as such.
fn check_file(
    rules: &PathRules,
    path: &Path,
    purpose: Purpose,
    in_session: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf> {
    rules.check(path, purpose, in_session).map_err(|error| {
        let is_folder = error.code() == ErrorCode::PathNotFound
            && rules.check(path, Purpose::List, in_session).is_ok();
        if is_folder {
            invalid("path", format!("{} is a folder.", path.display()))
        } else {
            error
        }
    })
}

/// An open file. Everything in the answer is about these bytes, whatever its path leads to later.
struct Found {
    file: fs::File,
    bytes: u64,
    /// In nanoseconds since 1970.
    changed: u128,
    content: Content,
}

impl Found {
    fn open(path: &Path) -> Result<Self> {
        let read = || {
            let mut file = fs::File::open(path)?;
            let facts = file.metadata()?;
            let changed = facts.modified()?.duration_since(UNIX_EPOCH);
            Ok(Self {
                bytes: facts.len(),
                changed: changed.map_or(0, |time| time.as_nanos()),
                content: Content::of(&mut file)?,
                file,
            })
        };
        let found = read().map_err(|error: io::Error| {
            let shown = path_to_string(path);
            let message = format!("The file {shown} cannot be read: {error}.");
            CoreError::new(ErrorCode::PathNotFound, message).with(|data| data.path = Some(shown))
        })?;
        if found.bytes > FILE_BYTES {
            let message = format!("The file is larger than {} MiB.", FILE_BYTES >> 20);
            let error = CoreError::new(ErrorCode::TooLarge, message);
            return Err(error.with(|data| data.limit = Some(FILE_BYTES)));
        }
        Ok(found)
    }

    fn answer(self, method: &Method, asked: &HeaderMap) -> Response {
        let bytes = self.bytes;
        let etag = format!("\"{bytes:x}-{:x}\"", self.changed);
        let mut headers = vec![
            (header::ETAG, etag.clone()),
            (header::ACCEPT_RANGES, "bytes".to_string()),
            (
                header::CACHE_CONTROL,
                "private, max-age=0, must-revalidate".to_string(),
            ),
        ];
        let seconds = (self.changed / 1_000_000_000) as i64;
        if let Some(changed) = DateTime::from_timestamp(seconds, 0) {
            let changed = changed.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
            headers.push((header::LAST_MODIFIED, changed));
        }
        if has_current_copy(asked, &etag) {
            return (StatusCode::NOT_MODIFIED, AppendHeaders(headers)).into_response();
        }

        let mime = match self.content.mime {
            Some("text/plain") => "text/plain; charset=utf-8",
            Some(mime) => mime,
            None => "application/octet-stream",
        };
        headers.push((header::CONTENT_TYPE, mime.to_string()));
        headers.push((header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()));
        headers.push((BINARY, u8::from(self.content.binary).to_string()));
        if let Some((width, height)) = self.content.size {
            headers.push((WIDTH, width.to_string()));
            headers.push((HEIGHT, height.to_string()));
        }

        if method == Method::HEAD {
            headers.push((header::CONTENT_LENGTH, bytes.to_string()));
            return AppendHeaders(headers).into_response();
        }
        match wanted_part(asked, &etag, bytes) {
            Ok(None) => {
                headers.push((header::CONTENT_LENGTH, bytes.to_string()));
                (AppendHeaders(headers), send(self.file, 0..bytes)).into_response()
            }
            Ok(Some(part)) => {
                let (first, last) = (part.start, part.end - 1);
                headers.push((header::CONTENT_LENGTH, (part.end - part.start).to_string()));
                headers.push((
                    header::CONTENT_RANGE,
                    format!("bytes {first}-{last}/{bytes}"),
                ));
                let status = StatusCode::PARTIAL_CONTENT;
                (status, AppendHeaders(headers), send(self.file, part)).into_response()
            }
            Err(error) => {
                let size = [(header::CONTENT_RANGE, format!("bytes */{bytes}"))];
                (size, error).into_response()
            }
        }
    }
}

fn has_current_copy(asked: &HeaderMap, etag: &str) -> bool {
    let known = asked.get_all(header::IF_NONE_MATCH).iter();
    known
        .filter_map(|tags| tags.to_str().ok())
        .flat_map(|tags| tags.split(','))
        .map(|tag| tag.trim().trim_start_matches("W/"))
        .any(|tag| tag == etag || tag == "*")
}

/// The one range of bytes that the client asks for, or `None` for the whole file. That is also
/// the answer to a range that nobody can read, and to several at once.
fn wanted_part(asked: &HeaderMap, etag: &str, bytes: u64) -> Result<Option<Range<u64>>> {
    let text = |name| asked.get(name).and_then(|value| value.to_str().ok());
    // The client wants to add to a part that it has, but the file is not the same any more.
    if text(header::IF_RANGE).is_some_and(|known| known != etag) {
        return Ok(None);
    }
    let range = text(header::RANGE).and_then(|range| range.strip_prefix("bytes="));
    let Some((first, last)) = range.and_then(|range| range.split_once('-')) else {
        return Ok(None);
    };
    let part = match (first.parse::<u64>(), last.parse::<u64>()) {
        (Ok(first), Ok(last)) if first <= last => first..last.saturating_add(1).min(bytes),
        (Ok(first), Err(_)) if last.is_empty() => first..bytes,
        (Err(_), Ok(count)) if first.is_empty() => bytes.saturating_sub(count)..bytes,
        _ => return Ok(None),
    };
    if bytes == 0 {
        // Every range is outside of an empty file, but "the first 256 KiB" of it is no mistake.
        return Ok(None);
    }
    if part.is_empty() {
        return Err(invalid(
            "Range",
            format!("The file has only {bytes} bytes."),
        ));
    }
    Ok(Some(part))
}

/// Reads as fast as the client takes it. When the file gets shorter meanwhile the transfer breaks
/// off, and the client sees it by the length that it was told.
fn send(mut file: fs::File, part: Range<u64>) -> Body {
    if let Err(error) = file.seek(SeekFrom::Start(part.start)) {
        return Body::from_stream(stream::iter([Err::<Bytes, _>(error)]));
    }
    let start = (tokio::fs::File::from_std(file), part.end - part.start);
    Body::from_stream(stream::try_unfold(start, |(mut file, left)| async move {
        if left == 0 {
            return Ok(None);
        }
        let mut chunk = vec![0; left.min(CHUNK_BYTES) as usize];
        let count = file.read(&mut chunk).await?;
        if count == 0 {
            return Err(io::Error::other("the file became shorter"));
        }
        chunk.truncate(count);
        Ok(Some((Bytes::from(chunk), (file, left - count as u64))))
    }))
}

/// `GET /local-image`, for shipped apps and in the words that they know. The rest is as for
/// `serve`.
pub(crate) async fn local_image(
    rules: &PathRules,
    in_session: impl Fn(&Path) -> bool + Send + 'static,
    path: &str,
) -> Response {
    let path = PathBuf::from(path.trim());
    let invalid_path = |message| refused(StatusCode::BAD_REQUEST, "invalid_path", message);
    if path.as_os_str().is_empty() {
        return invalid_path("Image path is required");
    }
    if !path.is_absolute() {
        return invalid_path("Image path must be absolute");
    }
    let rules = rules.clone();
    let answer = blocking(move || {
        let path = check_file(&rules, &path, Purpose::Image, &in_session)?;
        let Some(mime) = image_type(&path) else {
            return Ok(refused(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                "Only image files can be served through /local-image",
            ));
        };
        let opened = fs::File::open(&path).and_then(|file| Ok((file.metadata()?.len(), file)));
        Ok(match opened {
            Ok((bytes, file)) => {
                let headers = [
                    (header::CONTENT_TYPE, mime.to_string()),
                    (header::CONTENT_LENGTH, bytes.to_string()),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                ];
                (headers, send(file, 0..bytes)).into_response()
            }
            Err(error) => refused(
                StatusCode::INTERNAL_SERVER_ERROR,
                "read_failed",
                &format!("Failed to read image file: {error}"),
            ),
        })
    });
    answer.await.unwrap_or_else(|error| match error.code() {
        ErrorCode::InvalidParams => invalid_path("Image path must reference a file"),
        ErrorCode::PathNotFound => {
            refused(StatusCode::NOT_FOUND, "not_found", "Image file not found")
        }
        ErrorCode::PathOutsideRoot => {
            refused(StatusCode::FORBIDDEN, "path_outside_root", &error.message)
        }
        _ => refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            &error.message,
        ),
    })
}

fn refused(status: StatusCode, error: &str, message: &str) -> Response {
    (status, Json(json!({ "error": error, "message": message }))).into_response()
}

/// By the end of the name. For shipped apps.
pub(crate) fn image_type(path: &Path) -> Option<&'static str> {
    let end = path.extension()?.to_str()?.trim().to_ascii_lowercase();
    match end.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "heic" => Some("image/heic"),
        "heif" => Some("image/heif"),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
