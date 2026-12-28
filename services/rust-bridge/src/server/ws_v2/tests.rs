//! Whole connections, from the upgrade to the last frame. They run in memory and on a clock that
//! only moves when everybody waits.

use super::*;
use crate::server::pack::tests::Unpacker;
use crate::{
    core::{hub::Change, model::*},
    testing::{edge, frames, result, FakeCore},
};
use axum::{routing::get, serve::Listener, Router};
use serde_json::{json, Value};
use std::io;
use tokio::{
    io::{duplex, AsyncRead, AsyncWrite, DuplexStream},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_tungstenite::{client_async, tungstenite::Message as Frame, WebSocketStream};

struct Server {
    core: FakeCore,
    edge: Arc<Edge>,
    sockets: Sockets,
    connections: mpsc::UnboundedSender<DuplexStream>,
}

/// Hands out connections that exist only in memory.
struct Connections(mpsc::UnboundedReceiver<DuplexStream>);

impl Listener for Connections {
    type Io = DuplexStream;
    type Addr = ();

    async fn accept(&mut self) -> (DuplexStream, ()) {
        match self.0.recv().await {
            Some(connection) => (connection, ()),
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<()> {
        Ok(())
    }
}

impl Server {
    fn start() -> Self {
        let core = FakeCore::new(&[]);
        let edge = edge(&core, "hello");
        let sockets = Sockets::new(edge.clone());
        let (connections, accept) = mpsc::unbounded_channel();
        let server = axum::serve(Connections(accept), app(&sockets));
        tokio::spawn(async { server.await });
        Self {
            core,
            edge,
            sockets,
            connections,
        }
    }

    /// The connection takes this many bytes that the app did not read.
    async fn connect(&self, bytes: usize) -> App<DuplexStream> {
        let (near, far) = duplex(bytes);
        self.connections.send(far).unwrap();
        App::upgrade(near).await
    }

    /// An app that said `hello` and has the session of the examples on its screen.
    async fn in_front(&self, bytes: usize) -> App<DuplexStream> {
        let mut app = self.connect(bytes).await;
        for name in ["hello.request", "session.open.request"] {
            let call = frames(name).remove(0);
            let answer = app.call(&call).await;
            assert!(answer["result"].is_object(), "{answer}");
        }
        assert!(self.sees());
        app
    }

    /// Whether the app counts as in front of the session of the examples.
    fn sees(&self) -> bool {
        let hello: HelloParams =
            serde_json::from_value(frames("hello.request")[0]["params"].clone()).unwrap();
        self.edge.front.sees(&hello.client.device_id, &session())
    }

    /// The next change of the session of the examples: an item with this text.
    fn change(&self, rev: Rev, text: &str) {
        let mut item = result::<Opened>("session.open").items.remove(0);
        item.text = text.to_string();
        let events = SessionEvents {
            session_id: session(),
            prev: rev - 1,
            rev,
            events: vec![SessionEvent::Item {
                item: Box::new(item),
            }],
        };
        self.core.publish(Change::Session {
            events,
            content: Vec::new(),
        });
    }
}

fn app(sockets: &Sockets) -> Router {
    let app = Router::new().route("/v2/rpc", get(Sockets::open));
    app.with_state(sockets.clone())
}

fn session() -> SessionId {
    result::<Opened>("session.open").session.row.id
}

struct App<T>(WebSocketStream<T>);

impl<T: AsyncRead + AsyncWrite + Unpin> App<T> {
    async fn upgrade(connection: T) -> Self {
        let (socket, _) = client_async("ws://bridge/v2/rpc", connection)
            .await
            .unwrap();
        Self(socket)
    }

    async fn send(&mut self, frame: &Value) {
        self.0.send(Frame::text(frame.to_string())).await.unwrap();
    }

    /// Sends a call and returns the next frame.
    async fn call(&mut self, call: &Value) -> Value {
        self.send(call).await;
        self.read().await
    }

    /// The next frame. Pings are answered on the way.
    async fn read(&mut self) -> Value {
        loop {
            match self.0.next().await.unwrap().unwrap() {
                Frame::Text(text) => return serde_json::from_str(&text).unwrap(),
                Frame::Ping(_) => {}
                other => panic!("{other:?}"),
            }
        }
    }

    /// Reads until the bridge closes the connection. Returns the code, and the frames before it.
    async fn end(&mut self) -> (u16, Vec<Value>) {
        let mut frames = Vec::new();
        let mut pings = 0;
        loop {
            match self.0.next().await.unwrap().unwrap() {
                Frame::Text(text) => frames.push(serde_json::from_str(&text).unwrap()),
                Frame::Ping(_) => {
                    pings += 1;
                    assert!(pings < 10, "the bridge keeps the connection");
                }
                Frame::Close(Some(close)) => {
                    // This sends the answer.
                    assert!(self.0.next().await.is_none());
                    return (close.code.into(), frames);
                }
                other => panic!("{other:?}"),
            }
        }
    }
}

/// How long something takes.
async fn time<T>(what: impl std::future::Future<Output = T>) -> (Duration, T) {
    let start = Instant::now();
    let result = what.await;
    (start.elapsed(), result)
}

#[tokio::test(start_paused = true)]
async fn an_app_gets_answers_and_changes_until_it_says_goodbye() {
    let server = Server::start();
    let mut app = server.in_front(1_024).await;
    let rev = result::<Opened>("session.open").rev;
    server.change(rev + 1, &"x".repeat(50_000));
    let change = app.read().await;
    assert_eq!(change["method"], "session.event");
    assert_eq!(change["params"]["prev"], rev);

    app.0.close(None).await.unwrap();
    let (took, end) = time(app.0.next()).await;
    assert!(matches!(end, Some(Ok(Frame::Close(_)))), "{end:?}");
    assert!(app.0.next().await.is_none());
    assert_eq!(took, Duration::ZERO);
    assert_eq!(server.edge.front.sockets(), []);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_accepts_it_gets_packed_frames() {
    let server = Server::start();
    let mut app = server.connect(65_536).await;
    let mut unpacker = Unpacker::new();
    let mut bytes = 0;
    let mut read = async |app: &mut App<DuplexStream>| loop {
        match app.0.next().await.unwrap().unwrap() {
            Frame::Binary(packed) => {
                bytes += packed.len();
                return serde_json::from_str::<Value>(&unpacker.unpack(&packed)).unwrap();
            }
            Frame::Ping(_) => {}
            other => panic!("{other:?}"),
        }
    };
    app.send(&frames("hello.resume.request")[0]).await;
    assert!(read(&mut app).await["result"].is_object());
    app.send(&frames("session.open.request")[0]).await;
    let opened = read(&mut app).await;
    let rev = opened["result"]["rev"].as_u64().unwrap();
    server.change(rev + 1, &"x".repeat(50_000));
    let change = read(&mut app).await;
    assert_eq!(change["params"]["prev"], rev);
    assert!(bytes < 12_000, "{bytes}");
}

#[tokio::test(start_paused = true)]
async fn an_app_that_vanishes_leaves_nothing_behind() {
    let server = Server::start();
    let app = server.in_front(1_024).await;
    assert_eq!(server.core.watching(&session()), 1);
    let mut lost = server.edge.front.lost();
    drop(app);
    let (took, device) = time(lost.recv()).await;
    assert!(device.is_ok());
    assert_eq!(took, Duration::ZERO);
    assert_eq!(server.edge.front.sockets(), []);
    assert_eq!(server.core.watching(&session()), 0);
    assert_eq!(server.core.agents().clients(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_does_not_say_hello_has_ten_seconds() {
    let server = Server::start();
    let (took, end) = time(server.connect(1_024).await.end()).await;
    assert_eq!(end, (4001, Vec::new()));
    assert_eq!(took, HELLO);

    // A refused hello does not count, and neither does another call.
    let mut app = server.connect(1_024).await;
    let mut hello = frames("hello.request").remove(0);
    hello["params"]["protocol"] = json!({"min": 2, "max": 2});
    sleep(Duration::from_secs(6)).await;
    app.send(&hello).await;
    app.send(&frames("session.open.request")[0]).await;
    let (took, (code, answers)) = time(app.end()).await;
    assert_eq!((code, answers.len()), (4001, 2));
    assert_eq!(took, Duration::from_secs(4));
}

#[tokio::test(start_paused = true)]
async fn a_binary_frame_ends_the_connection() {
    let server = Server::start();
    let mut app = server.in_front(1_024).await;
    app.0.send(Frame::binary(b"{}".to_vec())).await.unwrap();
    assert_eq!(app.end().await, (1003, Vec::new()));
}

#[tokio::test(start_paused = true)]
async fn a_frame_may_be_as_large_as_the_limit_and_not_larger() {
    let server = Server::start();
    let frame = |bytes: usize| {
        let call = json!({
            "id": 7,
            "method": "client.setState",
            "params": {"foreground": true, "more": ""},
        });
        let more = "x".repeat(bytes - call.to_string().len());
        call.to_string()
            .replace(r#""more":"""#, &format!(r#""more":"{more}""#))
    };
    let mut app = server.in_front(4_096).await;
    app.0.send(Frame::text(frame(REQUEST_BYTES))).await.unwrap();
    assert_eq!(app.read().await["result"], json!({}));

    // The app is still writing when it is told.
    let (mut write, mut read) = app.0.split();
    let writing =
        tokio::spawn(async move { write.send(Frame::text(frame(REQUEST_BYTES + 1))).await });
    let end = read.next().await.unwrap().unwrap();
    let Frame::Close(Some(close)) = end else {
        panic!("{end:?}");
    };
    assert_eq!(u16::from(close.code), 1009);
    drop(read);
    // The bridge does not wait for the rest of the frame.
    assert!(writing.await.unwrap().is_err());
    assert_eq!(server.edge.front.sockets(), []);
}

#[tokio::test]
async fn an_app_learns_over_a_real_connection_that_its_frame_was_too_large() {
    let core = FakeCore::new(&[]);
    let sockets = Sockets::new(edge(&core, "hello"));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = axum::serve(listener, app(&sockets));
    tokio::spawn(async { server.await });

    let app = App::upgrade(TcpStream::connect(address).await.unwrap()).await;
    let (mut write, mut read) = app.0.split();
    let huge = Frame::text("x".repeat(32 * REQUEST_BYTES));
    let writing = tokio::spawn(async move { write.send(huge).await });
    let end = read.next().await.unwrap().unwrap();
    let Frame::Close(Some(close)) = end else {
        panic!("{end:?}");
    };
    assert_eq!(u16::from(close.code), 1009);
    writing.abort();
}

#[tokio::test(start_paused = true)]
async fn an_app_that_reads_too_slowly_has_to_connect_again() {
    let server = Server::start();
    let mut app = server.in_front(65_536).await;
    let text = "x".repeat(60_000);
    let first = result::<Opened>("session.open").rev;
    let mut published = 0;
    for rev in first + 1.. {
        server.change(rev, &text);
        published += text.len();
        tokio::task::yield_now().await;
        if server.edge.front.sockets().is_empty() {
            break;
        }
        assert!(published < WAITING_BYTES + 1_048_576, "{published}");
    }
    assert!(published > WAITING_BYTES, "{published}");

    let (code, frames) = app.end().await;
    assert_eq!(code, 4008);
    // What arrived has no hole.
    assert!(!frames.is_empty());
    for (frame, prev) in frames.iter().zip(first..) {
        assert_eq!(frame["params"]["prev"], prev);
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_that_missed_what_is_forgotten_has_to_connect_again() {
    let server = Server::start();
    let mut app = server.in_front(4_096).await;
    let hello: HelloResult = result("hello");
    let change = |rev, removed| {
        let changed = SessionsChanged {
            rev,
            sessions: Vec::new(),
            removed,
        };
        server.core.publish(Change::Rows {
            changed,
            first_list: None,
        });
    };
    // More than the hub keeps for a socket, and the first one is known to nobody any more.
    let first = hello.sessions.rev + 1;
    change(first, vec![hello.sessions.sessions[0].id.clone()]);
    for rev in first + 1..first + 5_000 {
        change(rev, Vec::new());
    }
    server.core.forget();
    assert_eq!(app.end().await, (4008, Vec::new()));
}

#[tokio::test(start_paused = true)]
async fn when_the_bridge_ends_every_app_is_told() {
    let server = Server::start();
    let mut app = server.in_front(4_096).await;
    let mut fresh = server.connect(4_096).await;
    let changed = frames("bridge.changed.notification").remove(0);
    let BridgeChanged { bridge } = serde_json::from_value(changed["params"].clone()).unwrap();
    server.core.publish(Change::Bridge(bridge));

    let (took, (_, told, end)) =
        time(async { tokio::join!(server.sockets.close(), app.end(), fresh.end()) }).await;
    assert_eq!(told, (1001, vec![changed]));
    assert_eq!(end, (1001, Vec::new()));
    assert_eq!(took, Duration::ZERO);

    // Nobody waits for an app that does not answer.
    let server = Server::start();
    let _app = server.in_front(4_096).await;
    let (took, ()) = time(server.sockets.close()).await;
    assert_eq!(took, GOODBYE);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_answers_pings_stays() {
    let server = Server::start();
    let mut app = server.in_front(4_096).await;
    let start = Instant::now();
    for number in 1..=30 {
        let ping = app.0.next().await.unwrap().unwrap();
        assert!(matches!(ping, Frame::Ping(_)), "{ping:?}");
        assert_eq!(start.elapsed().as_secs(), 20 * number);
    }
    assert!(server.sees());

    let ping = Frame::Ping(b"abc".to_vec().into());
    app.0.send(ping).await.unwrap();
    let (took, pong) = time(app.0.next()).await;
    assert_eq!(pong.unwrap().unwrap(), Frame::Pong(b"abc".to_vec().into()));
    assert_eq!(took, Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_does_not_answer_is_not_in_front_and_then_gone() {
    let server = Server::start();
    let mut app = server.in_front(4_096).await;
    let mut lost = server.edge.front.lost();
    // It answers the first ping.
    let ping = app.0.next().await.unwrap().unwrap();
    assert!(matches!(ping, Frame::Ping(_)), "{ping:?}");
    let last = Instant::now();
    app.0.flush().await.unwrap();

    lost.recv().await.unwrap();
    assert_eq!(last.elapsed(), PING + PONG);
    assert!(!server.sees());
    assert_eq!(server.edge.front.sockets().len(), 1);
    // 40 seconds after the first ping that it did not answer.
    sleep_until(last + Duration::from_secs(59)).await;
    assert_eq!(server.edge.front.sockets().len(), 1);
    sleep(Duration::from_secs(2)).await;
    assert_eq!(server.edge.front.sockets(), []);
}

#[tokio::test(start_paused = true)]
async fn an_app_that_answers_late_has_to_say_that_it_is_in_front() {
    let server = Server::start();
    let mut app = server.in_front(4_096).await;
    let start = Instant::now();
    sleep(PING + PONG - Duration::from_millis(1)).await;
    assert!(server.sees());
    sleep(Duration::from_millis(2)).await;
    assert!(!server.sees());

    let ping = app.0.next().await.unwrap().unwrap();
    assert!(matches!(ping, Frame::Ping(_)), "{ping:?}");
    let state = json!({"id": 7, "method": "client.setState", "params": {"foreground": true}});
    assert_eq!(app.call(&state).await["result"], json!({}));
    assert!(server.sees());
    // It answers from here on.
    let ping = app.0.next().await.unwrap().unwrap();
    assert!(matches!(ping, Frame::Ping(_)), "{ping:?}");
    assert_eq!(start.elapsed().as_secs(), 40);
    app.0.flush().await.unwrap();
    sleep(PONG * 2).await;
    assert!(server.sees());
}

#[tokio::test(start_paused = true)]
async fn an_app_that_asks_a_lot_at_once_gets_every_answer() {
    let server = Server::start();
    let app = server.in_front(4_096).await;
    let held = server.core.hold();
    let mut open = frames("session.open.request").remove(0);
    let (mut write, mut read) = app.0.split();
    tokio::spawn(async move {
        for id in 0..200 {
            open["id"] = json!(id);
            write.send(Frame::text(open.to_string())).await.unwrap();
        }
    });
    // The bridge has read what it can hold.
    sleep(Duration::from_secs(1)).await;
    drop(held);
    for id in 0..200 {
        let Frame::Text(answer) = read.next().await.unwrap().unwrap() else {
            panic!("not an answer");
        };
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["id"], id);
    }
}
