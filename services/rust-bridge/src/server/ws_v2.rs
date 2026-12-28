//! The socket of the new apps, `GET /v2/rpc` (docs/bridge-protocol.md, section 1): it carries the
//! frames of `v2::Client`, and it ends connections that are of no use.

use super::pack::Packer;
use crate::v2::{Client, Edge, REQUEST_BYTES};
use axum::{
    extract::{
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::{header::HOST, HeaderMap},
    response::Response,
    Error,
};
use futures_util::{
    stream::{SplitSink, SplitStream},
    SinkExt, StreamExt,
};
use std::{collections::VecDeque, future::poll_fn, sync::Arc, task::ready, time::Duration};
use tokio::{
    select,
    sync::watch,
    time::{interval_at, sleep, sleep_until, timeout, Instant, MissedTickBehavior},
};
use tokio_tungstenite::tungstenite;

/// How long a socket waits for `hello`.
const HELLO: Duration = Duration::from_secs(10);
const PING: Duration = Duration::from_secs(20);
/// An app that answers a ping later than this has nothing on its screen.
const PONG: Duration = Duration::from_secs(5);
/// Pings in a row without an answer that end a connection.
const UNANSWERED: u32 = 2;
/// Bytes that may wait for an app that reads slowly.
const WAITING_BYTES: usize = 4 * 1_048_576;
/// How long a connection may take to end.
const GOODBYE: Duration = Duration::from_secs(3);

const SHUTTING_DOWN: (u16, &str) = (1001, "The bridge is shutting down.");
const BINARY: (u16, &str) = (1003, "Frames are text.");
const TOO_LARGE: (u16, &str) = (1009, "That frame is larger than limits.requestBytes.");
const NO_HELLO: (u16, &str) = (4001, "The first frame has to be hello.");
const TOO_SLOW: (u16, &str) = (4008, "Too many frames wait for this app.");

/// The sockets of all new apps.
#[derive(Clone)]
pub struct Sockets {
    edge: Arc<Edge>,
    /// True when they have to end. Each of them holds a receiver.
    ending: watch::Sender<bool>,
}

impl Sockets {
    pub fn new(edge: Arc<Edge>) -> Self {
        Self {
            edge,
            ending: watch::Sender::new(false),
        }
    }

    /// The handler of the route. The caller has checked the token.
    pub async fn open(
        State(sockets): State<Self>,
        headers: HeaderMap,
        upgrade: WebSocketUpgrade,
    ) -> Response {
        let host = headers.get(HOST).and_then(|host| host.to_str().ok());
        let host = host.map(without_port).map(str::to_string);
        let ending = sockets.ending.subscribe();
        upgrade
            .max_message_size(REQUEST_BYTES)
            .max_frame_size(REQUEST_BYTES)
            .on_upgrade(|socket| serve(socket, Client::at(sockets.edge, host), ending))
    }

    pub(crate) fn edge(&self) -> &Edge {
        &self.edge
    }

    /// Tells every app that the bridge shuts down. Returns when all of them are gone, or when it
    /// took too long.
    pub async fn close(&self) {
        self.ending.send_replace(true);
        if timeout(GOODBYE, self.ending.closed()).await.is_err() {
            eprintln!("not every app said goodbye in time");
        }
    }
}

async fn serve(socket: WebSocket, mut client: Client, mut ending: watch::Receiver<bool>) {
    let (sink, mut stream) = socket.split();
    let mut out = Out {
        sink,
        waiting: VecDeque::new(),
        bytes: 0,
        packer: None,
    };
    let start = Instant::now();
    let mut ping = interval_at(start + PING, PING);
    // After the computer slept, one ping is enough.
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut unanswered = 0;
    let mut late = None;

    let end = loop {
        select! {
            // What the bridge has to do comes before what an app wants from it.
            biased;
            Err(_) = out.flush() => break None,
            () = client.work() => {}
            _ = ending.wait_for(|ending| *ending) => break Some(SHUTTING_DOWN),
            () = sleep_until(start + HELLO), if !client.is_greeted() => break Some(NO_HELLO),
            _ = ping.tick() => {
                if unanswered == UNANSWERED {
                    break None;
                }
                unanswered += 1;
                late = Some(Instant::now() + PONG);
                out.ping();
            }
            () = sleep_until(late.unwrap_or(start)), if late.is_some() => {
                late = None;
                client.silent();
            }
            frame = stream.next(), if client.has_room() => match frame {
                Some(Ok(Message::Text(text))) => client.receive(&text),
                Some(Ok(Message::Pong(_))) => {
                    unanswered = 0;
                    late = None;
                }
                // The library answers it.
                Some(Ok(Message::Ping(_))) => {}
                Some(Ok(Message::Binary(_))) => break Some(BINARY),
                Some(Err(error)) if is_too_large(&error) => break Some(TOO_LARGE),
                Some(Ok(Message::Close(_)) | Err(_)) | None => break None,
            },
        }
        if client.is_packed() && out.packer.is_none() {
            out.packer = Some(Packer::new());
        }
        let frames = client.take_frames();
        if !frames.into_iter().all(|frame| out.push(frame)) {
            break None;
        }
        if out.bytes > WAITING_BYTES || client.is_lost() {
            // It gets the state when it connects again.
            out.waiting.clear();
            break Some(TOO_SLOW);
        }
    };
    // From here on the app follows nothing, and pushes go to its phone.
    drop(client);
    goodbye(out, stream, end).await;
}

/// `[::1]:8787` becomes `[::1]`.
fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
        _ => host,
    }
}

/// Ends the connection. The app reads why, unless it is gone.
async fn goodbye(mut out: Out, mut stream: SplitStream<WebSocket>, end: Option<(u16, &str)>) {
    let goodbye = async {
        if let Some((code, reason)) = end {
            eprintln!("closing the connection of an app ({code}): {reason}");
            let reason = reason.into();
            let close = Message::Close(Some(CloseFrame { code, reason }));
            out.waiting.push_back(close);
            if out.flush().await.is_err() {
                return;
            }
        }
        // A connection that ends with something unread can take the last frames along, so this waits
        // for the answer of the app.
        while let Some(Ok(_)) = stream.next().await {}
        if end == Some(TOO_LARGE) {
            // Nothing can be read any more.
            sleep(GOODBYE).await;
        }
    };
    // When it takes longer, the app is gone too.
    let _ = timeout(GOODBYE, goodbye).await;
}

/// Frames on their way to an app.
struct Out {
    sink: SplitSink<WebSocket, Message>,
    waiting: VecDeque<Message>,
    /// Bytes of the frames in `waiting`.
    bytes: usize,
    /// For an app that accepts packed frames.
    packer: Option<Packer>,
}

impl Out {
    /// False when it cannot be packed. The app could not read what comes after it.
    fn push(&mut self, frame: String) -> bool {
        let message = match &mut self.packer {
            Some(packer) => match packer.pack(&frame) {
                Ok(packed) => Message::binary(packed),
                Err(why) => {
                    eprintln!("bug: a frame was not packed: {why}");
                    return false;
                }
            },
            None => Message::text(frame),
        };
        self.bytes += size(&message);
        self.waiting.push_back(message);
        true
    }

    /// An app that reads slowly has to see it in time, so it goes in front.
    fn ping(&mut self) {
        self.waiting.push_front(Message::Ping(Default::default()));
    }

    /// Writes everything that waits. Dropping the future loses nothing.
    async fn flush(&mut self) -> Result<(), Error> {
        poll_fn(|cx| loop {
            if self.waiting.is_empty() {
                return self.sink.poll_flush_unpin(cx);
            }
            ready!(self.sink.poll_ready_unpin(cx))?;
            if let Some(message) = self.waiting.pop_front() {
                self.bytes -= size(&message);
                self.sink.start_send_unpin(message)?;
            }
        })
        .await
    }
}

/// Of a frame that carries something, not of a ping.
fn size(message: &Message) -> usize {
    match message {
        Message::Text(text) => text.len(),
        Message::Binary(bytes) => bytes.len(),
        _ => 0,
    }
}

fn is_too_large(error: &Error) -> bool {
    use tungstenite::{error::CapacityError, Error};
    let error = std::error::Error::source(error).and_then(|error| error.downcast_ref());
    matches!(
        error,
        Some(Error::Capacity(CapacityError::MessageTooLong { .. }))
    )
}

#[cfg(test)]
mod tests;
