use super::*;
use crate::services::testing::{example, Folder, Server};
use axum::Router;
use reqwest::RequestBuilder;
use serde_json::{json, Value};
use tokio::{io::AsyncReadExt, sync::mpsc};

const DAY_MS: Ms = DAY.as_millis() as Ms;

/// A bridge that works in an empty folder and has its own files in another one.
struct Bridge {
    folder: Folder,
    state: Folder,
    uploads: Uploads,
}

impl Bridge {
    fn new() -> Self {
        Self::with_state(Folder::new())
    }

    fn with_state(state: Folder) -> Self {
        let folder = Folder::new();
        let uploads = Uploads::new(&folder.at(""), StateDir::at(state.at("")).unwrap());
        Self {
            folder,
            state,
            uploads,
        }
    }

    async fn store(&self, id: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<Upload> {
        let body = stream::iter([chunk(bytes)]);
        self.uploads.store(id, Some(name), mime, body).await
    }

    /// The files below the folder of the uploads.
    fn files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut folders = vec![self.uploads.folder.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if !path.ends_with(".gitignore") {
                    files.push(path);
                }
            }
        }
        files.sort();
        files
    }

    fn index(&self) -> Value {
        serde_json::from_slice(&fs::read(self.state.at("uploads.json")).unwrap()).unwrap()
    }
}

/// The folder of this month.
fn month(bridge: &Bridge) -> PathBuf {
    let month = Utc::now().format("%Y-%m").to_string();
    bridge.uploads.folder.join(month)
}

type Chunk = std::result::Result<Bytes, io::Error>;

fn chunk(bytes: &[u8]) -> Chunk {
    Ok(Bytes::copy_from_slice(bytes))
}

/// A body that arrives when the test sends it.
fn connection() -> (mpsc::Sender<Chunk>, impl Stream<Item = Chunk>) {
    let (sender, receiver) = mpsc::channel(1);
    let body = stream::unfold(receiver, |mut receiver| async {
        receiver.recv().await.map(|chunk| (chunk, receiver))
    });
    (sender, body)
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let head = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice();
    [head, &width.to_be_bytes(), &height.to_be_bytes()].concat()
}

#[tokio::test]
async fn an_upload_is_kept_across_a_restart() {
    let bridge = Bridge::new();
    let picture = png(4, 3);
    let upload = bridge.store("u_1", "shot.png", "image/png", &picture);
    let upload = upload.await.unwrap();
    let path = month(&bridge).join("u_1-shot.png");
    assert_eq!(fs::read(&path).unwrap(), picture);
    assert_eq!(bridge.files().len(), 1);

    let index = bridge.index();
    let created_at = &index["uploads"]["u_1"]["createdAt"];
    let age = Utc::now().timestamp_millis() - created_at.as_i64().unwrap();
    assert!((0..60_000).contains(&age), "{age}");
    let entry = json!({
        "path": path,
        "name": "shot.png",
        "mime": "image/png",
        "bytes": 24,
        "kind": "image",
        "width": 4,
        "height": 3,
        "createdAt": created_at,
    });
    assert_eq!(index, json!({"v": 1, "uploads": {"u_1": entry}}));

    let again = Bridge::with_state(bridge.state).uploads;
    assert_eq!(again.get("u_1").await.unwrap(), upload);
}

/// The word of the error for an upload that the bridge does not have.
async fn missing(bridge: &Bridge, id: &str) -> ErrorCode {
    bridge.uploads.get(id).await.unwrap_err().code()
}

#[tokio::test]
async fn an_upload_that_is_not_there_gets_the_error_that_the_protocol_shows() {
    let shown = &example("error.upload_not_found")["error"];
    let id = shown["data"]["uploadId"].as_str().unwrap();
    let error = Bridge::new().uploads.get(id).await.unwrap_err();
    assert_eq!(json!(error.message), shown["message"]);
    assert_eq!(json!(error.data), shown["data"]);
}

#[tokio::test]
async fn the_first_upload_with_an_id_stays() {
    let bridge = Bridge::new();
    let store = |name, bytes| bridge.store("u_1", name, "text/plain", bytes);
    let first = store("a.txt", b"first").await.unwrap();
    assert!(!first.duplicate);
    let duplicate = Upload {
        duplicate: true,
        ..first.clone()
    };
    assert_eq!(store("b.txt", b"other").await.unwrap(), duplicate);
    assert_eq!(bridge.files().len(), 1);
    assert_eq!(fs::read(&first.path).unwrap(), b"first");

    // The person deleted the file, and the app sends it again.
    fs::remove_file(&first.path).unwrap();
    assert_eq!(missing(&bridge, "u_1").await, ErrorCode::UploadNotFound);
    assert_eq!(store("a.txt", b"again").await.unwrap(), first);
    assert_eq!(fs::read(&first.path).unwrap(), b"again");
}

#[tokio::test]
async fn of_two_uploads_with_one_id_at_the_same_time_one_is_kept() {
    let bridge = Bridge::new();
    let store = |body| bridge.uploads.store("u_1", None, "text/plain", body);
    let (slow, slow_body) = connection();
    let (fast, fast_body) = connection();
    let fast_after_slow = async {
        slow.send(chunk(b"half of ")).await.unwrap();
        fast.send(chunk(b"the fast one")).await.unwrap();
        drop(fast);
        // The slow connection may be dead. The other upload does not wait for it.
        let kept = store(fast_body).await.unwrap();
        slow.send(chunk(b"the slow one")).await.unwrap();
        drop(slow);
        kept
    };
    let (slow_upload, fast_upload) = tokio::join!(store(slow_body), fast_after_slow);
    assert!(!fast_upload.duplicate);
    assert!(slow_upload.unwrap().duplicate);
    assert_eq!(bridge.files().len(), 1);
    assert_eq!(fs::read(&fast_upload.path).unwrap(), b"the fast one");
}

#[tokio::test]
async fn an_upload_has_at_most_25_mib() {
    let bridge = Bridge::new();
    let block = Bytes::from(vec![7; 1024 * 1024]);
    let blocks = |count| stream::iter(vec![block.clone(); count]).map(Ok::<_, io::Error>);
    let store = |id, body| bridge.uploads.store(id, None, "video/mp4", body);
    assert_eq!(store("u_1", blocks(25)).await.unwrap().bytes, UPLOAD_BYTES);

    let error = store("u_2", blocks(26)).await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::TooLarge);
    assert_eq!(error.message, "Attachments can be at most 25 MiB.");
    assert_eq!(error.data.limit, Some(26_214_400));
    assert_eq!(bridge.files().len(), 1);
}

#[tokio::test]
async fn an_upload_that_ends_early_leaves_nothing() {
    let bridge = Bridge::new();
    let broken = stream::iter([chunk(b"half"), Err(io::Error::other("connection lost"))]);
    let error = bridge.uploads.store("u_1", None, "text/plain", broken);
    let message = error.await.unwrap_err().message;
    assert!(message.contains("connection lost"), "{message}");

    // The server drops the work for a client that is gone.
    let (sender, body) = connection();
    let uploads = bridge.uploads.clone();
    let work = async move { uploads.store("u_1", None, "text/plain", body).await };
    let work = tokio::spawn(work);
    for part in [b"half", b"more"] {
        sender.send(chunk(part)).await.unwrap();
    }
    assert_eq!(bridge.files().len(), 1);
    work.abort();
    assert!(work.await.unwrap_err().is_cancelled());

    assert!(bridge.files().is_empty());
    assert_eq!(missing(&bridge, "u_1").await, ErrorCode::UploadNotFound);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_falls_silent_is_given_up() {
    let bridge = Bridge::new();
    let body = stream::iter([chunk(b"half")]).chain(stream::pending());
    let started = tokio::time::Instant::now();
    let error = bridge.uploads.store("u_1", None, "text/plain", body);
    let error = error.await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::Timeout);
    assert_eq!(error.data.timeout_ms, Some(30_000));
    assert!(started.elapsed() < Duration::from_secs(31));
    assert!(bridge.files().is_empty());
}

#[tokio::test]
async fn a_name_from_a_client_is_only_a_name() {
    let bridge = Bridge::new();
    let long = "ü".repeat(300) + ".markdown";
    let cut = "ü".repeat(43) + ".markdown";
    for (number, (name, safe)) in [
        ("screenshot.png", "screenshot.png"),
        ("../../etc/passwd", "passwd.txt"),
        ("C:\\Users\\dev\\evil?.txt", "evil_.txt"),
        ("/tmp/folder/", "folder.txt"),
        ("..", "upload.txt"),
        ("...", "upload.txt"),
        ("", "upload.txt"),
        (" / ", "upload.txt"),
        ("con", "con.txt"),
        ("NUL.txt", "NUL.txt"),
        ("a\0b\nc\u{202e}gnp.exe", "a_b_c_gnp.exe"),
        ("$(rm -rf ~); 'a'|b.txt", "__rm_-rf______a__b.txt"),
        ("Bericht für März (2).pdf", "Bericht_für_März__2_.pdf"),
        ("fu\u{308}r.txt", "fu\u{308}r.txt"),
        (".env", "env.txt"),
        ("no end.", "no_end.txt"),
        ("archive.tar.gz", "archive.tar.gz"),
        (&long, &cut),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("u_{number}");
        let upload = bridge.store(&id, name, "text/plain", b"x").await.unwrap();
        assert_eq!(upload.name, safe, "{name:?}");
        assert_eq!(
            Path::new(&upload.path),
            month(&bridge).join(format!("{id}-{safe}"))
        );
        assert!(Path::new(&upload.path).is_file());
    }
}

#[tokio::test]
async fn the_bytes_say_what_is_a_picture() {
    let bridge = Bridge::new();
    for (number, (name, mime, bytes, kind, stored)) in [
        ("a.jpg", "image/jpeg", png(1, 2), "image", "image/png"),
        ("a", "video/mp4", png(1, 2), "image", "image/png"),
        ("a.png", "image/png", b"text".to_vec(), "file", "image/png"),
        ("a.m4a", "audio/mp4", vec![0; 9], "audio", "audio/mp4"),
        ("a.txt", "text/plain", vec![], "file", "text/plain"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("u_{number}");
        let upload = bridge.store(&id, name, mime, &bytes).await;
        let upload = json!(upload.unwrap());
        assert_eq!(
            (&upload["kind"], &upload["mime"]),
            (&json!(kind), &json!(stored))
        );
        let size = (upload["width"].as_u64(), upload["height"].as_u64());
        let expected = (kind == "image").then_some((1, 2)).unzip();
        assert_eq!(size, expected, "{name} {mime}");
    }
}

#[tokio::test]
async fn what_cannot_be_stored_is_an_error_and_leaves_nothing() {
    let bridge = Bridge::new();
    let stored = bridge.store("u_1", "a.txt", "text/plain", b"x").await;
    let index = bridge.state.at("uploads.json");
    fs::remove_file(&index).unwrap();
    fs::create_dir(&index).unwrap();
    let error = bridge.store("u_2", "b.txt", "text/plain", b"x").await;
    let error = error.unwrap_err();
    assert_eq!(error.code(), ErrorCode::Internal);
    let start = "The attachment could not be stored on the computer: ";
    assert!(error.message.starts_with(start), "{}", error.message);
    assert_eq!(bridge.files().len(), 1);
    assert_eq!(missing(&bridge, "u_2").await, ErrorCode::UploadNotFound);
    assert_eq!(bridge.uploads.get("u_1").await.unwrap(), stored.unwrap());

    let blocked = Bridge::new();
    fs::write(&blocked.uploads.folder, "a file with this name").unwrap();
    let error = blocked.store("u_1", "a.txt", "text/plain", b"x").await;
    assert_eq!(error.unwrap_err().code(), ErrorCode::Internal);
}

/// A file that was written `days` before `now`.
fn aged(path: PathBuf, now: Ms, days: Ms) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = fs::File::create(&path).unwrap();
    let changed = Duration::from_millis((now - days * DAY_MS) as u64);
    file.set_modified(UNIX_EPOCH + changed).unwrap();
    path
}

#[tokio::test]
async fn after_30_days_an_upload_is_deleted() {
    let bridge = Bridge::new();
    let store = |id| bridge.store(id, "a.txt", "text/plain", b"x");
    let old = PathBuf::from(store("u_old").await.unwrap().path);
    let new = PathBuf::from(store("u_new").await.unwrap().path);
    let now = Utc::now().timestamp_millis();
    let mut index = bridge.uploads.index.lock().await;
    index.uploads.get_mut("u_old").unwrap().created_at -= 2 * DAY_MS;
    drop(index);

    bridge.uploads.sweep(now + 27 * DAY_MS).await;
    assert_eq!(bridge.files().len(), 2);

    bridge.uploads.sweep(now + 29 * DAY_MS).await;
    assert!(!old.exists());
    assert_eq!(missing(&bridge, "u_old").await, ErrorCode::UploadNotFound);
    assert_eq!(bridge.files(), [new]);
    let left: Vec<_> = bridge.index()["uploads"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(left, ["u_new"]);

    bridge.uploads.sweep(now + 31 * DAY_MS).await;
    assert_eq!(bridge.index()["uploads"], json!({}));
    // The empty folder of a month goes too.
    assert!(!month(&bridge).exists());
}

#[tokio::test]
async fn what_is_old_in_the_folder_of_a_month_is_deleted() {
    let bridge = Bridge::new();
    let now = Utc::now().timestamp_millis();
    let at = |path: &str| bridge.folder.at(".clawdex-mobile-attachments").join(path);
    aged(at("2026-01").join("image-of-an-agent.png"), now, 31);
    aged(at("2026-02").join("left-over.part"), now, 31);
    let mut left = [
        aged(at("2026-02").join("new.png"), now, 29),
        // The bridge did not write these.
        aged(at("notes.txt"), now, 400),
        aged(at("2026").join("a.png"), now, 400),
        aged(at("holiday-2026").join("a.png"), now, 400),
    ];
    bridge.uploads.sweep(now).await;
    left.sort();
    assert_eq!(bridge.files(), left);
    assert!(!at("2026-01").exists());
}

/// A repository can come with such links.
#[cfg(unix)]
#[tokio::test]
async fn the_sweep_does_not_follow_links() {
    let pictures = Folder::new();
    let now = Utc::now().timestamp_millis();
    let picture = aged(pictures.at("2020-01/holiday.jpg"), now, 400);

    let bridge = Bridge::new();
    let link = |to: PathBuf, from: PathBuf| std::os::unix::fs::symlink(to, from).unwrap();
    link(pictures.at(""), bridge.uploads.folder.clone());
    bridge.uploads.sweep(now).await;
    assert!(picture.exists());

    fs::remove_file(&bridge.uploads.folder).unwrap();
    fs::create_dir(&bridge.uploads.folder).unwrap();
    let month = bridge.uploads.folder.join("2020-01");
    link(pictures.at("2020-01"), month.clone());
    bridge.uploads.sweep(now).await;
    assert!(picture.exists());
}

#[tokio::test]
async fn uploads_do_not_get_into_the_repository_they_lie_in() {
    let bridge = Bridge::new();
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        git.arg("-C").arg(bridge.folder.at("")).args(args);
        let output = git.output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init", "-q"]);
    for id in ["u_1", "u_2"] {
        let upload = bridge.store(id, "private.txt", "text/plain", b"x");
        upload.await.unwrap();
        assert_eq!(git(&["status", "--porcelain", "-uall"]), "", "{id}");
        // As after a full disk. The next upload repairs it.
        fs::write(bridge.uploads.folder.join(".gitignore"), "").unwrap();
    }
}

#[tokio::test]
async fn base64_can_come_in_several_forms() {
    let bridge = Bridge::new();
    for data in [
        "aGk/Pz8=",
        "aGk_Pz8=",
        "data:text/plain;base64,aGk/Pz8=",
        " aGk/Pz8=\n",
    ] {
        let upload = bridge.uploads.store_base64(data, None, Some("text/plain"));
        let upload = upload.await.unwrap();
        assert_eq!(fs::read(&upload.path).unwrap(), b"hi???", "{data}");
        assert!(!upload.duplicate);
    }
    assert_eq!(bridge.files().len(), 4);
    for data in ["", "data:,", "not base64"] {
        let error = bridge.uploads.store_base64(data, None, None).await;
        let field = error.unwrap_err().data.field;
        assert_eq!(field.as_deref(), Some("dataBase64"), "{data}");
    }
}

#[tokio::test]
async fn an_index_with_a_word_of_a_newer_bridge_can_be_written_again() {
    let state = Folder::new();
    let entry = json!({
        "path": state.at("a"),
        "name": "a",
        "mime": "a/b",
        "bytes": 1,
        "kind": "hologram",
        "createdAt": 0,
    });
    let index = json!({"v": 1, "uploads": {"u_1": entry}});
    state.write("uploads.json", index.to_string());
    let bridge = Bridge::with_state(state);
    let upload = bridge.store("u_2", "a.txt", "text/plain", b"x").await;
    assert!(upload.is_ok(), "{upload:?}");
    assert_eq!(bridge.index()["uploads"].as_object().unwrap().len(), 2);
}

const UUID: &str = "8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c";

async fn server(bridge: &Bridge) -> Server {
    let uploads = bridge.uploads.clone();
    let handler = |request: Request| async move { post(&uploads, request).await };
    Server::start(Router::new().fallback(handler)).await
}

fn request(server: &Server, uuid: &str, mime: &str) -> RequestBuilder {
    let request = server.request("POST", "/v2/uploads");
    request
        .header("X-Upload-Id", uuid)
        .header("Content-Type", mime)
}

#[tokio::test]
async fn an_upload_gets_the_answer_that_the_protocol_shows() {
    let bridge = Bridge::new();
    let server = server(&bridge).await;
    let shown = example("http.upload");
    let mut picture = png(1170, 2532);
    picture.resize(48213, 0);
    let answer = server.request_of(&shown).body(picture.clone()).send();
    let answer = answer.await.unwrap();
    assert_eq!(answer.status(), StatusCode::CREATED);
    assert_eq!(answer.headers()["Content-Type"], "application/json");
    let upload: Value = answer.json().await.unwrap();

    let id = upload["uploadId"].as_str().unwrap();
    let mut expected = shown["response"]["body"].clone();
    expected["uploadId"] = json!(id);
    expected["path"] = json!(month(&bridge).join(format!("{id}-screenshot.png")));
    assert_eq!(upload, expected);

    // Apps write a UUID in small or in capital letters.
    let again = request(&server, &UUID.to_uppercase(), "image/png");
    let again = again.body(picture).send().await.unwrap();
    assert_eq!(again.status(), StatusCode::OK);
    expected["duplicate"] = json!(true);
    assert_eq!(again.json::<Value>().await.unwrap(), expected);
}

#[tokio::test]
async fn a_file_that_is_too_large_is_refused_before_it_arrives() {
    let bridge = Bridge::new();
    let server = server(&bridge).await;
    let shown = example("http.upload.too_large");
    let silence = reqwest::Body::wrap_stream(stream::pending::<Chunk>());
    let answer = server.request_of(&shown).body(silence).send();
    let answer = answer.await.unwrap();
    assert_eq!(answer.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let body: Value = answer.json().await.unwrap();
    assert_eq!(body, shown["response"]["body"]);
}

/// The start of the answer to a client that first sends everything and then listens.
async fn send_all(server: &Server, bytes: usize) -> io::Result<String> {
    let mut connection = server.connect().await;
    let head = format!(
        "POST / HTTP/1.1\r\nHost: bridge\r\nX-Upload-Id: {UUID}\r\n\
         Content-Type: video/mp4\r\nContent-Length: {bytes}\r\n\r\n"
    );
    connection.write_all(head.as_bytes()).await?;
    connection.write_all(&vec![7; bytes]).await?;
    let mut answer = [0; 12];
    connection.read_exact(&mut answer).await?;
    Ok(String::from_utf8(answer.to_vec()).unwrap())
}

#[tokio::test]
async fn a_client_that_is_still_sending_gets_an_early_answer() {
    let bridge = Bridge::new();
    let server = server(&bridge).await;
    let limit = UPLOAD_BYTES as usize;
    for (bytes, status) in [
        (limit, 201),
        (limit, 200),
        (limit + 1, 413),
        (70 * 1024 * 1024, 413),
    ] {
        let answer = send_all(&server, bytes).await;
        let shown = format!("HTTP/1.1 {status}");
        assert_eq!(answer.unwrap(), shown, "{bytes} bytes");
    }
}

#[tokio::test]
async fn a_client_that_goes_away_leaves_nothing() {
    let bridge = Bridge::new();
    let uploads = bridge.uploads.clone();
    let (say, mut said) = mpsc::channel(1);
    let handler = |request: Request| async move {
        say.send("start").await.unwrap();
        let answer = post(&uploads, request).await;
        say.send("end").await.unwrap();
        answer
    };
    let server = Server::start(Router::new().fallback(handler)).await;
    let half = stream::iter([chunk(b"half")]).chain(stream::pending());
    let request = request(&server, UUID, "video/mp4").header("Content-Length", 8);
    let request = request.body(reqwest::Body::wrap_stream(half));
    tokio::select! {
        _ = request.send() => panic!("half a file has no answer"),
        said = said.recv() => assert_eq!(said, Some("start")),
    }
    assert_eq!(said.recv().await, Some("end"));
    assert!(bridge.files().is_empty());
}

#[tokio::test]
async fn an_upload_without_what_it_needs_is_refused() {
    let bridge = Bridge::new();
    let server = server(&bridge).await;
    for (uuid, mime, field) in [
        ("", "text/plain", "X-Upload-Id"),
        ("u_1", "text/plain", "X-Upload-Id"),
        ("../../../../etc/passwd", "text/plain", "X-Upload-Id"),
        (&UUID.replace('-', ""), "text/plain", "X-Upload-Id"),
        (UUID, "", "Content-Type"),
        (UUID, "picture", "Content-Type"),
        (UUID, "text/<b>", "Content-Type"),
    ] {
        let answer = request(&server, uuid, mime).body("hello").send();
        let answer = answer.await.unwrap();
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{uuid} {mime}");
        let error = &answer.json::<Value>().await.unwrap()["error"];
        assert_eq!(error["code"], "invalid_params");
        assert_eq!(error["field"], field);
    }
    let nothing = server.request("POST", "/v2/uploads").body("hello").send();
    assert_eq!(nothing.await.unwrap().status(), StatusCode::BAD_REQUEST);

    let without_length = reqwest::Body::wrap_stream(stream::iter([chunk(b"hello")]));
    let answer = request(&server, UUID, "text/plain").body(without_length);
    let answer = answer.send().await.unwrap();
    assert_eq!(answer.status(), StatusCode::LENGTH_REQUIRED);
    assert!(bridge.files().is_empty());
}

#[tokio::test]
async fn a_name_can_have_all_letters() {
    let bridge = Bridge::new();
    let server = server(&bridge).await;
    let request = request(&server, UUID, "text/plain; charset=utf-8").body("hello");
    let request = request.header("X-File-Name", "..%2F%C3%9Cbersicht%202026.txt");
    let upload: Value = request.send().await.unwrap().json().await.unwrap();
    assert_eq!(upload["name"], "Übersicht_2026.txt");
    assert_eq!(upload["mime"], "text/plain");
    let path = upload["path"].as_str().unwrap();
    assert_eq!(fs::read(path).unwrap(), b"hello");
}
