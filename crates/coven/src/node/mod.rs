//! `coven gather --serve`: the devnet, with a front end.
//!
//! The same devnet that `coven gather` prints runs here too, and a small web
//! server on your own machine lets a browser watch it and use it: send coins
//! and tokens, make wallets, rotate vote keys, read the moon.
//!
//! ```text
//!   browser ── GET /api/state ─────► snapshot of everything (JSON)
//!           ◄─ GET /api/events ───── "something changed" pings (SSE)
//!           ── POST /api/send?… ───► queue a transaction (see actions.rs)
//! ```
//!
//! Files: `http.rs` (the protocol), `json.rs` (writing JSON), `state.rs`
//! (the node and its snapshot), `actions.rs` (what buttons do), `assets.rs`
//! (the web page itself).
//!
//! Dev notes:
//! - **One thread owns the chain.** The node thread holds the `Node` (and so
//!   every key) and does two things: play a slot when the clock says so, and
//!   run "jobs" that connection threads send it ("give me a snapshot",
//!   "queue this transfer"). No locks around chain state, nothing half
//!   updated, and the signing keys never need to be shared between threads
//!   (they are not `Send`, so this is also the only shape that compiles).
//! - **Pings, not diffs.** The event stream only says "version N exists"; the
//!   page then fetches the full snapshot. Simple to get right, and it heals
//!   itself after a dropped connection.
//! - **Local only.** Binds `127.0.0.1`, checks `Host` and `Origin` (see
//!   `http.rs`). The devnet holds every account's key, so never expose it.
//! - The terminal log keeps printing while serving, so the two views agree.

mod actions;
pub use actions::{parse_address, parse_coins, parse_sabbat};
mod assets;
mod http;
mod json;
mod state;

use crate::gather::emit;
use crate::Result;
use coven_chain::{Config, Devnet};
use http::{Refused, Request};
use json::Obj;
use state::Node;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::spawn;
use std::time::{Duration, Instant};

// ── Settings ────────────────────────────────────────────────────────────
/// Port used when `--port` is not given.
pub const DEFAULT_PORT: u16 = 7878;
/// Most browser connections at once (each takes a thread).
const MAX_CONNECTIONS: usize = 64;
/// How often an idle event stream says it is still alive.
const HEARTBEAT: Duration = Duration::from_secs(15);
/// How long a write to a browser may take before we give up on it.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

pub struct Options {
    pub port: u16,
    pub pace_ms: u64,
    /// Slots to play on its own before waiting (`None` = keep going).
    pub limit: Option<u64>,
    pub quiet: bool,
}

/// Work for the node thread.
type Job = Box<dyn FnOnce(&mut Node) + Send>;

struct Shared {
    jobs: mpsc::Sender<Job>,
    /// The node's version, published after every change (see `events`).
    version: Mutex<u64>,
    changed: Condvar,
    port: u16,
    connections: AtomicUsize,
}

impl Shared {
    /// Runs `job` on the node thread and waits for its answer. `None` if the
    /// node thread has stopped.
    fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Node) -> T + Send + 'static,
    ) -> Option<T> {
        let (reply, answer) = mpsc::channel();
        let job: Job = Box::new(move |node| {
            let _ = reply.send(job(node));
        });
        self.jobs.send(job).ok()?;
        answer.recv().ok()
    }

    fn version(&self) -> MutexGuard<'_, u64> {
        self.version.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, version: u64) {
        *self.version() = version;
        self.changed.notify_all();
    }
}

pub fn serve(config: &Config, options: Options) -> Result<ExitCode> {
    let listener = TcpListener::bind(("127.0.0.1", options.port)).map_err(|e| {
        format!(
            "could not listen on 127.0.0.1:{} ({e}); try `--port 0` to pick a free port",
            options.port
        )
    })?;
    let port = listener.local_addr()?.port();

    let (jobs, queue) = mpsc::channel::<Job>();
    let shared = Arc::new(Shared {
        jobs,
        version: Mutex::new(0),
        changed: Condvar::new(),
        port,
        connections: AtomicUsize::new(0),
    });

    // The node is built on its own thread, because that thread keeps it for good.
    let (started, banner) = mpsc::channel::<std::result::Result<String, String>>();
    let (config_copy, publisher) = (config.clone(), Arc::clone(&shared));
    spawn(move || run_node(&config_copy, &options, &queue, &publisher, &started));
    let banner = banner.recv().map_err(|_| "the node thread stopped")??;

    // The banner comes first, then the address to open (tests read this line).
    emit(&banner);
    emit(&format!("coven gather: open http://127.0.0.1:{port}\n"));

    for stream in listener.incoming().flatten() {
        if shared.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            shared.connections.fetch_sub(1, Ordering::SeqCst);
            continue; // drop it: the browser will retry
        }
        let shared = Arc::clone(&shared);
        spawn(move || {
            connection(stream, &shared);
            shared.connections.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(ExitCode::SUCCESS)
}

// ── The node thread ─────────────────────────────────────────────────────
/// Owns the chain: plays slots on the clock and runs jobs as they arrive.
fn run_node(
    config: &Config,
    options: &Options,
    queue: &mpsc::Receiver<Job>,
    shared: &Shared,
    started: &mpsc::Sender<std::result::Result<String, String>>,
) {
    let net = match Devnet::new(config) {
        Ok(net) => net,
        Err(e) => {
            let _ = started.send(Err(e.to_string()));
            return;
        }
    };
    let mut node = Node::new(net, options.quiet, options.pace_ms, options.limit);
    let _ = started.send(Ok(node.banner(config)));
    shared.publish(node.version);

    let mut printing = true;
    let mut next_slot = Instant::now() + Duration::from_millis(node.pace_ms);
    loop {
        let wait = next_slot.saturating_duration_since(Instant::now());
        match queue.recv_timeout(wait) {
            Ok(job) => job(&mut node),
            Err(RecvTimeoutError::Timeout) => {
                if node.should_play() {
                    node.step();
                }
                next_slot = Instant::now() + Duration::from_millis(node.pace_ms);
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
        shared.publish(node.version);
        for line in node.take_outbox() {
            if printing && !emit(&line) {
                printing = false; // stdout is gone; keep serving quietly
            }
        }
    }
}

// ── One browser connection ──────────────────────────────────────────────
fn connection(mut stream: TcpStream, shared: &Shared) {
    // Failing to set a timeout only means a stuck client lingers longer.
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let request = match http::read_request(&stream, shared.port) {
        Ok(request) => request,
        Err(Refused::Bad(why)) => {
            let _ = http::respond(&mut stream, 400, "text/plain", why.as_bytes());
            return;
        }
        Err(Refused::Forbidden(why)) => {
            let _ = http::respond(&mut stream, 403, "text/plain", why.as_bytes());
            return;
        }
    };
    // A write error just means the browser went away.
    let _ = route(&mut stream, shared, &request);
}

fn route(stream: &mut TcpStream, shared: &Shared, request: &Request) -> std::io::Result<()> {
    if request.method != "GET" && request.method != "POST" {
        return http::respond(stream, 405, "text/plain", b"GET or POST only");
    }
    let json = "application/json";
    let stopped =
        |stream: &mut TcpStream| http::respond(stream, 500, "text/plain", b"the node has stopped");
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/state") => match shared.ask(|node| node.snapshot()) {
            Some(body) => http::respond(stream, 200, json, body.as_bytes()),
            None => stopped(stream),
        },
        ("GET", "/api/events") => events(stream, shared),
        (_, path) if path.starts_with("/api/") => {
            let request = request.clone();
            match shared.ask(move |node| actions::handle(node, &request)) {
                Some(Some(Ok(body))) => http::respond(stream, 200, json, body.as_bytes()),
                Some(Some(Err(message))) => {
                    let body = Obj::new().flag("ok", false).str("error", &message).finish();
                    http::respond(stream, 400, json, body.as_bytes())
                }
                Some(None) => http::respond(stream, 404, "text/plain", b"no such call"),
                None => stopped(stream),
            }
        }
        ("GET", path) => match assets::find(path) {
            Some((kind, bytes)) => http::respond(stream, 200, kind, bytes),
            None => http::respond(stream, 404, "text/plain", b"not found"),
        },
        _ => http::respond(stream, 405, "text/plain", b"GET only"),
    }
}

/// Server-sent events: a ping whenever the node's version changes.
fn events(stream: &mut TcpStream, shared: &Shared) -> std::io::Result<()> {
    http::start_event_stream(stream)?;
    let mut seen = 0;
    loop {
        let version = {
            let guard = shared.version();
            let (guard, _) = shared
                .changed
                .wait_timeout_while(guard, HEARTBEAT, |version| *version == seen)
                .unwrap_or_else(PoisonError::into_inner);
            *guard
        };
        if version == seen {
            stream.write_all(b": still here\n\n")?;
        } else {
            seen = version;
            write!(stream, "event: tick\ndata: {version}\n\n")?;
        }
        stream.flush()?;
    }
}
