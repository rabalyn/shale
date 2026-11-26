//! The embedded Matrix client (CHAT, ADR-0045): the one place where an async runtime lives.
//!
//! Shale has no async code anywhere else (ADR-0006), but `matrix-sdk` is async through and through. So
//! the whole client runs on **one background thread** with a tokio runtime of its own; the window never
//! touches it. The two sides talk through channels, the way `jobs.rs` hands results to the window:
//!
//! - UI to thread: [`MatrixHandle::send`] puts a [`Command`] on an unbounded channel (it never blocks).
//! - Thread to UI: the thread puts an [`Event`] on a std channel and calls the `notify` function it was
//!   started with (the window passes one that requests a repaint); the window collects them in its frame
//!   the way it polls a `jobs::spawn` receiver (a `try_recv` next to `recv_timeout`, with the Chat view, #761).
//!
//! Sign-in, sync, timelines, verification and sending (#759 to #762) join as more variants of [`Command`] and
//! [`Event`]. A command that carries a secret (a password, an access token, a recovery key) gets a `Debug`
//! that prints no value (CHAT-005), because commands and events are `Debug`.
//!
//! The runtime is a **current-thread** one: the client's work is waiting for the network, and a second
//! worker thread would break "one thread" (CHAT-003) for nothing; `matrix-sdk` spawns its own tasks onto
//! whatever runtime it runs on.

pub mod cli;
#[cfg(test)]
mod tests;

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// What the window asks the Matrix thread to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Build a client for a server (a server name like `matrix.org`, or the address of a homeserver) and
    /// report the Matrix versions it speaks: [`Event::ServerVersions`] or [`Event::Failed`].
    ServerVersions { server: String },
}

/// What the Matrix thread tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The answer to [`Command::ServerVersions`]: the versions as the server names them (`v1.5`), oldest first.
    ServerVersions { server: String, versions: Vec<String> },
    /// A command did not work: which one and why, in words.
    Failed { command: &'static str, message: String },
}

impl Command {
    /// The name of a command in messages.
    fn name(&self) -> &'static str {
        match self {
            Command::ServerVersions { .. } => "server versions",
        }
    }
}

/// What travels to the thread: a command, or the end.
enum Input {
    Command(Command),
    Shutdown,
}

/// The window's side of the Matrix thread. Dropping it ends the thread (CHAT-004).
pub struct MatrixHandle {
    input: UnboundedSender<Input>,
    events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl MatrixHandle {
    /// Start the Matrix thread. `notify` is called from that thread after each event is queued (the window
    /// passes a repaint request). An error says why the thread or its runtime could not start.
    pub fn spawn(notify: impl Fn() + Send + Sync + 'static) -> Result<MatrixHandle, String> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| format!("the Matrix runtime did not start: {e}"))?;
        let (input, commands) = unbounded_channel();
        let (events_out, events) = channel();
        let thread = std::thread::Builder::new().name("shale-matrix".into()).spawn(move || runtime.block_on(serve(commands, events_out, Arc::new(notify)))).map_err(|e| format!("the Matrix thread did not start: {e}"))?;
        Ok(MatrixHandle { input, events, thread: Some(thread) })
    }

    /// Queue a command. It never blocks; a command sent after the thread has ended is dropped.
    pub fn send(&self, command: Command) {
        let _ = self.input.send(Input::Command(command));
    }

    /// The next event, waiting at most `timeout` (the way a program without a window waits for an answer).
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }
}

impl Drop for MatrixHandle {
    fn drop(&mut self) {
        let _ = self.input.send(Input::Shutdown);
        if let Some(thread) = self.thread.take() {
            // a thread that panicked has nothing more to say; the join only waits for the end
            let _ = thread.join();
        }
    }
}

/// How the thread tells the window that an event is waiting.
type Notify = Arc<dyn Fn() + Send + Sync>;

/// The loop of the Matrix thread: every command runs as a task of its own, so a slow request never holds
/// up the next command. It ends on [`Input::Shutdown`] (or when the handle is gone), and ending the runtime
/// cancels the tasks still running.
async fn serve(mut commands: UnboundedReceiver<Input>, events: Sender<Event>, notify: Notify) {
    while let Some(Input::Command(command)) = commands.recv().await {
        let (events, notify) = (events.clone(), notify.clone());
        tokio::spawn(async move {
            let event = run(command).await;
            // the window may be gone already: nobody is left to tell
            let _ = events.send(event);
            notify();
        });
    }
}

/// One command to its event.
async fn run(command: Command) -> Event {
    let name = command.name();
    match command {
        Command::ServerVersions { server } => match server_versions(&server).await {
            Ok(versions) => Event::ServerVersions { server, versions },
            Err(message) => Event::Failed { command: name, message },
        },
    }
}

/// The Matrix versions a server speaks, found with a client that keeps nothing (no store, no account).
async fn server_versions(server: &str) -> Result<Vec<String>, String> {
    let client = matrix_sdk::Client::builder().server_name_or_homeserver_url(server).build().await.map_err(|e| e.to_string())?;
    let versions = client.server_versions().await.map_err(|e| e.to_string())?;
    Ok(versions.iter().map(|v| v.as_str().map_or_else(|| format!("{v:?}"), str::to_string)).collect())
}
