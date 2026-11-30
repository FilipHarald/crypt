//! Running what a hook or an action names: a command on this Mac, a POST to a loopback URL, or a
//! prompt to an OpenCode session on this Mac. Shared by hooks (mail coming in) and actions (a press
//! in the app). Each run carries a key that is the same every time the same thing is tried again,
//! so a retry never acts twice where the other end can tell (an Idempotency-Key header; OpenCode's
//! prompt id), and is never tried again where it can't (a command that started).

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use zeroize::Zeroizing;

/// The longest a command may run.
const MINUTE: Duration = Duration::from_secs(60);
/// How long a command's output is read after the command itself ended: something it started and
/// left running may hold the pipes open, and what it wrote before it went is still there.
const DRAIN: Duration = Duration::from_secs(1);
/// How long a POST or an OpenCode call may take.
const WAIT: Duration = Duration::from_secs(30);
/// The most of a command's stdout or stderr that is kept; more is read and dropped, so a command
/// that says a lot never waits on a full pipe.
const OUTPUT: usize = 64 * 1024;

/// What to run, as the files write it: {"command":[…]}, {"url":"…"} or {"opencode":{…}}.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    /// A program and its arguments; the first is an absolute path.
    Command(Vec<String>),
    /// An http URL on this Mac (127.0.0.1 or [::1]).
    Url(String),
    /// A session of the OpenCode running on this Mac: its id, or "new" for a new one each time.
    Opencode(OpenCodeTarget),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenCodeTarget {
    pub session: String,
    /// Words put before the message, as the person's instruction to the session.
    #[serde(default)]
    pub prompt: Option<String>,
}

/// How one run went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It ran: one line saying how (a command's exit, the URL's status, the session it went to).
    Done(String),
    /// It ran and didn't do it, or may have: never tried again by itself.
    Failed(String),
    /// It provably never reached the other end (nothing listening, the program couldn't start,
    /// OpenCode not running): safe to try again later.
    NotDelivered(String),
}

/// Whether a target can run as written: Err is one sentence saying what's wrong.
pub fn check(target: &Target) -> Result<(), String> {
    match target {
        Target::Command(parts) => {
            let Some(program) = parts.first() else {
                return Err("A command needs its program's full path first.".to_owned());
            };
            if parts.len() > 64 {
                return Err("A command has at most 64 parts.".to_owned());
            }
            if parts.iter().any(|part| part.chars().count() > 4096) {
                return Err("A command's parts are at most 4096 characters.".to_owned());
            }
            if !std::path::Path::new(program).is_absolute() {
                return Err("A command needs its program's full path first.".to_owned());
            }
            Ok(())
        }
        Target::Url(url) => {
            let parsed = reqwest::Url::parse(url);
            let loopback = url.chars().count() <= 2000
                && parsed.is_ok_and(|parsed| {
                    parsed.scheme() == "http"
                        && parsed.username().is_empty()
                        && parsed.password().is_none()
                        && matches!(parsed.host_str(), Some("127.0.0.1" | "[::1]"))
                });
            if !loopback {
                return Err("A URL must be http on this Mac (127.0.0.1).".to_owned());
            }
            Ok(())
        }
        Target::Opencode(target) => {
            if !session_ok(&target.session) {
                return Err("An OpenCode session is its id (ses_…) or \"new\".".to_owned());
            }
            if target.prompt.as_ref().is_some_and(|prompt| prompt.chars().count() > 4000) {
                return Err("An OpenCode prompt is at most 4000 characters.".to_owned());
            }
            Ok(())
        }
    }
}

/// Whether a session is one to send to: its id, or "new".
fn session_ok(session: &str) -> bool {
    session == "new"
        || (session.len() >= 4
            && session.len() <= 128
            && session.starts_with("ses")
            && session.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
}

/// Runs `target` once. `payload` is the JSON a command reads on stdin and a URL gets as its body;
/// `text` is what an OpenCode session is told; `key` names this one attempt's work, the same on a
/// retry.
pub async fn run(target: &Target, payload: &Value, text: &str, key: &str) -> Outcome {
    if let Err(problem) = check(target) {
        return Outcome::Failed(problem);
    }
    match target {
        Target::Command(parts) => command(parts, payload, key).await,
        Target::Url(link) => url(link, payload, key).await,
        Target::Opencode(session) => opencode(session, text, key).await,
    }
}

/// Runs a program as written: the payload and a newline on stdin, then its exit and its first line
/// of output.
async fn command(parts: &[String], payload: &Value, key: &str) -> Outcome {
    let mut program = tokio::process::Command::new(&parts[0]);
    program
        .args(&parts[1..])
        .env("INBOX_RUN_KEY", key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(home) = std::env::var_os("HOME") {
        program.current_dir(home);
    }
    let mut child = match program.spawn() {
        Ok(child) => child,
        Err(e) => return Outcome::NotDelivered(format!("It couldn't start: {:?}.", e.kind())),
    };
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let bytes = serde_json::to_vec(payload).unwrap_or_default();
    // Written, then closed: a program that reads to the end of its input must see the end.
    let feed = async move {
        if let Some(mut stdin) = stdin {
            let _written = stdin.write_all(&bytes).await;
            let _newline = stdin.write_all(b"\n").await;
            drop(stdin);
        }
    };
    let out = Arc::new(Mutex::new(Vec::new()));
    let err = Arc::new(Mutex::new(Vec::new()));
    // Read the output while the command runs, so one that says a lot never waits on a full pipe.
    let mut reading = {
        let (out, err) = (Arc::clone(&out), Arc::clone(&err));
        tokio::spawn(async move {
            tokio::join!(feed, capture(stdout, out), capture(stderr, err));
        })
    };
    // The command's own exit ends the run: something it started and left running may hold its
    // pipes open for ever, so they are read for a moment after it goes, then let go, not killed.
    let status = match tokio::time::timeout(MINUTE, child.wait()).await {
        Ok(status) => {
            if tokio::time::timeout(DRAIN, &mut reading).await.is_err() {
                reading.abort();
                let _stopped = reading.await;
            }
            status.ok()
        }
        Err(_) => {
            let _killed = child.kill().await;
            reading.abort();
            return Outcome::Failed("It didn't finish within a minute.".to_owned());
        }
    };
    let out = out.lock().unwrap_or_else(|e| e.into_inner());
    let err = err.lock().unwrap_or_else(|e| e.into_inner());
    let out = String::from_utf8_lossy(&out);
    match status.and_then(|status| status.code()) {
        Some(0) => Outcome::Done(first_line(&out, 200).map_or_else(|| "Ran.".to_owned(), |said| format!("Ran: {said}"))),
        Some(code) => {
            let err = String::from_utf8_lossy(&err);
            Outcome::Failed(first_line(&err, 200).map_or_else(|| format!("It exited with {code}."), |said| format!("It exited with {code}. {said}")))
        }
        None => Outcome::Failed("It was stopped.".to_owned()),
    }
}

/// Reads a pipe into `out`, up to the cap; the rest is read and dropped.
async fn capture<R: AsyncRead + Unpin>(pipe: Option<R>, out: Arc<Mutex<Vec<u8>>>) {
    let Some(mut pipe) = pipe else { return };
    let mut buf = [0u8; 8192];
    loop {
        match pipe.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
                let room = OUTPUT.saturating_sub(out.len());
                out.extend_from_slice(&buf[..n.min(room)]);
            }
        }
    }
}

/// The first line of `text` that has anything in it, trimmed, at most `most` characters.
fn first_line(text: &str, most: usize) -> Option<String> {
    text.lines().map(str::trim).find(|line| !line.is_empty()).map(|line| line.chars().take(most).collect())
}

/// POSTs the payload to a URL on this Mac, with the attempt's key in both headers a service can
/// read it in.
async fn url(url: &str, payload: &Value, key: &str) -> Outcome {
    let Some(http) = http() else {
        return Outcome::NotDelivered("The request failed.".to_owned());
    };
    let bytes = serde_json::to_vec(payload).unwrap_or_default();
    let answer = http
        .post(url)
        // A hash of the key: the same on a retry, and a header value whatever a hook is called.
        .header("Idempotency-Key", derived(key, "url"))
        .header("X-Inbox-Run", derived(key, "url"))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(bytes)
        .send()
        .await;
    match answer {
        Ok(answer) if answer.status().is_success() => Outcome::Done(format!("Answered {}.", answer.status().as_u16())),
        Ok(answer) => Outcome::Failed(format!("It answered {}.", answer.status().as_u16())),
        Err(e) if e.is_connect() => Outcome::NotDelivered(format!("Nothing answered at {url}.")),
        Err(e) if e.is_timeout() => Outcome::Failed("It didn't answer in time.".to_owned()),
        Err(_) => Outcome::Failed("The request failed.".to_owned()),
    }
}

/// Sends the prompt to an OpenCode session on this Mac, making one first when asked to: the same
/// key names the same session and the same prompt, so a retry adds nothing.
async fn opencode(target: &OpenCodeTarget, text: &str, key: &str) -> Outcome {
    // Read again on every run: a restarted OpenCode has a new address and password.
    let Some((base, password)) = local() else {
        return Outcome::NotDelivered("OpenCode isn't running on this Mac.".to_owned());
    };
    let Some(http) = http() else {
        return Outcome::NotDelivered("OpenCode didn't answer.".to_owned());
    };
    let session = if target.session == "new" {
        let body = serde_json::json!({"id": derived(key, "session"), "title": first_line(text, 80).unwrap_or_default()});
        let created = match call(http, &base, &password, "/api/session", &body, None).await {
            Ok(created) => created,
            Err(outcome) => return outcome,
        };
        let bytes = match created.bytes().await {
            Ok(bytes) => bytes,
            Err(_) => return Outcome::NotDelivered("OpenCode didn't answer.".to_owned()),
        };
        let unread = || Outcome::Failed("OpenCode gave an answer that couldn't be read.".to_owned());
        let Ok(created) = serde_json::from_slice::<Created>(&bytes) else { return unread() };
        if created.data.id.is_empty() {
            return unread();
        }
        created.data.id
    } else {
        target.session.clone()
    };
    let body = serde_json::json!({"id": derived(key, "prompt"), "text": text, "delivery": "queue"});
    match call(http, &base, &password, &format!("/api/session/{session}/prompt"), &body, Some(&session)).await {
        Ok(_) => Outcome::Done(format!("Sent to the OpenCode session {session}.")),
        Err(outcome) => outcome,
    }
}

/// The answer to making a session: its id.
#[derive(Deserialize)]
struct Created {
    data: Opened,
}

#[derive(Deserialize)]
struct Opened {
    id: String,
}

/// One call to OpenCode's API, with the client's password: the statuses this file tells apart, and
/// only an answer to read comes back.
async fn call(http: &reqwest::Client, base: &str, password: &str, path: &str, body: &Value, session: Option<&str>) -> Result<reqwest::Response, Outcome> {
    let bytes = serde_json::to_vec(body).unwrap_or_default();
    let answer = http
        .post(format!("{base}{path}"))
        .basic_auth("opencode", Some(password))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(bytes)
        .send()
        .await;
    let answer = match answer {
        Ok(answer) => answer,
        Err(e) if e.is_timeout() => return Err(Outcome::NotDelivered("OpenCode had a problem (no answer).".to_owned())),
        Err(_) => return Err(Outcome::NotDelivered("OpenCode didn't answer.".to_owned())),
    };
    let status = answer.status().as_u16();
    if status == 404
        && let Some(session) = session
    {
        return Err(Outcome::Failed(format!("OpenCode has no session {session}.")));
    }
    match status {
        200..=299 => Ok(answer),
        500..=599 => Err(Outcome::NotDelivered(format!("OpenCode had a problem ({status})."))),
        _ => Err(Outcome::Failed(format!("OpenCode refused it ({status})."))),
    }
}

/// The id an attempt names its work by: "inbox_" and the first 26 hex characters of SHA-256 over
/// the work and the key, so the same key names the same work after a restart.
fn derived(key: &str, what: &str) -> String {
    use std::fmt::Write as _;
    let digest = ring::digest::digest(&ring::digest::SHA256, format!("{what}:{key}").as_bytes());
    let mut id = String::with_capacity(32);
    id.push_str("inbox_");
    for byte in &digest.as_ref()[..13] {
        let _ignored = write!(id, "{byte:02x}");
    }
    id
}

/// The one client URL and OpenCode calls go through: this Mac only, no proxy, no redirects (one
/// would carry the key and the password where they weren't meant to go), and a deadline.
fn http() -> Option<&'static reqwest::Client> {
    static HTTP: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(WAIT)
            .user_agent("Inbox")
            .build()
            .ok()
    })
    .as_ref()
}

/// Only https, or http to this Mac or the tailnet: the password goes with every call.
fn allowed(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if !u.username().is_empty() || u.password().is_some() || u.host().is_none() {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    match u.scheme() {
        "https" => true,
        "http" => match host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(v4)) => {
                let [a, b, ..] = v4.octets();
                v4.is_loopback() || (a == 100 && (64..128).contains(&b))
            }
            Ok(std::net::IpAddr::V6(v6)) => v6.is_loopback(),
            Err(_) => {
                let h = host.to_ascii_lowercase();
                h == "localhost" || h.ends_with(".ts.net")
            }
        },
        _ => false,
    }
}

/// OpenCode's own service registration on this Mac: where it listens and the password it made.
/// The installed version writes {"id","version","url","pid","password"} to
/// $XDG_STATE_HOME/opencode/service.json (~/.local/state by default), and a named runtime's to
/// service-<name>.json beside it. Read again at every run, never kept.
#[cfg(not(target_os = "windows"))]
fn local() -> Option<(String, Zeroizing<String>)> {
    #[derive(serde::Deserialize)]
    struct Registration {
        url: String,
        password: String,
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("state"))
        })?;
    let dir = state.join("opencode");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("service") && n.ends_with(".json"))
        })
        .collect();
    names.sort();
    // service.json is the default runtime's; a named runtime's comes after it.
    if let Some(i) = names
        .iter()
        .position(|p| p.file_name().is_some_and(|n| n == "service.json"))
    {
        let first = names.remove(i);
        names.insert(0, first);
    }
    for p in names {
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        let Ok(r) = serde_json::from_str::<Registration>(&text) else {
            continue;
        };
        if allowed(&r.url) {
            return Some((
                r.url.trim_end_matches('/').to_owned(),
                Zeroizing::new(r.password),
            ));
        }
    }
    None
}

/// OpenCode's own service registration on this PC: where it listens and the password it made.
/// Its installed version writes {"id","version","url","pid","password"} to
/// %USERPROFILE%\.local\state\opencode\service.json, and a named runtime's to
/// service-<name>.json beside it; %XDG_STATE_HOME% and %LOCALAPPDATA% are looked in too. Read
/// again at every run, never kept.
#[cfg(target_os = "windows")]
fn local() -> Option<(String, Zeroizing<String>)> {
    #[derive(serde::Deserialize)]
    struct Registration {
        url: String,
        password: String,
    }
    // A folder from an environment variable: unset or empty is none.
    fn folder(name: &str) -> Option<PathBuf> {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
    let mut dirs = Vec::new();
    if let Some(state) = folder("XDG_STATE_HOME") {
        dirs.push(state.join("opencode"));
    }
    if let Some(home) = folder("USERPROFILE").or_else(|| folder("HOME")) {
        dirs.push(home.join(".local").join("state").join("opencode"));
    }
    if let Some(local_app_data) = folder("LOCALAPPDATA") {
        dirs.push(local_app_data.join("opencode").join("state"));
        dirs.push(local_app_data.join("opencode"));
    }
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("service") && n.ends_with(".json"))
            })
            .collect();
        names.sort();
        // service.json is the default runtime's; a named runtime's comes after it.
        if let Some(i) = names
            .iter()
            .position(|p| p.file_name().is_some_and(|n| n == "service.json"))
        {
            let first = names.remove(i);
            names.insert(0, first);
        }
        for p in names {
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let Ok(r) = serde_json::from_str::<Registration>(&text) else {
                continue;
            };
            if allowed(&r.url) {
                return Some((
                    r.url.trim_end_matches('/').to_owned(),
                    Zeroizing::new(r.password),
                ));
            }
        }
    }
    None
}
