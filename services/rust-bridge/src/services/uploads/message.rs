//! What a person sends along with a message (docs/bridge-protocol.md, section 5).

use super::{blocking, invalid, Uploads};
use crate::{
    core::{
        error::{CoreError, Result},
        model::{ContentBlock, ErrorCode, ShownBlock, UploadKind},
    },
    paths::{PathRules, Purpose},
    services::content::Content,
};
use std::{fs::File, path::Path};

/// The content of a message for the core: paths are checked, uploads are found and pictures are
/// measured. A path stays as the app wrote it; a relative one starts at `cwd`, the folder of the
/// session. `in_session` as for `PathRules::check`.
pub async fn shown(
    content: Vec<ContentBlock>,
    cwd: &Path,
    uploads: &Uploads,
    rules: &PathRules,
    in_session: impl Fn(&Path) -> bool + Clone + Send + 'static,
) -> Result<Vec<ShownBlock>> {
    let mut shown = Vec::with_capacity(content.len());
    for block in content {
        shown.push(match block {
            ContentBlock::Text { text } => ShownBlock::Text {
                text,
                truncated: None,
            },
            ContentBlock::File { path, name } => {
                let name = name.filter(|name| !name.is_empty());
                let (wanted, rules, in_session) =
                    (cwd.join(&path), rules.clone(), in_session.clone());
                blocking(move || rules.check(&wanted, Purpose::Attach, &in_session)).await?;
                let name = name.unwrap_or_else(|| name_of(&path));
                ShownBlock::File { path, name }
            }
            ContentBlock::Image { path } => {
                let (wanted, rules, in_session) =
                    (cwd.join(&path), rules.clone(), in_session.clone());
                blocking(move || picture(path, &wanted, &rules, &in_session)).await?
            }
            ContentBlock::Upload { upload_id } => {
                let upload = uploads.get(&upload_id).await?;
                match upload.kind {
                    UploadKind::Image => ShownBlock::Image {
                        path: upload.path,
                        name: upload.name,
                        mime: upload.mime,
                        bytes: upload.bytes,
                        width: upload.width,
                        height: upload.height,
                    },
                    _ => ShownBlock::File {
                        path: upload.path,
                        name: upload.name,
                    },
                }
            }
        });
    }
    Ok(shown)
}

fn name_of(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or_else(
        || path.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn picture(
    path: String,
    wanted: &Path,
    rules: &PathRules,
    in_session: &dyn Fn(&Path) -> bool,
) -> Result<ShownBlock> {
    let real = rules.check(wanted, Purpose::Image, in_session)?;
    let read = || {
        let mut file = File::open(&real)?;
        let bytes = file.metadata()?.len();
        Ok((bytes, Content::of(&mut file)?))
    };
    let (bytes, content) = read().map_err(|error: std::io::Error| {
        let message = format!("The computer cannot read {path}: {error}.");
        CoreError::new(ErrorCode::PathNotFound, message).with(|data| data.path = Some(path.clone()))
    })?;
    let mime = content.mime.filter(|mime| mime.starts_with("image/"));
    let Some(mime) = mime else {
        let message = format!("{path} is not a picture that an agent can look at.");
        return Err(invalid("content", message));
    };
    let (width, height) = content.size.unzip();
    Ok(ShownBlock::Image {
        name: name_of(&path),
        path,
        mime: mime.to_string(),
        bytes,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{services::testing::Folder, state_dir::StateDir};
    use serde_json::{from_value, json, Value};
    use std::fs;

    /// The header of a PNG of 3 x 2.
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x03\0\0\0\x02\x08\x02\0\0\0";

    #[tokio::test]
    async fn a_message_keeps_its_paths_and_reaches_only_what_an_app_may_see() {
        let folder = Folder::new();
        let root = folder.at("root");
        fs::create_dir_all(root.join("app")).unwrap();
        fs::write(root.join("app/notes.md"), "notes").unwrap();
        fs::write(root.join("app/shot.png"), PNG).unwrap();
        fs::write(folder.at("secret"), "secret").unwrap();
        let state = StateDir::at(folder.at("state")).unwrap();
        let uploads = Uploads::new(&root, state);
        let rules = PathRules::new(&root, false, &crate::services::uploads::folder(&root), []);
        let upload = uploads.store_base64("aGVsbG8=", Some("a.txt"), None);
        let upload = upload.await.unwrap();
        let send = |content: Value| {
            let content = from_value(content).unwrap();
            let cwd = root.join("app");
            let (uploads, rules) = (uploads.clone(), rules.clone());
            async move { shown(content, &cwd, &uploads, &rules, |_| false).await }
        };

        let sent = send(json!([
            { "type": "text", "text": "Look" },
            { "type": "file", "path": "notes.md" },
            { "type": "image", "path": "./shot.png" },
            { "type": "upload", "uploadId": upload.upload_id },
        ]));
        let expected = json!([
            { "type": "text", "text": "Look" },
            { "type": "file", "path": "notes.md", "name": "notes.md" },
            {
                "type": "image", "path": "./shot.png", "name": "shot.png", "mime": "image/png",
                "bytes": PNG.len(), "width": 3, "height": 2,
            },
            { "type": "file", "path": upload.path, "name": "a.txt" },
        ]);
        assert_eq!(json!(sent.await.unwrap()), expected);

        for (block, code) in [
            (
                json!({ "type": "file", "path": folder.at("secret") }),
                ErrorCode::PathOutsideRoot,
            ),
            (
                json!({ "type": "image", "path": "notes.md" }),
                ErrorCode::InvalidParams,
            ),
            (
                json!({ "type": "upload", "uploadId": "u_none" }),
                ErrorCode::UploadNotFound,
            ),
        ] {
            let error = send(json!([block])).await.unwrap_err();
            assert_eq!(error.code(), code, "{block}");
        }
    }
}
