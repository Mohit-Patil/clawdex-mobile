//! What the tests of the services share.

use crate::paths::PathRules;
use axum::Router;
use reqwest::{Client, RequestBuilder};
use serde_json::Value;
use std::{
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
};
use tokio::net::{TcpListener, TcpStream};

/// The `frame` of an example in contracts/v2.
pub(crate) fn example(name: &str) -> Value {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
    let text = fs::read(folder.join(format!("{name}.json"))).unwrap();
    serde_json::from_slice::<Value>(&text).unwrap()["frame"].take()
}

/// A folder on a real disk. It is deleted with this value.
pub(crate) struct Folder {
    path: PathBuf,
    _folder: tempfile::TempDir,
}

impl Folder {
    pub(crate) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        // The path as the bridge writes it: a Mac has its temporary folder behind a link.
        let rules = PathRules::new(folder.path(), true, folder.path(), []);
        Self {
            path: rules.root().to_path_buf(),
            _folder: folder,
        }
    }

    pub(crate) fn at(&self, path: &str) -> PathBuf {
        let parts = path.split('/').filter(|part| !part.is_empty());
        parts.fold(self.path.clone(), |path, part| path.join(part))
    }

    /// Writes a file and creates the folders above it.
    pub(crate) fn write(&self, path: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    /// The rules of a bridge that works in this folder.
    pub(crate) fn rules(&self, outside_allowed: bool) -> PathRules {
        let (uploads, private) = (self.at("uploads"), self.at("private"));
        PathRules::new(&self.path, outside_allowed, &uploads, [private])
    }
}

/// A server on this computer that runs as long as the test.
pub(crate) struct Server {
    address: SocketAddr,
    client: Client,
}

impl Server {
    pub(crate) async fn start(app: Router) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        let client = Client::builder().no_proxy().build().unwrap();
        Self { address, client }
    }

    pub(crate) async fn connect(&self) -> TcpStream {
        TcpStream::connect(self.address).await.unwrap()
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    pub(crate) fn request(&self, method: &str, path: &str) -> RequestBuilder {
        let method = method.parse().unwrap();
        self.client.request(method, self.url(path))
    }

    /// The request of an example, without its body.
    pub(crate) fn request_of(&self, example: &Value) -> RequestBuilder {
        let text = |value: &Value| value.as_str().unwrap().to_string();
        let request = &example["request"];
        let headers = request["headers"].as_object().unwrap().iter();
        headers.fold(
            self.request(&text(&request["method"]), &text(&request["path"])),
            |request, (name, value)| request.header(name, text(value)),
        )
    }
}
