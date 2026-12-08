//! MCP over stdio: newline-delimited JSON-RPC 2.0, hand-written and blocking.
//!
//! Two protocol eras are served by the same process:
//! - **Modern** (2026-07-28): stateless. Every request carries its protocol
//!   version and client capabilities in `params._meta`; `server/discover`
//!   describes the server; results carry `resultType`.
//! - **Legacy** (2025-11-25 and earlier): an `initialize` handshake picks the
//!   version for the rest of the process.

use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::notes::{Notes, lock};
use crate::tools;

/// Stateless protocol revisions (version declared on every request).
pub const MODERN_VERSIONS: &[&str] = &["2026-07-28"];
/// Handshake-based revisions, newest first.
pub const LEGACY_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT_CAPS: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";
const META_SUBSCRIPTION: &str = "io.modelcontextprotocol/subscriptionId";

/// How often Notter's settings are checked for the "allow edits" switch.
const SETTINGS_POLL: Duration = Duration::from_secs(2);

const INSTRUCTIONS: &str = "Notter is the user's notes app. Each note is a Markdown file; notes are \
organised in folders (subfolders are written as paths like \"Work/Meetings\"), and the first line \
of a note is its title. Use search_notes to find notes about something, list_notes and \
list_folders to browse, read_note to get a note's full text, and list_reminders for what's coming \
up. Results include each note's id: pass it to read_note and the editing tools. The editing tools \
(create_note, append_to_note, edit_note, set_reminder, add_countdown, move_note, pin_note) are only \
available when the user has allowed AI edits in Notter; always read a note before editing it. \
Anything the user can add by typing \"/\" in a note can be written in its Markdown: call \
notter_guide once to learn the exact forms (callouts, columns, colours, dates in the user's format, \
formulas, diagrams, the user's snippets). Reminders and countdowns: always use set_reminder or \
add_countdown, never a date in words, so Notter shows them as date pills and notifies on time. \
Notes marked (locked) are password-protected and can't be read or changed here. Notes can't be \
deleted from here.";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Era {
    Legacy,
    Modern,
}

#[derive(Default)]
struct Session {
    /// Version agreed with a legacy client in `initialize`.
    legacy_version: Option<String>,
    /// The legacy client sent `notifications/initialized`.
    initialized: bool,
    /// Ids of open `subscriptions/listen` requests that want tool list changes.
    tool_subscriptions: Vec<Value>,
}

type Output = Arc<Mutex<Box<dyn Write + Send>>>;

pub struct Server {
    config: Arc<Config>,
    notes: Arc<Mutex<Notes>>,
    session: Arc<Mutex<Session>>,
    out: Output,
}

fn send(out: &Output, msg: &Value) {
    let mut line = msg.to_string();
    line.push('\n');
    let mut w = lock(out);
    // If the client has gone away there is nobody to tell; stdin EOF ends the loop.
    let _ = w.write_all(line.as_bytes()).and_then(|()| w.flush());
}

fn server_info() -> Value {
    json!({ "name": "notter", "title": "Notter", "version": env!("CARGO_PKG_VERSION") })
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

fn all_versions() -> Vec<&'static str> {
    MODERN_VERSIONS
        .iter()
        .chain(LEGACY_VERSIONS)
        .copied()
        .collect()
}

impl Server {
    pub fn new(config: Config, out: Box<dyn Write + Send>) -> Self {
        let notes = Notes::new(config.index_dir.clone(), config.history_dir.clone());
        Self {
            config: Arc::new(config),
            notes: Arc::new(Mutex::new(notes)),
            session: Arc::default(),
            out: Arc::new(Mutex::new(out)),
        }
    }

    /// Opens and scans the notes folder in the background, so `initialize` is
    /// answered at once even for a big folder. Tool calls wait for it.
    pub fn start_loading(&self) {
        let dir = match self.config.current().notes_dir {
            Ok(dir) => dir,
            Err(e) => {
                eprintln!("notter-mcp: {e}");
                return;
            }
        };
        let notes = self.notes.clone();
        std::thread::spawn(move || {
            let started = Instant::now();
            let mut notes = lock(&notes);
            match notes.get(&dir) {
                Ok(lib) => eprintln!(
                    "notter-mcp: {} notes ready in {} ms ({})",
                    lib.len(),
                    started.elapsed().as_millis(),
                    dir.display()
                ),
                Err(e) => eprintln!("notter-mcp: {e}"),
            }
        });
    }

    /// While the editing tools follow Notter's setting, watches it and tells
    /// clients when the tool list changes.
    pub fn start_settings_watch(&self) {
        if !self.config.edits_follow_settings() {
            return;
        }
        let config = self.config.clone();
        let session = self.session.clone();
        let out = self.out.clone();
        // Read before serving starts, so no change can slip in unnoticed.
        let mut allowed = config.current().allow_edits;
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(SETTINGS_POLL);
                let now = config.current().allow_edits;
                if now == allowed {
                    continue;
                }
                allowed = now;
                eprintln!(
                    "notter-mcp: editing notes is now {}",
                    if now { "allowed" } else { "off" }
                );
                let session = lock(&session);
                if session.legacy_version.is_some() && session.initialized {
                    send(
                        &out,
                        &json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }),
                    );
                }
                for id in &session.tool_subscriptions {
                    send(
                        &out,
                        &json!({
                            "jsonrpc": "2.0",
                            "method": "notifications/tools/list_changed",
                            "params": { "_meta": { META_SUBSCRIPTION: id } }
                        }),
                    );
                }
            }
        });
    }

    /// Reads messages until stdin closes.
    pub fn serve(&self, mut input: impl BufRead) {
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match input.read_until(b'\n', &mut buf) {
                Ok(0) => return,
                Ok(_) => {}
                Err(e) => {
                    eprintln!("notter-mcp: can't read stdin: {e}");
                    return;
                }
            }
            if let Some(reply) = self.handle_line(&buf) {
                send(&self.out, &reply);
            }
        }
    }

    /// Handles one line of input; returns the reply to send, if any.
    pub fn handle_line(&self, line: &[u8]) -> Option<Value> {
        let text = match std::str::from_utf8(line) {
            Ok(t) => t.trim(),
            Err(_) => return Some(error(Value::Null, PARSE_ERROR, "Parse error: not UTF-8")),
        };
        if text.is_empty() {
            return None;
        }
        let msg: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(e) => return Some(error(Value::Null, PARSE_ERROR, format!("Parse error: {e}"))),
        };
        match msg {
            // JSON-RPC batches (only the 2025-03-26 revision used them).
            Value::Array(items) if !items.is_empty() => {
                let replies: Vec<Value> = items
                    .into_iter()
                    .filter_map(|m| self.handle_message(m))
                    .collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            other => self.handle_message(other),
        }
    }

    fn handle_message(&self, msg: Value) -> Option<Value> {
        let Value::Object(mut msg) = msg else {
            return Some(error(
                Value::Null,
                INVALID_REQUEST,
                "Invalid request: expected a JSON object",
            ));
        };
        let id = msg.remove("id");
        let method = msg.get("method").and_then(Value::as_str).map(str::to_owned);
        let valid_id = matches!(id, Some(Value::String(_) | Value::Number(_)));
        let Some(method) = method else {
            // A response from the client (we never send requests): nothing to do.
            if msg.contains_key("result") || msg.contains_key("error") {
                return None;
            }
            return Some(error(
                if valid_id {
                    id.unwrap_or_default()
                } else {
                    Value::Null
                },
                INVALID_REQUEST,
                "Invalid request: no method",
            ));
        };
        if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return id.map(|id| {
                error(
                    if valid_id { id } else { Value::Null },
                    INVALID_REQUEST,
                    "Invalid request: jsonrpc must be \"2.0\"",
                )
            });
        }
        let params = msg.get("params").filter(|p| !p.is_null());
        match id {
            None => {
                self.handle_notification(&method, params);
                None
            }
            Some(id) if valid_id => self.handle_request(id, &method, params),
            Some(_) => Some(error(
                Value::Null,
                INVALID_REQUEST,
                "Invalid request: id must be a string or a number",
            )),
        }
    }

    fn handle_notification(&self, method: &str, params: Option<&Value>) {
        match method {
            "notifications/initialized" => lock(&self.session).initialized = true,
            "notifications/cancelled" => {
                // Requests are answered one at a time, so only a subscription
                // can still be open when a cancellation arrives.
                if let Some(request_id) = params.and_then(|p| p.get("requestId")) {
                    lock(&self.session)
                        .tool_subscriptions
                        .retain(|id| id != request_id);
                }
            }
            _ => {}
        }
    }

    fn handle_request(&self, id: Value, method: &str, params: Option<&Value>) -> Option<Value> {
        if method == "initialize" {
            return Some(self.initialize(id, params));
        }
        if params.is_some_and(|p| !p.is_object()) {
            return Some(error(
                id,
                INVALID_PARAMS,
                "Invalid params: params must be an object",
            ));
        }
        let meta = params.and_then(|p| p.get("_meta"));
        let era = match meta.and_then(|m| m.get(META_VERSION)) {
            Some(version) => {
                let Some(version) = version.as_str() else {
                    return Some(error(
                        id,
                        INVALID_PARAMS,
                        format!("Invalid params: _meta {META_VERSION} must be a string"),
                    ));
                };
                if !all_versions().contains(&version) {
                    return Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {
                            "code": UNSUPPORTED_PROTOCOL_VERSION,
                            "message": "Unsupported protocol version",
                            "data": { "supported": all_versions(), "requested": version }
                        }
                    }));
                }
                if !meta
                    .and_then(|m| m.get(META_CLIENT_CAPS))
                    .is_some_and(Value::is_object)
                {
                    return Some(error(
                        id,
                        INVALID_PARAMS,
                        format!("Invalid params: _meta must include {META_CLIENT_CAPS}"),
                    ));
                }
                if MODERN_VERSIONS.contains(&version) {
                    Era::Modern
                } else {
                    Era::Legacy
                }
            }
            None if lock(&self.session).legacy_version.is_some() => Era::Legacy,
            // Legacy clients may ping before initializing.
            None if method == "ping" => Era::Legacy,
            None => {
                return Some(error(
                    id,
                    INVALID_PARAMS,
                    format!(
                        "Invalid params: missing _meta {META_VERSION}. Send `initialize` first (protocol {} and earlier) or include the per-request _meta fields (protocol {}).",
                        LEGACY_VERSIONS[0], MODERN_VERSIONS[0]
                    ),
                ));
            }
        };

        let result = match method {
            "ping" => Ok(json!({})),
            "server/discover" => Ok(self.discover()),
            "tools/list" => Ok(self.tools_list(era)),
            "tools/call" => self.tools_call(params),
            "subscriptions/listen" if era == Era::Modern => {
                self.listen(id, params);
                return None;
            }
            _ => Err((METHOD_NOT_FOUND, format!("Method not found: {method}"))),
        };
        Some(match result {
            Ok(mut result) => {
                if era == Era::Modern || method == "server/discover" {
                    result["resultType"] = json!("complete");
                    result["_meta"] = json!({ META_SERVER_INFO: server_info() });
                }
                success(id, result)
            }
            Err((code, message)) => error(id, code, message),
        })
    }

    fn initialize(&self, id: Value, params: Option<&Value>) -> Value {
        let Some(requested) = params
            .and_then(|p| p.get("protocolVersion"))
            .and_then(Value::as_str)
        else {
            return error(
                id,
                INVALID_PARAMS,
                "Invalid params: initialize needs protocolVersion",
            );
        };
        // Echo the client's version if we speak it, otherwise offer our newest.
        let version = if LEGACY_VERSIONS.contains(&requested) {
            requested
        } else {
            LEGACY_VERSIONS[0]
        };
        if let Some(client) = params.and_then(|p| p.get("clientInfo")) {
            eprintln!(
                "notter-mcp: {} {} connected (protocol {version})",
                client
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("client"),
                client.get("version").and_then(Value::as_str).unwrap_or("")
            );
        }
        lock(&self.session).legacy_version = Some(version.to_string());
        success(
            id,
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": self.config.edits_follow_settings() } },
                "serverInfo": server_info(),
                "instructions": INSTRUCTIONS,
            }),
        )
    }

    fn discover(&self) -> Value {
        json!({
            "supportedVersions": all_versions(),
            "capabilities": { "tools": { "listChanged": self.config.edits_follow_settings() } },
            "instructions": INSTRUCTIONS,
            "ttlMs": 3_600_000,
            "cacheScope": "public",
        })
    }

    fn tools_list(&self, era: Era) -> Value {
        let mut result = json!({ "tools": tools::definitions(self.config.current().allow_edits) });
        if era == Era::Modern {
            // The editing tools follow Notter's settings, so don't let clients
            // hold on to the list for long in that case.
            result["ttlMs"] = json!(if self.config.edits_follow_settings() {
                0
            } else {
                3_600_000
            });
            result["cacheScope"] = json!("private");
        }
        result
    }

    fn tools_call(&self, params: Option<&Value>) -> Result<Value, (i64, String)> {
        let params = params.ok_or((
            INVALID_PARAMS,
            "Invalid params: tools/call needs params".to_string(),
        ))?;
        let name = params.get("name").and_then(Value::as_str).ok_or((
            INVALID_PARAMS,
            "Invalid params: tools/call needs a tool name".to_string(),
        ))?;
        let empty = Map::new();
        let args = match params.get("arguments") {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(args)) => args,
            Some(_) => {
                return Err((
                    INVALID_PARAMS,
                    "Invalid params: arguments must be an object".into(),
                ));
            }
        };
        if !tools::is_known(name) {
            return Err((INVALID_PARAMS, format!("Unknown tool: {name}")));
        }
        let current = self.config.current();
        let started = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            tools::call(name, args, &current, &self.notes)
        }));
        let (text, is_error) = match outcome {
            Ok(Ok(text)) => (text, false),
            Ok(Err(text)) => (text, true),
            Err(_) => {
                lock(&self.notes).reset();
                (
                    "Internal error in notter-mcp while running this tool. Please try again."
                        .to_string(),
                    true,
                )
            }
        };
        eprintln!(
            "notter-mcp: {name} {} in {} ms",
            if is_error { "failed" } else { "ok" },
            started.elapsed().as_millis()
        );
        Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
    }

    /// `subscriptions/listen`: acknowledges and keeps the request open; tool
    /// list changes are sent on it until the client cancels it.
    fn listen(&self, id: Value, params: Option<&Value>) {
        let wants_tools = params
            .and_then(|p| p.get("notifications"))
            .and_then(|n| n.get("toolsListChanged"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let honoured = wants_tools && self.config.edits_follow_settings();
        let mut session = lock(&self.session);
        let notifications = if honoured {
            json!({ "toolsListChanged": true })
        } else {
            json!({})
        };
        send(
            &self.out,
            &json!({
                "jsonrpc": "2.0",
                "method": "notifications/subscriptions/acknowledged",
                "params": { "_meta": { META_SUBSCRIPTION: id }, "notifications": notifications }
            }),
        );
        if honoured {
            session.tool_subscriptions.push(id);
        }
    }
}
