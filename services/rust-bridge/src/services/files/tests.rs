use super::*;
use crate::services::testing::{example, Folder, Server};
use axum::{body::to_bytes, Router};
use reqwest::{RequestBuilder, Response as Answer};
use serde_json::Value;
use std::time::{Duration, SystemTime};

const MIB: u64 = 1024 * 1024;

/// The server of a bridge that works in `root`. The folder `session` belongs to a session.
async fn server(root: &Folder, outside_allowed: bool, session: PathBuf) -> Server {
    let rules = root.rules(outside_allowed);
    let handler = |request: Request| async move {
        serve(&rules, move |path| path.starts_with(&session), request).await
    };
    Server::start(Router::new().fallback(handler)).await
}

/// A bridge that may only use its root folder.
async fn strict(root: &Folder) -> Server {
    server(root, false, root.at("")).await
}

fn ask(server: &Server, path: &Path) -> RequestBuilder {
    server.request("GET", &format!("/v2/files?path={}", encoded(path)))
}

fn encoded(path: &Path) -> String {
    let bytes = path.to_str().unwrap().bytes();
    bytes.map(|byte| format!("%{byte:02X}")).collect()
}

fn header<'a>(answer: &'a Answer, name: &str) -> &'a str {
    let value = answer.headers().get(name);
    value.map_or("", |value| value.to_str().unwrap())
}

/// The status, the word and the field of an error.
async fn refusal(answer: Answer) -> (u16, String, String) {
    let status = answer.status().as_u16();
    assert_eq!(header(&answer, "Content-Type"), "application/json");
    let error = answer.json::<Value>().await.unwrap()["error"].take();
    assert_eq!(error["retryable"], false);
    let text = |name: &str| error[name].as_str().unwrap_or_default().to_string();
    (status, text("code"), text("field"))
}

/// Asks as an example of the protocol does and compares the headers of the answer.
async fn compare(server: &Server, path: &Path, shown: &Value) -> Answer {
    let mut request = ask(server, path);
    if let Some(range) = shown["request"]["headers"]["Range"].as_str() {
        request = request.header("Range", range);
    }
    let answer = request.send().await.unwrap();
    assert_eq!(answer.status().as_u16(), shown["response"]["status"]);
    for (name, value) in shown["response"]["headers"].as_object().unwrap() {
        if name != "ETag" {
            assert_eq!(header(&answer, name), value, "{name}");
        }
    }
    answer
}

#[tokio::test]
async fn a_picture_is_sent_as_the_protocol_shows() {
    let root = Folder::new();
    let server = strict(&root).await;
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x03\x20\0\0\x02\x58".to_vec();
    bytes.resize(20480, 7);
    let path = root.write("docs/chart 100%+ä.png", &bytes);
    // Friday, 25 December 2026, 09:15:02.
    let changed = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_190_102);
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(changed).unwrap();

    let answer = compare(&server, &path, &example("http.file")).await;
    assert_eq!(header(&answer, "X-Content-Type-Options"), "nosniff");
    let etag = header(&answer, "ETag").to_string();
    assert_eq!(answer.bytes().await.unwrap(), bytes);

    let head = server.request("HEAD", &format!("/v2/files?path={}", encoded(&path)));
    let head = head.send().await.unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(header(&head, "Content-Length"), "20480");
    assert_eq!(header(&head, "X-Image-Width"), "800");
    assert_eq!(header(&head, "ETag"), etag);
    assert!(head.bytes().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_part_of_a_text_is_sent_as_the_protocol_shows() {
    let root = Folder::new();
    let server = strict(&root).await;
    let text: String = ('a'..='z').cycle().take(5310).collect();
    let path = root.write("src/upload.ts", &text);
    let answer = compare(&server, &path, &example("http.file.range")).await;
    assert_eq!(answer.text().await.unwrap(), text[..1024]);
}

#[tokio::test]
async fn a_cached_copy_is_good_until_the_file_changes() {
    let root = Folder::new();
    let server = strict(&root).await;
    let path = root.write("a.txt", "one");
    let etag = ask(&server, &path).send().await.unwrap();
    let etag = header(&etag, "ETag").to_string();
    for known in [
        etag.clone(),
        format!("W/{etag}"),
        format!("\"x\", {etag}"),
        "*".to_string(),
    ] {
        let request = ask(&server, &path).header("If-None-Match", &known);
        // The answer is about the whole file, whatever part was asked for.
        let answer = request.header("Range", "bytes=0-0").send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::NOT_MODIFIED, "{known}");
        assert_eq!(header(&answer, "ETag"), etag);
        assert!(answer.bytes().await.unwrap().is_empty());
    }

    // The same size, a thousandth of a second later.
    let file = fs::File::options().write(true).open(&path).unwrap();
    let changed = file.metadata().unwrap().modified().unwrap();
    fs::write(&path, "two").unwrap();
    file.set_modified(changed + Duration::from_millis(1))
        .unwrap();
    let request = ask(&server, &path).header("If-None-Match", &etag);
    let answer = request.send().await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_ne!(header(&answer, "ETag"), etag);
    assert_eq!(answer.text().await.unwrap(), "two");
}

#[tokio::test]
async fn a_range_is_cut_to_the_file_or_refused_or_ignored() {
    let root = Folder::new();
    let server = strict(&root).await;
    let path = root.write("ten.txt", "0123456789");
    for (range, status, shown, body) in [
        ("bytes=0-3", 206, "bytes 0-3/10", "0123"),
        ("bytes=7-", 206, "bytes 7-9/10", "789"),
        ("bytes=-2", 206, "bytes 8-9/10", "89"),
        ("bytes=-99", 206, "bytes 0-9/10", "0123456789"),
        ("bytes=8-99999999999", 206, "bytes 8-9/10", "89"),
        ("bytes=9-18446744073709551615", 206, "bytes 9-9/10", "9"),
        ("bytes=10-", 416, "bytes */10", ""),
        ("bytes=10-20", 416, "bytes */10", ""),
        ("bytes=-0", 416, "bytes */10", ""),
        // Not a range that makes sense, or more than one.
        ("bytes=5-3", 200, "", "0123456789"),
        ("bytes=-", 200, "", "0123456789"),
        ("bytes=a-b", 200, "", "0123456789"),
        ("bytes=0-1,4-5", 200, "", "0123456789"),
        ("lines=0-1", 200, "", "0123456789"),
    ] {
        let answer = ask(&server, &path).header("Range", range);
        let answer = answer.send().await.unwrap();
        assert_eq!(answer.status().as_u16(), status, "{range}");
        assert_eq!(header(&answer, "Content-Range"), shown, "{range}");
        if status == 416 {
            let expected = (416, "invalid_params".to_string(), "Range".to_string());
            assert_eq!(refusal(answer).await, expected);
        } else {
            assert_eq!(header(&answer, "Content-Length"), body.len().to_string());
            assert_eq!(answer.text().await.unwrap(), body, "{range}");
        }
    }

    let empty = root.write("empty.txt", "");
    let answer = ask(&server, &empty).header("Range", "bytes=0-99");
    let answer = answer.send().await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(header(&answer, "Content-Length"), "0");
}

#[tokio::test]
async fn a_client_can_go_on_only_with_the_same_file() {
    let root = Folder::new();
    let server = strict(&root).await;
    let path = root.write("ten.txt", "0123456789");
    let etag = ask(&server, &path).send().await.unwrap();
    let etag = header(&etag, "ETag").to_string();
    for (known, body) in [(etag.as_str(), "56789"), ("\"old\"", "0123456789")] {
        let request = ask(&server, &path).header("Range", "bytes=5-");
        let answer = request.header("If-Range", known).send().await.unwrap();
        assert_eq!(answer.text().await.unwrap(), body, "{known}");
    }
}

#[tokio::test]
async fn a_file_has_at_most_64_mib() {
    let root = Folder::new();
    let server = strict(&root).await;
    for (bytes, status) in [(64 * MIB, 200), (64 * MIB + 1, 413)] {
        let path = root.write("large.bin", "");
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_len(bytes).unwrap();
        for method in ["HEAD", "GET"] {
            let request = server.request(method, &format!("/v2/files?path={}", encoded(&path)));
            let answer = request.send().await.unwrap();
            assert_eq!(answer.status().as_u16(), status, "{method} {bytes}");
        }
    }
    let answer = ask(&server, &root.at("large.bin")).send().await.unwrap();
    let error = &answer.json::<Value>().await.unwrap()["error"];
    assert_eq!(error["code"], "too_large");
    assert_eq!(error["limit"], 64 * MIB);
}

#[tokio::test]
async fn only_text_is_called_text_and_no_browser_runs_it() {
    let root = Folder::new();
    let server = strict(&root).await;
    for (name, bytes, mime, binary) in [
        (
            "a.html",
            b"<script>".as_slice(),
            "text/plain; charset=utf-8",
            "0",
        ),
        ("a.svg", b"<svg/>", "text/plain; charset=utf-8", "0"),
        ("a.txt", b"a\0b", "application/octet-stream", "1"),
        ("a", b"%PDF-1.7 \xff", "application/pdf", "1"),
    ] {
        let path = root.write(name, bytes);
        let answer = ask(&server, &path).send().await.unwrap();
        assert_eq!(header(&answer, "Content-Type"), mime, "{name}");
        assert_eq!(header(&answer, "X-Clawdex-Binary"), binary, "{name}");
        assert_eq!(header(&answer, "X-Content-Type-Options"), "nosniff");
        assert_eq!(answer.bytes().await.unwrap(), bytes);
    }
}

#[tokio::test]
async fn a_path_leads_only_to_what_an_app_may_read() {
    let (root, other) = (Folder::new(), Folder::new());
    let inside = root.write("app/a.txt", "x");
    let private = root.write("private/token", "x");
    let outside = other.write("b.txt", "x");
    let in_session = other.write("session/c.txt", "x");
    // Both folders lie in the same one.
    let name = other.at("").file_name().unwrap().to_owned();
    let around = root.at("app/../..").join(name).join("b.txt");
    let (relative, nothing) = (PathBuf::from("app/a.txt"), PathBuf::new());
    for (outside_allowed, path, status, code, field) in [
        (false, &inside, 200, "", ""),
        (false, &in_session, 200, "", ""),
        (false, &outside, 403, "path_outside_root", ""),
        (false, &around, 403, "path_outside_root", ""),
        (false, &private, 403, "path_outside_root", ""),
        (true, &outside, 200, "", ""),
        (true, &around, 200, "", ""),
        (true, &private, 403, "path_outside_root", ""),
        (true, &root.at("app"), 400, "invalid_params", "path"),
        (true, &root.at("gone"), 404, "path_not_found", ""),
        (true, &relative, 400, "invalid_params", "path"),
        (true, &nothing, 400, "invalid_params", "path"),
    ] {
        let server = server(&root, outside_allowed, other.at("session")).await;
        let answer = ask(&server, path).send().await.unwrap();
        if status == 200 {
            assert_eq!(answer.text().await.unwrap(), "x", "{path:?}");
        } else {
            let expected = (status, code.to_string(), field.to_string());
            assert_eq!(refusal(answer).await, expected, "{path:?}");
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_leads_only_to_what_an_app_may_read() {
    let (root, other) = (Folder::new(), Folder::new());
    let outside = other.write("b.txt", "x");
    let private = root.write("private/token", "x");
    for (name, target) in [
        ("out", outside),
        ("token", private),
        ("loop", root.at("loop")),
    ] {
        std::os::unix::fs::symlink(target, root.at(name)).unwrap();
    }
    for (outside_allowed, name, status) in [
        (false, "out", 403),
        (true, "out", 200),
        (true, "token", 403),
        (true, "loop", 404),
    ] {
        let server = server(&root, outside_allowed, root.at("")).await;
        let answer = ask(&server, &root.at(name)).send().await.unwrap();
        assert_eq!(answer.status().as_u16(), status, "{name}");
    }
}

#[tokio::test]
async fn a_request_without_a_path_is_refused() {
    let root = Folder::new();
    let server = strict(&root).await;
    let path = encoded(&root.write("a.txt", "x"));
    for query in [
        String::new(),
        format!("?file={path}"),
        "?path=%FF%FE".to_string(),
    ] {
        let answer = server.request("GET", &format!("/v2/files{query}"));
        let refusal = refusal(answer.send().await.unwrap()).await;
        assert_eq!((refusal.0, refusal.2.as_str()), (400, "path"), "{query}");
    }
    let answer = server.request("GET", &format!("/v2/files?v=1&path={path}"));
    assert_eq!(answer.send().await.unwrap().status(), StatusCode::OK);
}

#[test]
fn the_files_with_tokens_are_private() {
    let (root, state, launcher) = (Folder::new(), Folder::new(), Folder::new());
    let state_dir = StateDir::at(state.at("")).unwrap();
    let private = private_paths(&root.at(""), &state_dir, Some(launcher.at("")));
    assert!(private.contains(&home_dir().unwrap().join(".clawdex")));

    let rules = PathRules::new(&root.at(""), true, &root.at("uploads"), private);
    let readable = |path: PathBuf| rules.check(&path, Purpose::ReadFile, &|_| true).is_ok();
    assert!(!readable(root.write(".env.secure", "x")));
    assert!(!readable(launcher.write(".env.secure", "x")));
    assert!(!readable(state.write("push.json", "x")));
    assert!(readable(root.write(".env", "x")));
}

/// These systems open a file by more names than the one that it has.
#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_private_file_cannot_be_read_by_another_name() {
    let root = Folder::new();
    let private = root.write(".env.secure", "x");
    let rules = PathRules::new(&root.at(""), true, &root.at("uploads"), [private]);
    let names: &[_] = if cfg!(windows) {
        &[
            ".ENV.SECURE",
            ".env.secure.",
            ".env.secure ",
            ".env.secure::$DATA",
        ]
    } else {
        &[".ENV.SECURE"]
    };
    for name in names {
        let path = root.at(name);
        assert_eq!(fs::read(&path).unwrap(), b"x", "{name}");
        let error = rules.check(&path, Purpose::ReadFile, &|_| true);
        let error = error.expect_err(name);
        assert_eq!(error.code(), ErrorCode::PathOutsideRoot, "{name}");
    }
}

#[tokio::test]
async fn a_file_that_changes_while_it_is_sent_is_never_silently_short() {
    let root = Folder::new();
    let whole = vec![7; 300_000];
    let path = root.write("log.txt", &whole);
    let open = || send(fs::File::open(&path).unwrap(), 0..300_000);

    let body = open();
    fs::write(&path, vec![7; 400_000]).unwrap();
    assert_eq!(to_bytes(body, usize::MAX).await.unwrap(), whole);

    let body = open();
    fs::write(&path, vec![7; 200_000]).unwrap();
    assert!(to_bytes(body, usize::MAX).await.is_err());
}

/// The status, the type and the body of an answer to a shipped app.
async fn image(rules: &PathRules, session: PathBuf, path: &str) -> (u16, String, Vec<u8>) {
    let answer = local_image(rules, move |path| path.starts_with(&session), path).await;
    let status = answer.status().as_u16();
    let mime = answer.headers()["Content-Type"].to_str().unwrap().into();
    if status == 200 {
        assert_eq!(answer.headers()["Cache-Control"], "no-store");
    }
    let body = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
    (status, mime, body.to_vec())
}

#[tokio::test]
async fn shipped_apps_get_a_picture_by_the_end_of_its_name() {
    let root = Folder::new();
    for (name, mime) in [
        ("a.png", "image/png"),
        ("a.JPG", "image/jpeg"),
        ("a.jpeg", "image/jpeg"),
        ("a.gif", "image/gif"),
        ("a.webp", "image/webp"),
        ("a.heic", "image/heic"),
        ("a.heif", "image/heif"),
    ] {
        let path = root.write(name, name).display().to_string();
        let answer = image(&root.rules(true), root.at(""), &format!(" {path} ")).await;
        assert_eq!(answer, (200, mime.to_string(), name.as_bytes().to_vec()));
    }
}

#[tokio::test]
async fn shipped_apps_get_the_errors_that_they_know() {
    let (root, other) = (Folder::new(), Folder::new());
    let text = |path: PathBuf| path.display().to_string();
    let notes = text(root.write("notes.txt", "x"));
    let private = text(root.write("private/a.png", "x"));
    let outside = text(other.write("a.png", "x"));
    let in_session = text(other.write("session/a.png", "x"));
    let (folder, gone) = (text(root.at("")), text(root.at("gone.png")));
    let refused = |path: &str| format!("The bridge does not give access to {path}.");
    for (outside_allowed, path, status, error, message) in [
        (true, "", 400, "invalid_path", "Image path is required"),
        (
            true,
            "a.png",
            400,
            "invalid_path",
            "Image path must be absolute",
        ),
        (
            true,
            &folder,
            400,
            "invalid_path",
            "Image path must reference a file",
        ),
        (true, &gone, 404, "not_found", "Image file not found"),
        (
            true,
            &notes,
            415,
            "unsupported_media_type",
            "Only image files can be served through /local-image",
        ),
        (true, &private, 403, "path_outside_root", &refused(&private)),
        (
            false,
            &outside,
            403,
            "path_outside_root",
            &refused(&outside),
        ),
    ] {
        let answer = image(&root.rules(outside_allowed), other.at("session"), path).await;
        assert_eq!((answer.0, answer.1.as_str()), (status, "application/json"));
        let body: Value = serde_json::from_slice(&answer.2).unwrap();
        assert_eq!(body, json!({ "error": error, "message": message }));
    }
    for (outside_allowed, path) in [(true, &outside), (false, &in_session)] {
        let answer = image(&root.rules(outside_allowed), other.at("session"), path).await;
        assert_eq!(answer.0, 200, "{path}");
    }
}

/// A screenshot: many colours, so that it has some size.
fn screenshot(root: &Folder, name: &str, alpha: u8) -> PathBuf {
    let mut seed = 7_u32;
    let picture = image::RgbaImage::from_fn(1_600, 800, |x, y| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let noise = (seed >> 16) as u8 % 24;
        image::Rgba([(x / 8) as u8 ^ noise, (y / 4) as u8, noise, alpha])
    });
    let path = root.write(name, b"");
    picture
        .save_with_format(&path, image::ImageFormat::Png)
        .unwrap();
    path
}

fn preview(server: &Server, path: &Path, max_pixel: &str) -> RequestBuilder {
    let target = format!("/v2/files?path={}&maxPixel={max_pixel}", encoded(path));
    server.request("GET", &target)
}

#[tokio::test]
async fn a_picture_can_be_asked_for_with_fewer_pixels() {
    let root = Folder::new();
    let server = strict(&root).await;
    let path = screenshot(&root, "shot.png", 255);
    let whole = fs::metadata(&path).unwrap().len();
    let answer = preview(&server, &path, "400").send().await.unwrap();
    assert_eq!(header(&answer, "Content-Type"), "image/jpeg");
    assert_eq!(header(&answer, "X-Image-Width"), "400");
    assert_eq!(header(&answer, "X-Image-Height"), "200");
    let etag = header(&answer, "ETag").to_string();
    let bytes = answer.bytes().await.unwrap();
    assert!((bytes.len() as u64) < whole / 4, "{} {whole}", bytes.len());
    let picture = image::load_from_memory(&bytes).unwrap();
    assert_eq!((picture.width(), picture.height()), (400, 200));

    // The phone has it. The whole picture is another copy.
    let again = preview(&server, &path, "400").header("If-None-Match", &etag);
    assert_eq!(again.send().await.unwrap().status(), 304);
    let other = ask(&server, &path).header("If-None-Match", &etag);
    let other = other.send().await.unwrap();
    assert_eq!(other.status(), 200);
    assert_eq!(other.bytes().await.unwrap().len() as u64, whole);

    // What is seen through stays so.
    let clear = screenshot(&root, "clear.png", 90);
    let answer = preview(&server, &clear, "400").send().await.unwrap();
    assert_eq!(header(&answer, "Content-Type"), "image/png");
}

#[tokio::test]
async fn what_cannot_be_made_smaller_is_sent_as_it_is() {
    let root = Folder::new();
    let server = strict(&root).await;
    let small = root.write(
        "small.png",
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x03\x20\0\0\x02\x58",
    );
    let mut broken = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x03\x20\0\0\x02\x58".to_vec();
    broken.resize(200_000, 7);
    let broken = root.write("broken.png", &broken);
    let text = root.write("a.txt", b"Hello");
    for path in [small, broken, text] {
        let answer = preview(&server, &path, "400").send().await.unwrap();
        assert_eq!(answer.status(), 200);
        assert_eq!(answer.bytes().await.unwrap(), fs::read(&path).unwrap());
    }
    for wrong in ["0", "9000", "wide", ""] {
        let answer = preview(&server, &root.at("a.txt"), wrong)
            .send()
            .await
            .unwrap();
        let refused = (400, "invalid_params".to_string(), "maxPixel".to_string());
        assert_eq!(refusal(answer).await, refused);
    }
}

#[tokio::test]
async fn text_is_packed_for_who_can_read_that() {
    let root = Folder::new();
    let server = strict(&root).await;
    let text = "fn main() { println!(\"Hello\"); }\n".repeat(400);
    let path = root.write("main.rs", text.as_bytes());
    let packed = ask(&server, &path).header("Accept-Encoding", "br, gzip;q=0.8");
    let packed = packed.send().await.unwrap();
    assert_eq!(header(&packed, "Content-Encoding"), "gzip");
    assert_eq!(header(&packed, "Content-Type"), "text/plain; charset=utf-8");
    let etag = header(&packed, "ETag").to_string();
    let bytes = packed.bytes().await.unwrap();
    assert!(bytes.len() < text.len() / 20, "{}", bytes.len());
    let mut read = String::new();
    flate2::read::GzDecoder::new(&bytes[..])
        .read_to_string(&mut read)
        .unwrap();
    assert_eq!(read, text);
    let again = ask(&server, &path).header("If-None-Match", etag);
    assert_eq!(again.send().await.unwrap().status(), 304);

    // Not for others, not a part of it, and not a picture.
    let plain = ask(&server, &path).header("Accept-Encoding", "gzip;q=0");
    let plain = plain.send().await.unwrap();
    assert_eq!(header(&plain, "Content-Encoding"), "");
    assert_eq!(plain.bytes().await.unwrap().len(), text.len());
    let part = ask(&server, &path).header("Accept-Encoding", "gzip");
    let part = part.header("Range", "bytes=0-99").send().await.unwrap();
    assert_eq!(
        (part.status().as_u16(), header(&part, "Content-Encoding")),
        (206, "")
    );
    let picture = screenshot(&root, "shot.png", 255);
    let picture = ask(&server, &picture).header("Accept-Encoding", "gzip");
    let picture = picture.send().await.unwrap();
    assert_eq!(header(&picture, "Content-Encoding"), "");
}
