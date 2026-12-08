//! End-to-end tests: start the real notter-mcp binary on a temporary notes
//! folder and talk JSON-RPC to it over stdin/stdout.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Datelike;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_notter-mcp");
const TIMEOUT: Duration = Duration::from_secs(20);

struct Mcp {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    stderr: Arc<Mutex<String>>,
    next_id: i64,
    /// Notifications that arrived while waiting for a response.
    notifications: Vec<Value>,
}

impl Mcp {
    fn start(args: &[&str]) -> Self {
        Self::start_exe(Path::new(BIN), args)
    }

    fn start_exe(exe: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(exe)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start notter-mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let line = line.expect("stdout is UTF-8");
                // stdout must carry nothing but JSON-RPC messages.
                let v: Value = serde_json::from_str(&line)
                    .unwrap_or_else(|e| panic!("not JSON on stdout: {line:?} ({e})"));
                let messages = match &v {
                    Value::Array(batch) => batch.clone(),
                    one => vec![one.clone()],
                };
                for m in messages {
                    assert_eq!(m["jsonrpc"], "2.0", "{line}");
                }
                if tx.send(v).is_err() {
                    break;
                }
            }
        });
        let stderr = Arc::new(Mutex::new(String::new()));
        let log = stderr.clone();
        let err = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let mut log = log.lock().unwrap();
                log.push_str(&line);
                log.push('\n');
            }
        });
        Self {
            child,
            stdin,
            rx,
            stderr,
            next_id: 0,
            notifications: Vec::new(),
        }
    }

    fn send_raw(&mut self, line: &str) {
        self.stdin.write_all(line.as_bytes()).unwrap();
        self.stdin.write_all(b"\n").unwrap();
        self.stdin.flush().unwrap();
    }

    fn send(&mut self, msg: &Value) {
        self.send_raw(&msg.to_string());
    }

    fn recv(&mut self) -> Value {
        match self.rx.recv_timeout(TIMEOUT) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) => {
                panic!("no reply within {TIMEOUT:?}; stderr:\n{}", self.stderr())
            }
            Err(RecvTimeoutError::Disconnected) => {
                panic!("notter-mcp exited; stderr:\n{}", self.stderr())
            }
        }
    }

    /// The next response (notifications are set aside).
    fn response(&mut self) -> Value {
        loop {
            let v = self.recv();
            if v.get("id").is_some() {
                return v;
            }
            self.notifications.push(v);
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let reply = self.response();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    fn notify(&mut self, method: &str) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method }));
    }

    /// The legacy handshake.
    fn init(&mut self) -> Value {
        let r = self.request(
            "initialize",
            json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }),
        );
        self.notify("notifications/initialized");
        r["result"].clone()
    }

    fn tool_names(&mut self) -> Vec<String> {
        let r = self.request("tools/list", json!({}));
        r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }

    /// Calls a tool; returns (text, isError).
    fn call(&mut self, tool: &str, args: Value) -> (String, bool) {
        let r = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &r["result"];
        assert!(
            result.is_object(),
            "tools/call failed at the protocol level: {r}"
        );
        let content = result["content"].as_array().expect("content");
        assert_eq!(content.len(), 1);
        assert_eq!(content[0]["type"], "text");
        (
            content[0]["text"].as_str().unwrap().to_string(),
            result["isError"].as_bool().unwrap_or(false),
        )
    }

    fn ok(&mut self, tool: &str, args: Value) -> String {
        let (text, is_error) = self.call(tool, args.clone());
        assert!(!is_error, "{tool} {args} failed: {text}");
        text
    }

    fn err(&mut self, tool: &str, args: Value) -> String {
        let (text, is_error) = self.call(tool, args.clone());
        assert!(is_error, "{tool} {args} should fail but returned: {text}");
        text
    }

    fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    /// Waits (briefly) until stderr contains `needle`.
    fn stderr_contains(&self, needle: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if self.stderr().contains(needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// Waits for a notification with this method.
    fn wait_notification(&mut self, method: &str, within: Duration) -> Value {
        if let Some(i) = self
            .notifications
            .iter()
            .position(|n| n["method"] == method)
        {
            return self.notifications.remove(i);
        }
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(v) if v["method"] == method => return v,
                Ok(v) => self.notifications.push(v),
                Err(_) => panic!("no {method} within {within:?}; stderr:\n{}", self.stderr()),
            }
        }
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A notes folder with a few notes, plus an index folder.
struct Fixture {
    tmp: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let f = Self {
            tmp: tempfile::tempdir().unwrap(),
        };
        f.write(
            "Shopping list.md",
            "# Shopping list\n\n* Milk\n* Eggs\n* Coffee beans\n",
        );
        f.write(
            "Work/Plan.md",
            "# Plan\n\nQ3 budget: more coffee for the team.\n\n- [ ] Hire a designer\n",
        );
        f.write(
            "Work/Meetings/Standup.md",
            "# Standup\n\nTalked about the café rebrand.\n",
        );
        f.write("Recipes/Pancakes.md", "# Pancakes\n\nFlour, milk, eggs.\n");
        f.write(
            ".trash/Old coffee idea.md",
            "# Old coffee idea\n\nCold brew stand.\n",
        );
        f
    }

    fn notes(&self) -> PathBuf {
        self.tmp.path().join("notes")
    }

    fn index(&self) -> PathBuf {
        self.tmp.path().join("index")
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.notes().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.notes().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    fn start(&self, extra: &[&str]) -> Mcp {
        let notes = self.notes();
        let index = self.index();
        let mut args = vec![
            "--notes",
            notes.to_str().unwrap(),
            "--index-dir",
            index.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        let mut mcp = Mcp::start(&args);
        mcp.init();
        mcp
    }
}

fn id_of(text: &str, title: &str) -> String {
    let at = text
        .find(title)
        .unwrap_or_else(|| panic!("{title} not in:\n{text}"));
    let rest = &text[at..];
    let id_at = rest.find("id: ").expect("id") + 4;
    rest[id_at..id_at + 26].to_string()
}

const READ_TOOLS: [&str; 6] = [
    "search_notes",
    "list_notes",
    "list_folders",
    "read_note",
    "list_reminders",
    "notter_guide",
];
const ALL_TOOLS: [&str; 13] = [
    "search_notes",
    "list_notes",
    "list_folders",
    "read_note",
    "list_reminders",
    "notter_guide",
    "create_note",
    "append_to_note",
    "edit_note",
    "set_reminder",
    "add_countdown",
    "move_note",
    "pin_note",
];

// ---------------------------------------------------------------------------
// Protocol
// ---------------------------------------------------------------------------

#[test]
fn legacy_handshake_ping_and_errors() {
    let f = Fixture::new();
    let mut mcp = Mcp::start(&[
        "--notes",
        f.notes().to_str().unwrap(),
        "--index-dir",
        f.index().to_str().unwrap(),
    ]);

    // Ping is allowed before initializing.
    let r = mcp.request("ping", json!({}));
    assert_eq!(r["result"], json!({}));

    let r = mcp.request(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }),
    );
    let result = &r["result"];
    assert_eq!(
        result["protocolVersion"], "2025-06-18",
        "a supported version is echoed"
    );
    assert_eq!(result["serverInfo"]["name"], "notter");
    assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(result["capabilities"]["tools"].is_object());
    assert!(
        result["instructions"]
            .as_str()
            .unwrap()
            .contains("search_notes")
    );
    assert!(
        result.get("resultType").is_none(),
        "legacy results have no resultType"
    );

    // Notifications get no reply: the next message is the ping's answer.
    mcp.notify("notifications/initialized");
    let r = mcp.request("ping", json!(null));
    assert_eq!(r["result"], json!({}));

    // An unknown version gets our newest handshake version.
    let r = mcp.request("initialize", json!({ "protocolVersion": "2099-01-01", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }));
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");

    let r = mcp.request("resources/list", json!({}));
    assert_eq!(r["error"]["code"], -32601);

    // Malformed JSON: -32700 with a null id, and the server keeps going.
    mcp.send_raw("{\"jsonrpc\":\"2.0\",\"id\":");
    let r = mcp.response();
    assert_eq!(r["error"]["code"], -32700);
    assert_eq!(r["id"], Value::Null);
    mcp.send_raw("[1, 2");
    assert_eq!(mcp.response()["error"]["code"], -32700);
    mcp.send_raw("");
    mcp.send_raw("42");
    assert_eq!(mcp.response()["error"]["code"], -32600);

    // Batches (2025-03-26) get an array of replies.
    mcp.send_raw(r#"[{"jsonrpc":"2.0","id":"a","method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":"b","method":"ping"}]"#);
    let batch = mcp.recv();
    let ids: Vec<&Value> = batch
        .as_array()
        .expect("array")
        .iter()
        .map(|r| &r["id"])
        .collect();
    assert_eq!(ids, [&json!("a"), &json!("b")]);

    // Unknown tool and malformed tools/call are protocol errors.
    let r = mcp.request(
        "tools/call",
        json!({ "name": "delete_note", "arguments": {} }),
    );
    assert_eq!(r["error"]["code"], -32602);
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Unknown tool")
    );
    let r = mcp.request(
        "tools/call",
        json!({ "name": "read_note", "arguments": "x" }),
    );
    assert_eq!(r["error"]["code"], -32602);
    let r = mcp.request("tools/call", json!({}));
    assert_eq!(r["error"]["code"], -32602);

    // Logs went to stderr.
    assert!(
        mcp.stderr_contains("notter-mcp: t 1 connected"),
        "{}",
        mcp.stderr()
    );
}

#[test]
fn modern_stateless_requests() {
    let f = Fixture::new();
    let mut mcp = Mcp::start(&[
        "--notes",
        f.notes().to_str().unwrap(),
        "--index-dir",
        f.index().to_str().unwrap(),
    ]);
    let meta = |v: &str| {
        json!({
            "io.modelcontextprotocol/protocolVersion": v,
            "io.modelcontextprotocol/clientInfo": { "name": "t", "version": "1" },
            "io.modelcontextprotocol/clientCapabilities": {}
        })
    };

    let r = mcp.request("server/discover", json!({ "_meta": meta("2026-07-28") }));
    let d = &r["result"];
    assert_eq!(d["resultType"], "complete");
    let versions: Vec<&str> = d["supportedVersions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(versions[0], "2026-07-28");
    assert!(versions.contains(&"2025-11-25"));
    assert!(d["capabilities"]["tools"].is_object());
    assert_eq!(
        d["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "notter"
    );
    assert!(d["instructions"].as_str().unwrap().contains("Notter"));
    assert!(d["ttlMs"].is_u64());
    assert!(d["cacheScope"].is_string());

    let r = mcp.request("tools/list", json!({ "_meta": meta("2026-07-28") }));
    assert_eq!(r["result"]["resultType"], "complete");
    assert_eq!(
        r["result"]["tools"].as_array().unwrap().len(),
        READ_TOOLS.len()
    );
    assert!(r["result"]["ttlMs"].is_u64());

    let r = mcp.request(
        "tools/call",
        json!({ "_meta": meta("2026-07-28"), "name": "search_notes", "arguments": { "query": "pancakes" } }),
    );
    assert_eq!(r["result"]["resultType"], "complete");
    assert_eq!(r["result"]["isError"], false);
    assert!(
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Pancakes")
    );

    // Unsupported version: -32022 listing what is supported.
    let r = mcp.request("tools/list", json!({ "_meta": meta("1900-01-01") }));
    assert_eq!(r["error"]["code"], -32022);
    assert_eq!(r["error"]["data"]["requested"], "1900-01-01");
    assert!(
        r["error"]["data"]["supported"]
            .as_array()
            .unwrap()
            .contains(&json!("2026-07-28"))
    );

    // Missing required _meta fields: -32602.
    let r = mcp.request(
        "tools/list",
        json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } }),
    );
    assert_eq!(r["error"]["code"], -32602);
    let r = mcp.request("tools/list", json!({}));
    assert_eq!(r["error"]["code"], -32602, "no _meta and no initialize");

    // ping isn't part of the 2026 revision, but answering it is harmless.
    let r = mcp.request("ping", json!({ "_meta": meta("2026-07-28") }));
    assert_eq!(r["result"]["resultType"], "complete");
    let r = mcp.request("prompts/list", json!({ "_meta": meta("2026-07-28") }));
    assert_eq!(r["error"]["code"], -32601);
}

#[test]
fn initialize_is_answered_before_a_big_folder_is_scanned() {
    let f = Fixture::new();
    for i in 0..3000 {
        f.write(
            &format!("Bulk/Note {i}.md"),
            &format!("# Note {i}\n\nSome text about topic {}.\n", i % 17),
        );
    }
    let started = Instant::now();
    let mut mcp = f.start(&[]);
    let initialized = started.elapsed();
    // Tool calls wait for the first scan, and see everything.
    let text = mcp.ok("list_folders", json!({}));
    let scanned = started.elapsed();
    assert!(text.contains("- Bulk: 3000 notes"), "{text}");
    // The first scan (3000 files, each also gets front matter) runs in the
    // background: initialize was answered long before it finished.
    assert!(
        initialized * 3 < scanned,
        "initialize took {initialized:?}, first tool call {scanned:?}"
    );
}

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

#[test]
fn tools_list_depends_on_allow_edits() {
    let f = Fixture::new();
    assert_eq!(f.start(&[]).tool_names(), READ_TOOLS);
    let mut mcp = f.start(&["--allow-edits"]);
    assert_eq!(mcp.tool_names(), ALL_TOOLS);
    let r = mcp.request("tools/list", json!({}));
    for tool in r["result"]["tools"].as_array().unwrap() {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        assert!(tool["description"].as_str().unwrap().len() > 50);
    }
}

#[test]
fn search_list_and_read() {
    let f = Fixture::new();
    let mut mcp = f.start(&[]);

    let text = mcp.ok("search_notes", json!({ "query": "coffee" }));
    assert!(text.starts_with("2 notes match \"coffee\""), "{text}");
    assert!(text.contains("Shopping list") && text.contains("Plan"));
    assert!(text.contains("Q3 budget: more coffee"), "snippet: {text}");
    assert!(
        !text.contains("Old coffee idea"),
        "deleted notes aren't searched"
    );
    let plan_id = id_of(&text, "Plan");

    // Accent- and case-insensitive, partial words; limit.
    assert!(
        mcp.ok("search_notes", json!({ "query": "CAFE" }))
            .contains("Standup")
    );
    let text = mcp.ok("search_notes", json!({ "query": "milk", "limit": 1 }));
    assert!(text.contains("(showing the first 1)"), "{text}");
    assert!(
        mcp.ok("search_notes", json!({ "query": "zebra" }))
            .contains("No notes match")
    );
    assert!(
        mcp.err("search_notes", json!({ "query": "  " }))
            .contains("empty")
    );
    assert!(
        mcp.err("search_notes", json!({}))
            .contains("Missing required argument `query`")
    );
    assert!(
        mcp.err("search_notes", json!({ "query": "x", "limit": "lots" }))
            .contains("whole number")
    );

    let text = mcp.ok("list_notes", json!({}));
    assert!(text.starts_with("4 notes"), "{text}");
    assert!(!text.contains("Old coffee idea"));
    let text = mcp.ok("list_notes", json!({ "include_deleted": true }));
    assert!(
        text.contains("Old coffee idea") && text.contains("in Recently Deleted"),
        "{text}"
    );
    let text = mcp.ok("list_notes", json!({ "folder": "work" }));
    assert!(text.starts_with("2 notes in \"Work\""), "{text}");
    assert!(text.contains("Plan") && text.contains("Standup") && !text.contains("Pancakes"));
    let text = mcp.ok("list_notes", json!({ "limit": 2 }));
    assert!(text.contains("(showing 2)"), "{text}");
    assert!(
        mcp.err("list_notes", json!({ "folder": "Nope" }))
            .contains("no folder named")
    );

    let text = mcp.ok("list_folders", json!({}));
    assert!(text.contains("- (top level): 1 note"), "{text}");
    assert!(
        text.contains("- Work: 1 note")
            && text.contains("- Work/Meetings: 1 note")
            && text.contains("- Recipes: 1 note")
    );
    assert!(text.contains("Recently Deleted: 1 note"));

    // read_note by id, title (any case) and path.
    let by_id = mcp.ok("read_note", json!({ "note": plan_id }));
    assert!(
        by_id.contains("Title: Plan\nFolder: Work\nPath: Work/Plan.md\n"),
        "{by_id}"
    );
    assert!(by_id.contains(&format!("Id: {plan_id}")));
    assert!(
        by_id
            .ends_with("# Plan\n\nQ3 budget: more coffee for the team.\n\n- [ ] Hire a designer\n"),
        "{by_id}"
    );
    assert_eq!(mcp.ok("read_note", json!({ "note": "pLaN" })), by_id);
    assert_eq!(
        mcp.ok("read_note", json!({ "note": "Work/Plan.md" })),
        by_id
    );
    // A deleted note can still be read on purpose.
    let old = mcp.ok("read_note", json!({ "note": "Old coffee idea" }));
    assert!(old.contains("In Recently Deleted"), "{old}");

    let text = mcp.err("read_note", json!({ "note": "Shopping" }));
    assert!(
        text.contains("No note matches") && text.contains("Shopping list"),
        "suggests similar titles: {text}"
    );

    // Persistent index, named by a hash of the notes folder.
    let names: Vec<String> = fs::read_dir(f.index())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        names.iter().any(|n| n.len() == 23
            && n.ends_with(".sqlite")
            && n[..16].chars().all(|c| c.is_ascii_hexdigit())),
        "{names:?}"
    );
}

#[test]
fn changes_on_disk_are_seen_without_restarting() {
    let f = Fixture::new();
    let mut mcp = f.start(&[]);
    assert!(
        mcp.ok("search_notes", json!({ "query": "kayak" }))
            .contains("No notes match")
    );
    f.write("Trips/Lake.md", "# Lake weekend\n\nRent a kayak.\n");
    assert!(
        mcp.ok("search_notes", json!({ "query": "kayak" }))
            .contains("Lake weekend")
    );
}

#[test]
fn reminders_countdowns_moving_pinning_and_the_guide() {
    let f = Fixture::new();
    f.write(
        "Work/CPO.md",
        "# CPO\n\n- [ ] Reminder: review the sections by Wed Dec 9, 12:00 pm\n\nOnboarding:\n\n- [ ] Meet with Zala\n",
    );
    let mut mcp = f.start(&["--allow-edits"]);
    let next_year = chrono::Local::now().year() + 1;

    // A date written in words becomes a real reminder (a pill in Notter).
    let text = mcp.ok(
        "set_reminder",
        json!({ "note": "CPO", "when": format!("{next_year}-12-09 12:00"), "line": "Reminder: review the sections", "remove": "Wed Dec 9, 12:00 pm" }),
    );
    assert!(
        text.contains("Set a reminder") && text.contains("date pill"),
        "{text}"
    );
    let file = f.read("Work/CPO.md");
    assert!(
        file.contains(&format!(
            "- [ ] Reminder: review the sections by ⏰ {next_year}-12-09 12:00\n"
        )),
        "{file}"
    );
    // A new checklist line under the title.
    mcp.ok(
        "set_reminder",
        json!({ "note": "CPO", "when": format!("{next_year}-01-05"), "text": "Plan the offsite", "position": "top" }),
    );
    assert!(
        f.read("Work/CPO.md").contains(&format!(
            "# CPO\n\n- [ ] Plan the offsite ⏰ {next_year}-01-05\n\n- [ ] Reminder:"
        )),
        "{}",
        f.read("Work/CPO.md")
    );
    let list = mcp.ok("list_reminders", json!({}));
    assert!(
        list.contains("Plan the offsite") && list.contains("Reminder: review the sections by"),
        "{list}"
    );
    assert!(
        list.find("Plan the offsite") < list.find("review the sections"),
        "soonest first: {list}"
    );

    // The past and words are refused with a way out.
    let e = mcp.err(
        "set_reminder",
        json!({ "note": "CPO", "when": "2020-01-01 09:00", "text": "Too late" }),
    );
    assert!(e.contains("already passed"), "{e}");
    let e = mcp.err(
        "set_reminder",
        json!({ "note": "CPO", "when": "Wed Dec 9, 12:00 pm", "text": "x" }),
    );
    assert!(e.contains("2026-12-09 14:30"), "{e}");

    let text = mcp.ok(
        "add_countdown",
        json!({ "note": "CPO", "date": format!("{next_year}-12-25"), "text": "Christmas" }),
    );
    assert!(text.contains("Added a countdown"), "{text}");
    assert!(
        f.read("Work/CPO.md")
            .ends_with(&format!("Christmas ⏳ {next_year}-12-25\n"))
    );

    let text = mcp.ok(
        "move_note",
        json!({ "note": "CPO", "folder": "Archive/2026" }),
    );
    assert!(text.contains("folder: Archive/2026"), "{text}");
    assert!(f.notes().join("Archive/2026/CPO.md").is_file());
    let text = mcp.ok("pin_note", json!({ "note": "CPO" }));
    assert!(text.starts_with("Pinned"), "{text}");
    assert!(f.read("Archive/2026/CPO.md").contains("pinned: true"));

    let guide = mcp.ok("notter_guide", json!({}));
    assert!(
        guide.contains("/countdown")
            && guide.contains("> [!NOTE]")
            && guide.contains("<!-- column -->"),
        "{guide}"
    );
}

#[test]
fn create_append_and_edit() {
    let f = Fixture::new();
    let mut mcp = f.start(&["--allow-edits"]);

    let text = mcp.ok(
        "create_note",
        json!({ "text": "# Packing list\n\n- Tent\n- Stove", "folder": "Trips/Summer" }),
    );
    assert!(
        text.contains("Created note \"Packing list\"") && text.contains("folder: Trips/Summer"),
        "{text}"
    );
    let id = id_of(&text, "Packing list");
    let file = f.read("Trips/Summer/Packing list.md");
    assert!(file.starts_with(&format!("---\nid: {id}\n")), "{file}");
    assert!(
        file.ends_with("---\n# Packing list\n\n- Tent\n- Stove"),
        "{file}"
    );

    // An existing folder is reused, whatever the case.
    let text = mcp.ok(
        "create_note",
        json!({ "text": "Call the bank", "folder": "work" }),
    );
    assert!(text.contains("folder: Work"), "{text}");
    assert!(f.notes().join("Work/Call the bank.md").is_file());

    mcp.ok(
        "append_to_note",
        json!({ "note": id, "text": "- Sleeping bag\n" }),
    );
    assert!(
        f.read("Trips/Summer/Packing list.md")
            .ends_with("# Packing list\n\n- Tent\n- Stove\n\n- Sleeping bag\n")
    );

    let text = mcp.ok(
        "edit_note",
        json!({ "note": "packing list", "find": "- Stove", "replace": "- Camping stove" }),
    );
    assert!(text.starts_with("Edited \"Packing list\""), "{text}");
    assert!(
        f.read("Trips/Summer/Packing list.md")
            .contains("- Tent\n- Camping stove\n")
    );

    let text = mcp.err(
        "edit_note",
        json!({ "note": id, "find": "- Kayak", "replace": "x" }),
    );
    assert!(text.contains("doesn't occur"), "{text}");
    let text = mcp.err(
        "edit_note",
        json!({ "note": id, "find": "- ", "replace": "* " }),
    );
    assert!(text.contains("more than once"), "{text}");
    assert!(
        mcp.err(
            "edit_note",
            json!({ "note": id, "find": "", "replace": "x" })
        )
        .contains("empty")
    );
    assert!(
        mcp.err("edit_note", json!({ "note": id, "find": "Tent" }))
            .contains("`replace`")
    );

    // Changing the first line renames the file.
    let text = mcp.ok(
        "edit_note",
        json!({ "note": id, "find": "# Packing list", "replace": "# Camping checklist" }),
    );
    assert!(
        text.contains("Its title is now \"Camping checklist\""),
        "{text}"
    );
    assert!(
        f.notes()
            .join("Trips/Summer/Camping checklist.md")
            .is_file()
    );
    assert!(!f.notes().join("Trips/Summer/Packing list.md").exists());

    // The changes are searchable straight away.
    assert!(
        mcp.ok("search_notes", json!({ "query": "sleeping bag" }))
            .contains(&id)
    );

    // Notes in Recently Deleted aren't edited; nothing can delete.
    assert!(
        mcp.err(
            "append_to_note",
            json!({ "note": "Old coffee idea", "text": "x" })
        )
        .contains("Recently Deleted")
    );
    assert!(
        mcp.err("create_note", json!({ "text": "  " }))
            .contains("empty")
    );
    assert!(
        mcp.err(
            "create_note",
            json!({ "text": "x", "folder": "_attachments" })
        )
        .contains("can't be used")
    );
    assert!(!mcp.tool_names().iter().any(|n| n.contains("delete")));
}

#[test]
fn edits_are_refused_when_not_allowed() {
    let f = Fixture::new();
    let mut mcp = f.start(&[]);
    let text = mcp.err("create_note", json!({ "text": "# Sneaky" }));
    assert!(text.contains("Editing notes is turned off"), "{text}");
    assert!(!f.notes().join("Sneaky.md").exists());
    let before = f.read("Shopping list.md");
    mcp.err(
        "append_to_note",
        json!({ "note": "Shopping list", "text": "x" }),
    );
    mcp.err(
        "edit_note",
        json!({ "note": "Shopping list", "find": "Milk", "replace": "Oat milk" }),
    );
    assert_eq!(f.read("Shopping list.md"), before);
}

#[test]
fn ambiguous_titles_list_the_candidates() {
    let f = Fixture::new();
    f.write("Personal/Plan.md", "# Plan\n\nGarden.\n");
    let mut mcp = f.start(&["--allow-edits"]);
    let ids: Vec<String> = ["Work/Plan.md", "Personal/Plan.md"]
        .iter()
        .map(|p| {
            let text = mcp.ok("read_note", json!({ "note": p }));
            text.lines()
                .find_map(|l| l.strip_prefix("Id: "))
                .unwrap()
                .to_string()
        })
        .collect();
    for tool in ["read_note", "append_to_note"] {
        let text = mcp.err(tool, json!({ "note": "plan", "text": "x" }));
        assert!(text.starts_with("Several notes match \"plan\""), "{text}");
        assert!(text.contains(&ids[0]) && text.contains(&ids[1]), "{text}");
        assert!(text.contains("folder: Work") && text.contains("folder: Personal"));
    }
    // Ids resolve it.
    assert!(
        mcp.ok("read_note", json!({ "note": ids[1] }))
            .contains("Garden.")
    );
}

#[test]
fn locked_notes_stay_locked() {
    let f = Fixture::new();
    f.write(
        "Private/Diary.md",
        "---\nid: 01JLOCKEDNOTE0000000000000\ncreated: 2026-01-01T00:00:00Z\nupdated: 2026-01-02T00:00:00Z\npinned: false\nlocked: true\n---\nDiary\nbWlsayBhbmQgaG9uZXk=\n",
    );
    let mut mcp = f.start(&["--allow-edits"]);

    let text = mcp.ok("list_notes", json!({ "folder": "Private" }));
    assert!(text.contains("Diary (locked)"), "{text}");
    assert!(
        !text.contains("bWls"),
        "no preview of a locked note: {text}"
    );

    let text = mcp.ok("search_notes", json!({ "query": "diary" }));
    assert!(
        text.contains("Diary (locked)") && !text.contains("bWls"),
        "{text}"
    );
    // Matches inside the encrypted text don't count.
    assert!(
        mcp.ok("search_notes", json!({ "query": "bWlsayBh" }))
            .contains("No notes match")
    );

    for (tool, args) in [
        ("read_note", json!({ "note": "Diary" })),
        (
            "append_to_note",
            json!({ "note": "01JLOCKEDNOTE0000000000000", "text": "x" }),
        ),
        (
            "edit_note",
            json!({ "note": "Private/Diary.md", "find": "Diary", "replace": "x" }),
        ),
    ] {
        let text = mcp.err(tool, args);
        assert!(
            text.starts_with("This note is locked in Notter"),
            "{tool}: {text}"
        );
        assert!(!text.contains("bWls"));
    }
    assert!(
        f.read("Private/Diary.md")
            .ends_with("locked: true\n---\nDiary\nbWlsayBhbmQgaG9uZXk=\n")
    );
}

#[test]
fn missing_notes_folder_is_a_tool_error() {
    let tmp = tempfile::tempdir().unwrap();
    let gone = tmp.path().join("unplugged");
    let index = tmp.path().join("index");
    let mut mcp = Mcp::start(&[
        "--notes",
        gone.to_str().unwrap(),
        "--index-dir",
        index.to_str().unwrap(),
    ]);
    mcp.init();
    let text = mcp.err("list_notes", json!({}));
    assert!(text.contains("doesn't exist or can't be reached"), "{text}");
    assert!(!gone.exists(), "the folder isn't created");
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

fn write_settings(path: &Path, value: Value) {
    // Like the app: write a temp file, then rename it into place.
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, value.to_string()).unwrap();
    fs::rename(tmp, path).unwrap();
}

#[test]
fn settings_file_controls_folder_and_edits_live() {
    let f = Fixture::new();
    let settings = f.tmp.path().join("settings.json");
    write_settings(&settings, json!({ "theme": "dark", "accent": "#d9772b" }));
    let mut mcp = Mcp::start(&[
        "--settings",
        settings.to_str().unwrap(),
        "--index-dir",
        f.index().to_str().unwrap(),
    ]);
    let init = mcp.init();
    assert_eq!(init["capabilities"]["tools"]["listChanged"], true);

    // No folder chosen yet.
    let text = mcp.err("search_notes", json!({ "query": "milk" }));
    assert!(
        text.contains("No notes folder is set up in Notter"),
        "{text}"
    );

    // The folder is picked up without restarting; edits still off.
    write_settings(
        &settings,
        json!({ "notesFolder": f.notes(), "sync": { "provider": "none" } }),
    );
    assert!(
        mcp.ok("search_notes", json!({ "query": "milk" }))
            .contains("Shopping list")
    );
    assert_eq!(mcp.tool_names(), READ_TOOLS);
    assert!(
        mcp.err("create_note", json!({ "text": "# A" }))
            .contains("turned off")
    );

    // Turning edits on in the app: tools appear, clients are told.
    write_settings(
        &settings,
        json!({ "notesFolder": f.notes(), "aiAllowEdits": true }),
    );
    mcp.wait_notification("notifications/tools/list_changed", Duration::from_secs(10));
    assert_eq!(mcp.tool_names(), ALL_TOOLS);
    mcp.ok("create_note", json!({ "text": "# From Claude" }));
    assert!(f.notes().join("From Claude.md").is_file());

    // And off again: refused immediately, even before the client re-lists.
    write_settings(
        &settings,
        json!({ "notesFolder": f.notes(), "aiAllowEdits": false }),
    );
    assert!(
        mcp.err(
            "append_to_note",
            json!({ "note": "From Claude", "text": "x" })
        )
        .contains("turned off")
    );
    mcp.wait_notification("notifications/tools/list_changed", Duration::from_secs(10));
    assert_eq!(mcp.tool_names(), READ_TOOLS);

    // --allow-edits overrides the app's switch.
    let mut forced = Mcp::start(&[
        "--settings",
        settings.to_str().unwrap(),
        "--allow-edits",
        "--index-dir",
        f.index().to_str().unwrap(),
    ]);
    let init = forced.init();
    assert_eq!(init["capabilities"]["tools"]["listChanged"], false);
    assert_eq!(forced.tool_names(), ALL_TOOLS);
}

#[test]
fn modern_subscription_hears_about_tool_changes() {
    let f = Fixture::new();
    let settings = f.tmp.path().join("settings.json");
    write_settings(&settings, json!({ "notesFolder": f.notes() }));
    let mut mcp = Mcp::start(&[
        "--settings",
        settings.to_str().unwrap(),
        "--index-dir",
        f.index().to_str().unwrap(),
    ]);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    mcp.send(&json!({
        "jsonrpc": "2.0", "id": "listen-1", "method": "subscriptions/listen",
        "params": { "_meta": meta, "notifications": { "toolsListChanged": true } }
    }));
    let ack = mcp.wait_notification(
        "notifications/subscriptions/acknowledged",
        Duration::from_secs(5),
    );
    assert_eq!(
        ack["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
        "listen-1"
    );
    assert_eq!(ack["params"]["notifications"]["toolsListChanged"], true);

    write_settings(
        &settings,
        json!({ "notesFolder": f.notes(), "aiAllowEdits": true }),
    );
    let n = mcp.wait_notification("notifications/tools/list_changed", Duration::from_secs(10));
    assert_eq!(
        n["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
        "listen-1"
    );
    let r = mcp.request("tools/list", json!({ "_meta": meta }));
    assert_eq!(
        r["result"]["tools"].as_array().unwrap().len(),
        ALL_TOOLS.len()
    );
    assert_eq!(
        r["result"]["ttlMs"], 0,
        "the list follows the app's settings"
    );
}

#[test]
fn default_settings_file_is_next_to_the_addons_folder() {
    // The app installs the binary as <app data>/addons/notter-mcp and keeps
    // settings.json in <app data>.
    let f = Fixture::new();
    let app_data = f.tmp.path().join("app-data");
    let addons = app_data.join("addons");
    fs::create_dir_all(&addons).unwrap();
    let exe = addons.join(Path::new(BIN).file_name().unwrap());
    fs::copy(BIN, &exe).unwrap();
    write_settings(
        &app_data.join("settings.json"),
        json!({ "notesFolder": f.notes(), "aiAllowEdits": false }),
    );

    let mut mcp = Mcp::start_exe(&exe, &[]);
    mcp.init();
    assert_eq!(mcp.tool_names(), READ_TOOLS);
    assert!(
        mcp.ok("search_notes", json!({ "query": "pancakes" }))
            .contains("Pancakes")
    );
    let index: Vec<_> = fs::read_dir(addons.join("index"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(
        index
            .iter()
            .any(|n| n.to_string_lossy().ends_with(".sqlite")),
        "{index:?}"
    );
    let settings = app_data.join("settings.json").display().to_string();
    assert!(mcp.stderr_contains(&settings), "{}", mcp.stderr());
}

#[test]
fn ai_edits_keep_the_earlier_text_in_notters_history() {
    use notter_core::HistoryStore;
    use notter_core::history::Reason;

    let f = Fixture::new();
    let app_data = f.tmp.path().join("app-data");
    let addons = app_data.join("addons");
    fs::create_dir_all(&addons).unwrap();
    let exe = addons.join(Path::new(BIN).file_name().unwrap());
    fs::copy(BIN, &exe).unwrap();
    write_settings(
        &app_data.join("settings.json"),
        json!({ "notesFolder": f.notes(), "aiAllowEdits": true }),
    );

    let mut mcp = Mcp::start_exe(&exe, &[]);
    mcp.init();
    let out = mcp.ok(
        "edit_note",
        json!({ "note": "Pancakes", "find": "Flour, milk", "replace": "Flour, oat milk" }),
    );
    let id = id_of(&out, "Pancakes");
    drop(mcp);

    // The same history the app uses: <app data>/history.
    let h = HistoryStore::open_for_folder(&app_data.join("history"), &f.notes()).unwrap();
    let v = h.list(&id).unwrap();
    assert_eq!(v.len(), 2, "{v:#?}");
    assert!(
        v.iter()
            .all(|v| v.reason == Reason::Ai && v.title == "Pancakes")
    );
    assert!(h.read(&id, v[1].ts).unwrap().contains("Flour, milk, eggs."));
    assert!(
        h.read(&id, v[0].ts)
            .unwrap()
            .contains("Flour, oat milk, eggs.")
    );
}

#[test]
fn help_and_bad_flags() {
    let out = Command::new(BIN).arg("--help").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("--allow-edits"));
    let out = Command::new(BIN).arg("--version").output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("notter-mcp {}", env!("CARGO_PKG_VERSION"))
    );
    let out = Command::new(BIN).arg("--bogus").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown argument"));
}
