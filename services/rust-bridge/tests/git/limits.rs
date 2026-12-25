//! Calls that do not come to an end by themselves.

use super::*;
use std::{
    io::Read,
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};
use tokio::{
    sync::oneshot,
    time::{self, Instant},
};

/// A pipe with a name. A program that opens it tells the test that it has come this far.
struct Signal(oneshot::Receiver<()>);

impl Signal {
    /// It arrives when nobody holds the pipe open for writing any more.
    fn new(pipe: &Path) -> Self {
        make_pipe(pipe);
        let (send, receive) = oneshot::channel();
        let pipe = pipe.to_path_buf();
        thread::spawn(move || {
            let _ = fs::File::open(pipe).unwrap().read_to_end(&mut Vec::new());
            let _ = send.send(());
        });
        Self(receive)
    }

    async fn arrives(self) {
        time::timeout(Duration::from_secs(20), self.0)
            .await
            .unwrap()
            .unwrap();
    }
}

fn make_pipe(pipe: &Path) {
    assert!(Command::new("mkfifo").arg(pipe).status().unwrap().success());
}

/// The clock jumps ahead while a program hangs.
async fn pass(seconds: u64) {
    time::pause();
    time::advance(Duration::from_secs(seconds)).await;
    time::resume();
}

impl Place {
    /// `a.txt` is staged, and Git runs `script` before it commits.
    fn with_hook(script: &str) -> Self {
        let place = Self::with(&["a.txt"]);
        place.write("a.txt", "x\n");
        place.git(&["add", "a.txt"]);
        place.hook("pre-commit", script);
        place
    }

    fn signal(&self, name: &str) -> Signal {
        Signal::new(&self.root.join(name))
    }

    /// Lets a script go on that reads the pipe `name`.
    fn lets_go_on(&self, name: &str) {
        let pipe = self.root.join(name);
        thread::spawn(move || fs::write(pipe, ""));
    }
}

#[tokio::test]
async fn a_hook_that_hangs_ends_with_all_that_it_started() {
    // All of them hold `ended` open, and none listens to a polite request.
    let place =
        Place::with_hook("trap '' TERM; exec 3>../ended; sleep 1000 & : >../hangs; sleep 1000");
    let (hangs, ended) = (place.signal("hangs"), place.signal("ended"));
    let rules = place.rules();
    let commit = tokio::spawn(async move { git::commit(&rules, "app", "two").await.unwrap() });
    hangs.arrives().await;
    pass(30).await;
    let commit = commit.await.unwrap();
    assert!(!commit.committed);
    assert_eq!((commit.output.code, commit.output.timed_out), (None, true));
    ended.arrives().await;
    assert_eq!(place.git(&["log", "--format=%s"]), "one");
}

#[tokio::test]
async fn a_question_that_takes_too_long_is_an_error() {
    let place = Place::with(&["a.txt"]);
    let hangs = place.signal("hangs");
    write_script(&place.root.join("monitor"), ": >../hangs; sleep 1000");
    place.git(&["config", "core.fsmonitor", "../monitor"]);
    let rules = place.rules();
    let status = tokio::spawn(async move { git::status(&rules, "app").await });
    hangs.arrives().await;
    pass(30).await;
    let error = failed(status.await.unwrap(), ErrorCode::Timeout);
    assert_eq!(error.message, "Git did not finish in 30 seconds.");
    assert_eq!(error.data.timeout_ms, Some(30_000));
}

/// A server that takes a connection and says nothing.
fn silent_server() -> (String, oneshot::Receiver<TcpStream>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/app.git", server.local_addr().unwrap());
    let (send, receive) = oneshot::channel();
    thread::spawn(move || send.send(server.accept().unwrap().0));
    (url, receive)
}

#[tokio::test]
async fn a_remote_that_does_not_answer_has_120_seconds() {
    let place = Place::with(&["a.txt"]);
    let (url, called) = silent_server();
    place.git(&["remote", "add", "origin", &url]);
    let rules = place.rules();
    let started = Instant::now();
    let fetch = tokio::spawn(async move { git::fetch(&rules, "app").await.unwrap() });
    let _connection = called.await.unwrap();
    // From here on, the clock jumps to the next limit whenever nothing else happens.
    time::pause();
    let fetch = fetch.await.unwrap();
    assert!(!fetch.fetched && fetch.output.timed_out);
    assert_eq!(started.elapsed().as_secs() / 10, 12);
}

#[tokio::test]
async fn a_clone_that_hangs_leaves_no_folder() {
    let place = Place::new();
    let (url, called) = silent_server();
    let rules = place.rules();
    let clone = tokio::spawn(async move { git::clone(&rules, &url, None, "copy").await.unwrap() });
    let _connection = called.await.unwrap();
    assert!(place.root.join("copy").exists());
    pass(120).await;
    let clone = clone.await.unwrap();
    assert!(!clone.cloned && clone.output.timed_out);
    assert!(!place.root.join("copy").exists());
}

#[tokio::test]
async fn a_commit_goes_on_when_the_phone_goes_away() {
    let place = Place::with_hook(": >../begins; cat ../go_on");
    place.hook("post-commit", ": >../ends");
    let (begins, ends) = (place.signal("begins"), place.signal("ends"));
    make_pipe(&place.root.join("go_on"));
    let rules = place.rules();
    let commit = tokio::spawn(async move { git::commit(&rules, "app", "two").await });
    begins.arrives().await;
    commit.abort();
    assert!(commit.await.unwrap_err().is_cancelled());
    place.lets_go_on("go_on");
    ends.arrives().await;
    assert_eq!(place.git(&["log", "--format=%s"]), "two\none");
}

/// Git starts its own cleaning in the background, and so do hooks.
#[tokio::test]
async fn a_program_in_the_background_neither_holds_the_answer_nor_ends() {
    let place = Place::with_hook("{ cat ../go_on; : >../ends; } &");
    let ends = place.signal("ends");
    make_pipe(&place.root.join("go_on"));
    let rules = place.rules();
    let commit = git::commit(&rules, "app", "two");
    let commit = time::timeout(Duration::from_secs(20), commit)
        .await
        .unwrap();
    went_well(&commit.unwrap().output);
    place.lets_go_on("go_on");
    ends.arrives().await;
}
