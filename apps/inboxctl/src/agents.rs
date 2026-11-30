//! The person's own agents through the running service: `mcp` (MCP over stdio, for an agent to
//! start as its server), `tool` (one of its tools from a shell, as the client "inboxctl", held to
//! that client's tier like any other) and `agents`, what each client that connected may do.
//! Allowing a client to send or to change the setup is this computer's person's: the app's
//! Settings › Agents, or here at a terminal, typing the client's name to confirm, so an agent
//! with a shell can't allow itself.
use inbox_server::local::call;
use serde_json::{Value, json};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn handles(c: &[&str]) -> bool {
    matches!(c, ["mcp"] | ["tool", _] | ["tool", _, _] | ["agents"] | ["agents", "allow" | "stop", _, "send" | "manage"] | ["agents", "forget", _])
}

pub fn run(profile: &Path, c: &[&str]) -> Result<()> {
    match c {
        ["mcp"] => std::process::exit(inbox_server::agents::stdio::run(profile)),
        ["tool", name, rest @ ..] => tool(profile, name, rest.first().copied())?,
        ["agents"] => {
            let view = call(profile, "GET", "/api/agents", None)?;
            let clients = view.get("clients").and_then(Value::as_array).cloned().unwrap_or_default();
            for client in &clients {
                let word = |k: &str| client.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
                let on = |k: &str| client.get(k).and_then(Value::as_bool).unwrap_or(false);
                println!("client={} name={:?} send={} manage={} seen_ms={}", word("id"), word("name"), on("send"), on("manage"), client.get("seen_ms").and_then(Value::as_i64).unwrap_or(0));
            }
            if clients.is_empty() {
                println!("none");
            }
        }
        ["agents", verb @ ("allow" | "stop"), id, tier] => {
            if *verb == "allow" {
                confirm(id, tier)?;
            }
            let row = call(profile, "PUT", &format!("/api/agents/clients/{id}"), Some(&json!({ *tier: *verb == "allow" })))?;
            println!("client={} send={} manage={}", row.get("id").and_then(Value::as_str).unwrap_or(id), row.get("send").and_then(Value::as_bool).unwrap_or(false), row.get("manage").and_then(Value::as_bool).unwrap_or(false));
        }
        ["agents", "forget", id] => {
            call(profile, "DELETE", &format!("/api/agents/clients/{id}"), None)?;
            println!("forgot client={id}");
        }
        _ => return Err("agents | agents allow|stop CLIENT send|manage | agents forget CLIENT | tool NAME [JSON] | mcp".into()),
    }
    Ok(())
}

/// The person, at a terminal, types the client's name: nothing else allows it here.
fn confirm(id: &str, tier: &str) -> Result<()> {
    if !std::io::stdin().is_terminal() {
        return Err("allowing an agent is yours to do: run this yourself in Terminal (it asks you to confirm), or use Crypt › Settings › Agents. Nothing was changed.".into());
    }
    let what = if tier == "send" { "send mail" } else { "change your setup (accounts, other Macs, remote access)" };
    eprint!("Allow {id} to {what} from this Mac? Type {id} to confirm: ");
    std::io::stderr().flush()?;
    let mut typed = String::new();
    std::io::stdin().lock().read_line(&mut typed)?;
    if typed.trim() != id {
        return Err("not confirmed; nothing was changed".into());
    }
    Ok(())
}

/// One tool through this program's own `mcp`, as the client "inboxctl": its answer's JSON, or why
/// it was refused.
fn tool(profile: &Path, name: &str, arguments: Option<&str>) -> Result<()> {
    let arguments: Value = match arguments {
        Some(text) => serde_json::from_str(text).map_err(|e| format!("the arguments aren't JSON: {e}"))?,
        None => json!({}),
    };
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {
            "name": name, "arguments": arguments,
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": { "name": "inboxctl", "version": env!("CARGO_PKG_VERSION") },
                "io.modelcontextprotocol/clientCapabilities": {},
            },
        },
    });
    let mut child = Command::new(std::env::current_exe()?).arg("--profile").arg(profile).arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "{request}")?;
    }
    let mut line = String::new();
    if let Some(stdout) = child.stdout.take() {
        std::io::BufReader::new(stdout).read_line(&mut line)?;
    }
    let _status = child.wait()?;
    let answer: Value = serde_json::from_str(&line).map_err(|_| "no answer from Crypt's service")?;
    if let Some(error) = answer.get("error") {
        return Err(error.get("message").and_then(Value::as_str).unwrap_or("refused").to_owned().into());
    }
    let result = answer.get("result").cloned().unwrap_or(Value::Null);
    let text = result.pointer("/content/0/text").and_then(Value::as_str).unwrap_or("");
    if result.get("isError").and_then(Value::as_bool).unwrap_or(false) {
        return Err(text.to_owned().into());
    }
    match result.get("structuredContent") {
        Some(structured) => println!("{}", serde_json::to_string_pretty(structured)?),
        None => println!("{text}"),
    }
    Ok(())
}
