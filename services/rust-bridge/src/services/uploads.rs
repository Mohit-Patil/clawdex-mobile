//! Files that apps attach (docs/bridge-protocol.md, section 12.1).

use super::{
    blocking,
    content::Content,
    http::{invalid, percent_decode},
    random,
};
use crate::{
    core::{
        error::{CoreError, Result},
        model::{ErrorCode, Ms, Upload, UploadKind},
    },
    json_util::cut_utf8,
    state_dir::{StateDir, StateFile},
};
use axum::{
    body::{BodyDataStream, Bytes},
    extract::Request,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose, Engine as _};
use chrono::{NaiveDate, Utc};
use futures_util::{stream, Stream, StreamExt};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt::Display,
    fs, io,
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};
use tokio::{
    io::AsyncWriteExt,
    sync::Mutex,
    time::{sleep, timeout},
};

mod message;
pub use message::shown;

/// `limits.uploadBytes`.
pub const UPLOAD_BYTES: u64 = 25 * 1024 * 1024;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// A client that sends nothing for so long is gone.
const SILENCE: Duration = Duration::from_secs(30);

/// For so long the rest of a body is read that got its answer before the end.
const READ_ON: Duration = Duration::from_secs(120);

const NAME_BYTES: usize = 96;

/// The uploads of one bridge.
#[derive(Clone)]
pub struct Uploads {
    folder: PathBuf,
    state: StateDir,
    index: Arc<Mutex<Index>>,
}

/// `uploads.json`.
#[derive(Default, Serialize, Deserialize)]
struct Index {
    uploads: BTreeMap<String, Stored>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    path: String,
    name: String,
    mime: String,
    bytes: u64,
    kind: UploadKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    height: Option<u64>,
    created_at: Ms,
}

impl Stored {
    fn upload(&self, upload_id: &str, duplicate: bool) -> Upload {
        Upload {
            upload_id: upload_id.to_string(),
            path: self.path.clone(),
            name: self.name.clone(),
            mime: self.mime.clone(),
            bytes: self.bytes,
            kind: self.kind,
            width: self.width,
            height: self.height,
            duplicate,
        }
    }
}

/// A file that is still arriving. It goes away unless `Uploads::keep` has given it its name.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        // The sweep takes what cannot be removed here.
        let _ = fs::remove_file(&self.0);
    }
}

/// Where the uploads of a bridge lie that works in the folder `root`. It has a folder for each
/// month, like `2026-12`. What lies in there is deleted after 30 days.
pub fn folder(root: &Path) -> PathBuf {
    root.join(".clawdex-mobile-attachments")
}

impl Uploads {
    pub fn new(root: &Path, state: StateDir) -> Self {
        let mut index: Index = state.read(StateFile::Uploads);
        for stored in index.uploads.values_mut() {
            // A newer bridge used a word that this one could not write again.
            if stored.kind == UploadKind::Unlisted {
                stored.kind = UploadKind::File;
            }
        }
        Self {
            folder: folder(root),
            state,
            index: Arc::new(Mutex::new(index)),
        }
    }

    /// The upload, as long as its file is there.
    pub async fn get(&self, upload_id: &str) -> Result<Upload> {
        let stored = self.index.lock().await.uploads.get(upload_id).cloned();
        if let Some(stored) = stored {
            if tokio::fs::metadata(&stored.path).await.is_ok() {
                return Ok(stored.upload(upload_id, false));
            }
        }
        let message = "That attachment is no longer on the bridge. Attach it again.";
        let error = CoreError::new(ErrorCode::UploadNotFound, message);
        Err(error.with(|data| data.upload_id = Some(upload_id.to_string())))
    }

    /// Keeps a file for 30 days. The first one with an id stays: a repeat returns it, marked as a
    /// duplicate, and its own bytes are dropped.
    pub async fn store<E: Display>(
        &self,
        upload_id: &str,
        name: Option<&str>,
        mime: &str,
        body: impl Stream<Item = std::result::Result<Bytes, E>>,
    ) -> Result<Upload> {
        let uploads = self.clone();
        let (part, file) = blocking(move || uploads.start().map_err(not_stored)).await?;
        let bytes = receive(file, body).await?;

        let uploads = self.clone();
        let upload_id = upload_id.to_string();
        let name = name.unwrap_or_default().to_string();
        let mime = mime.to_string();
        let keep = move || uploads.keep(&upload_id, &name, mime, bytes, &part);
        blocking(move || keep().map_err(not_stored)).await
    }

    /// A new file in the folder of this month.
    fn start(&self) -> io::Result<(Part, fs::File)> {
        // The sweep deletes empty folders.
        let _no_sweep = self.index.blocking_lock();
        let month = self.folder.join(Utc::now().format("%Y-%m").to_string());
        fs::create_dir_all(&month)?;
        // The folder often lies in a repository, where "add all" would publish what is in it.
        let ignored = self.folder.join(".gitignore");
        // It is empty when the disk was full or the computer stopped while it was written.
        if fs::metadata(&ignored).map_or(true, |file| file.len() == 0) {
            fs::write(&ignored, "*\n")?;
        }
        let part = Part(month.join(format!("{}.part", random_name()?)));
        let file = fs::File::create_new(&part.0)?;
        Ok((part, file))
    }

    fn keep(
        &self,
        upload_id: &str,
        name: &str,
        mime: String,
        bytes: u64,
        part: &Part,
    ) -> io::Result<Upload> {
        let content = Content::of(&mut fs::File::open(&part.0)?)?;
        // The providers of models refuse a picture that is not of the type they are told.
        let picture = content.mime.filter(|mime| mime.starts_with("image/"));
        let mime = picture.map_or(mime, str::to_string);
        let kind = if picture.is_some() {
            UploadKind::Image
        } else if mime.starts_with("audio/") {
            UploadKind::Audio
        } else {
            UploadKind::File
        };
        let name = safe_name(name, &mime);
        let path = part.0.with_file_name(format!("{upload_id}-{name}"));

        let mut index = self.index.blocking_lock();
        if let Some(stored) = index.uploads.get(upload_id) {
            if Path::new(&stored.path).exists() {
                return Ok(stored.upload(upload_id, true));
            }
        }
        let stored = Stored {
            path: path.to_string_lossy().into_owned(),
            name,
            mime,
            bytes,
            kind,
            width: content.size.map(|(width, _)| width),
            height: content.size.map(|(_, height)| height),
            created_at: Utc::now().timestamp_millis(),
        };
        let upload = stored.upload(upload_id, false);
        index.uploads.insert(upload_id.to_string(), stored);
        self.state.write(StateFile::Uploads, &*index)?;
        fs::rename(&part.0, &path)?;
        Ok(upload)
    }

    /// Keeps a file that came inside a call. Such a call has no id that a repeat could name.
    pub async fn store_base64(
        &self,
        data: &str,
        name: Option<&str>,
        mime: Option<&str>,
    ) -> Result<Upload> {
        let bytes = Bytes::from(decode_base64(data)?);
        let upload_id = format!("u_{}", random_name().map_err(not_stored)?);
        let mime = mime.and_then(media_type);
        let mime = mime.as_deref().unwrap_or("application/octet-stream");
        let body = stream::iter([Ok::<_, io::Error>(bytes)]);
        self.store(&upload_id, name, mime, body).await
    }

    /// Runs as long as the bridge.
    pub async fn sweep_daily(self) {
        loop {
            self.sweep(Utc::now().timestamp_millis()).await;
            sleep(DAY).await;
        }
    }

    /// Deletes what is older than 30 days at the time `now`. In the folders of the months that is
    /// also what is in no index: images that agents sent, and what a bridge has left that ended
    /// while a file arrived.
    async fn sweep(&self, now: Ms) {
        let uploads = self.clone();
        let sweep = move || {
            let oldest = now - KEEP.as_millis() as Ms;
            let mut index = uploads.index.blocking_lock();
            let all = index.uploads.len();
            index.uploads.retain(|_, stored| {
                stored.created_at >= oldest || !delete(Path::new(&stored.path))
            });
            if index.uploads.len() < all {
                if let Err(error) = uploads.state.write(StateFile::Uploads, &*index) {
                    eprintln!("cannot write the list of attachments: {error}");
                }
            }
            for month in months(&uploads.folder) {
                for file in entries(&month) {
                    if changed_at(&file).is_some_and(|changed| changed < oldest) {
                        delete(&file.path());
                    }
                }
                // Works for an empty folder only.
                let _ = fs::remove_dir(&month);
            }
            Ok(())
        };
        // What went wrong is in the log.
        let _ = blocking(sweep).await;
    }
}

/// The folders of the months. A link is none of them: what it leads to does not belong to the
/// bridge.
fn months(folder: &Path) -> Vec<PathBuf> {
    if !fs::symlink_metadata(folder).is_ok_and(|folder| folder.is_dir()) {
        return Vec::new();
    }
    let is_month = |entry: &fs::DirEntry| {
        let first_day = format!("{}-01", entry.file_name().to_string_lossy());
        entry.file_type().is_ok_and(|kind| kind.is_dir())
            && NaiveDate::parse_from_str(&first_day, "%Y-%m-%d").is_ok()
    };
    let months = entries(folder).filter(is_month);
    months.map(|month| month.path()).collect()
}

fn entries(folder: &Path) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(folder).into_iter().flatten().flatten()
}

fn changed_at(entry: &fs::DirEntry) -> Option<Ms> {
    let changed = entry.metadata().ok()?.modified().ok()?;
    let since = changed.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_millis() as Ms)
}

/// Says whether the file is gone in the end.
fn delete(path: &Path) -> bool {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            eprintln!("cannot delete {}: {error}", path.display());
            false
        }
        _ => true,
    }
}

/// Writes what arrives to the disk as it arrives. Returns how many bytes that were.
async fn receive<E: Display>(
    file: fs::File,
    body: impl Stream<Item = std::result::Result<Bytes, E>>,
) -> Result<u64> {
    let mut file = tokio::fs::File::from_std(file);
    let mut body = pin!(body);
    let mut bytes = 0;
    while let Some(chunk) = timeout(SILENCE, body.next()).await.map_err(|_| silent())? {
        let chunk = chunk.map_err(|error| {
            let message = format!("The attachment did not arrive completely: {error}.");
            CoreError::new(ErrorCode::InvalidParams, message)
        })?;
        bytes += chunk.len() as u64;
        if bytes > UPLOAD_BYTES {
            return Err(too_large());
        }
        file.write_all(&chunk).await.map_err(not_stored)?;
    }
    // The last write reports its error here.
    file.flush().await.map_err(not_stored)?;
    file.sync_all().await.map_err(not_stored)?;
    Ok(bytes)
}

fn silent() -> CoreError {
    let seconds = SILENCE.as_secs();
    let message = format!("The attachment stopped arriving for {seconds} seconds.");
    CoreError::new(ErrorCode::Timeout, message)
        .with(|data| data.timeout_ms = Some(SILENCE.as_millis() as u64))
}

fn too_large() -> CoreError {
    let message = format!("Attachments can be at most {} MiB.", UPLOAD_BYTES >> 20);
    CoreError::new(ErrorCode::TooLarge, message).with(|data| data.limit = Some(UPLOAD_BYTES))
}

fn not_stored(error: io::Error) -> CoreError {
    let message = format!("The attachment could not be stored on the computer: {error}.");
    CoreError::new(ErrorCode::Internal, message)
}

fn random_name() -> io::Result<String> {
    Ok(format!("{:032x}", u128::from_ne_bytes(random()?)))
}

/// A name without folders and without anything that a shell, a disk or a reader takes for
/// something else. The id in front of it keeps it from being a name that Windows reserves.
pub(crate) fn safe_name(name: &str, mime: &str) -> String {
    let parts = name.split(['/', '\\']);
    let last = parts.rev().find(|part| !part.trim().is_empty());
    // On a Mac an "ü" can be a "u" and a mark.
    let allowed = |char: char| {
        char.is_alphanumeric() || matches!(char, '.' | '-' | '_' | '\u{300}'..='\u{36f}')
    };
    let name: String = last
        .unwrap_or_default()
        .trim()
        .chars()
        .map(|char| if allowed(char) { char } else { '_' })
        .collect();
    let name = match name.trim_matches('.') {
        "" => "upload",
        name => name,
    };
    // Some agents go by the end of a name when they open a file.
    let (stem, end) = match name.rfind('.') {
        Some(dot) if name.len() - dot <= 16 => name.split_at(dot),
        _ => (name, extension(mime)),
    };
    format!("{}{end}", cut_utf8(stem, NAME_BYTES - end.len()))
}

fn extension(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/webp" => ".webp",
        "image/gif" => ".gif",
        "image/heic" => ".heic",
        "image/heif" => ".heif",
        "audio/wav" => ".wav",
        "audio/mp4" | "audio/m4a" => ".m4a",
        "audio/aac" => ".aac",
        "audio/mpeg" => ".mp3",
        "audio/webm" => ".webm",
        "audio/ogg" => ".ogg",
        "audio/flac" => ".flac",
        "text/plain" => ".txt",
        "application/json" => ".json",
        "application/pdf" => ".pdf",
        _ => "",
    }
}

/// `image/png` from `Image/PNG; name=x`.
fn media_type(text: &str) -> Option<String> {
    let mime = text.split(';').next()?.trim().to_ascii_lowercase();
    let (kind, format) = mime.split_once('/')?;
    let is_word = |word: &str| {
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&byte);
        !word.is_empty() && word.bytes().all(allowed)
    };
    (is_word(kind) && is_word(format) && mime.len() <= 100).then_some(mime)
}

/// The bytes of a base64 text. In a data URL that is the part after the comma.
pub(crate) fn decode_base64(text: &str) -> Result<Vec<u8>> {
    let data = text.split_once(',').map_or(text, |(_, data)| data).trim();
    if data.is_empty() {
        return Err(invalid("dataBase64", "dataBase64 must not be empty."));
    }
    let decoded = general_purpose::STANDARD.decode(data);
    decoded
        .or_else(|_| general_purpose::URL_SAFE.decode(data))
        .map_err(|_| invalid("dataBase64", "dataBase64 is not valid base64."))
}

/// `POST /v2/uploads`. The caller has checked the token.
pub async fn post(uploads: &Uploads, request: Request) -> Response {
    let (head, body) = request.into_parts();
    let mut body = body.into_data_stream();
    let answer = match accept(uploads, &head.headers, &mut body).await {
        Ok(upload) if upload.duplicate => Json(upload).into_response(),
        Ok(upload) => (StatusCode::CREATED, Json(upload)).into_response(),
        Err(error) => error.into_response(),
    };
    // An answer before the end of the body would be lost if the connection closed while the
    // client is still sending.
    tokio::spawn(async move {
        let rest = async { while let Some(Ok(_)) = body.next().await {} };
        let _ = timeout(READ_ON, rest).await;
    });
    answer
}

async fn accept(
    uploads: &Uploads,
    headers: &HeaderMap,
    body: &mut BodyDataStream,
) -> Result<Upload> {
    let header = |name: &str| headers.get(name).map(|value| value.as_bytes());
    let text = |name: &str| std::str::from_utf8(header(name)?).ok();
    let length = text("content-length")
        .filter(|_| header("transfer-encoding").is_none())
        .and_then(|length| length.parse::<u64>().ok())
        .ok_or_else(|| invalid("Content-Length", "Content-Length is required."))?;
    let upload_id = text("x-upload-id")
        .and_then(upload_id)
        .ok_or_else(|| invalid("X-Upload-Id", "X-Upload-Id must be a UUID."))?;
    let mime = text("content-type")
        .and_then(media_type)
        .ok_or_else(|| invalid("Content-Type", "Content-Type must be a media type."))?;
    if length > UPLOAD_BYTES {
        return Err(too_large());
    }
    if let Ok(upload) = uploads.get(&upload_id).await {
        return Ok(Upload {
            duplicate: true,
            ..upload
        });
    }
    let name = header("x-file-name").map(percent_decode);
    let name = name.as_deref().map(String::from_utf8_lossy);
    uploads
        .store(&upload_id, name.as_deref(), &mime, body)
        .await
}

/// The bridge's id of the upload that a client calls by this UUID.
fn upload_id(uuid: &str) -> Option<String> {
    let groups: Vec<_> = uuid.split('-').collect();
    let is_uuid = groups.iter().map(|group| group.len()).eq([8, 4, 4, 4, 12])
        && groups
            .concat()
            .bytes()
            .all(|digit| digit.is_ascii_hexdigit());
    is_uuid.then(|| format!("u_{}", uuid.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests;
