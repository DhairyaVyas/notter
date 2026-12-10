//! Command-line flags and Notter's settings file.
//!
//! The settings file is read again for every tool call, so changing the notes
//! folder or the "allow AI edits" switch in Notter takes effect immediately.

use std::path::{Path, PathBuf};

use serde_json::Value;

pub const USAGE: &str = "\
notter-mcp: lets Claude search and read your Notter notes (an MCP server).

Usage: notter-mcp [--notes <folder>] [--settings <settings.json>] [--allow-edits]
                  [--index-dir <folder>] [--history-dir <folder>]

  --notes <folder>       The notes folder. Default: the folder chosen in Notter.
  --settings <file>      Notter's settings.json: the notes folder and the
                         \"allow AI edits\" switch are read from it. Default, when
                         --notes isn't given: ../settings.json next to this program.
  --allow-edits          Let the AI create and edit notes (never delete them).
                         Without it, this follows Notter's setting (off by default).
  --index-dir <folder>   Where to keep the search index. Default: index/ next to
                         this program.
  --history-dir <folder> Notter's version history, so the text a note had before
                         an AI edit is kept. Default: history/ next to Notter's
                         settings.json (none when only --notes is given).
  -h, --help             Show this help.
  -V, --version          Show the version.

It speaks the Model Context Protocol on stdin/stdout and is meant to be started
by an MCP client such as Claude Desktop or Claude Code.";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Args {
    pub notes: Option<PathBuf>,
    pub settings: Option<PathBuf>,
    pub allow_edits: bool,
    pub index_dir: Option<PathBuf>,
    pub history_dir: Option<PathBuf>,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Run(Args),
    Help,
    Version,
}

/// Parses the command line (without the program name).
/// Accepts `--flag value` and `--flag=value`.
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut out = Args::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let mut path_value = || -> Result<PathBuf, String> {
            let v = match &inline {
                Some(v) => v.clone(),
                None => it
                    .next()
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| format!("{flag} needs a value"))?,
            };
            if v.trim().is_empty() {
                return Err(format!("{flag} needs a value"));
            }
            Ok(PathBuf::from(v))
        };
        match flag.as_str() {
            "--notes" => out.notes = Some(path_value()?),
            "--settings" => out.settings = Some(path_value()?),
            "--index-dir" => out.index_dir = Some(path_value()?),
            "--history-dir" => out.history_dir = Some(path_value()?),
            "--allow-edits" if inline.is_none() => out.allow_edits = true,
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            _ => return Err(format!("unknown argument {arg:?}")),
        }
    }
    Ok(Command::Run(out))
}

/// The app installs the add-on as `<app data>/addons/notter-mcp[.exe]` and keeps
/// its settings in `<app data>/settings.json`.
pub fn default_settings_path(exe_dir: &Path) -> PathBuf {
    exe_dir.parent().unwrap_or(exe_dir).join("settings.json")
}

/// The parts of Notter's settings.json this add-on cares about.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Settings {
    pub notes_folder: Option<String>,
    pub ai_allow_edits: bool,
    pub prefs: Prefs,
}

/// How the user writes things in Notter (for the writing guide and the
/// reminder tools).
#[derive(Debug, Clone, PartialEq)]
pub struct Prefs {
    /// For /today, /date ("D MMM YYYY"; tokens as in src/lib/editor/dateformat.ts).
    pub date_format: String,
    /// For /time ("HH:mm").
    pub time_format: String,
    /// Settings → Reminders: notifications on.
    pub reminder_notifications: bool,
    /// Settings → Reminders: countdowns notify when they reach zero.
    pub countdown_notifications: bool,
    /// The user's own slash commands: (trigger, text).
    pub snippets: Vec<(String, String)>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            date_format: "D MMM YYYY".into(),
            time_format: "HH:mm".into(),
            reminder_notifications: true,
            countdown_notifications: true,
            snippets: Vec::new(),
        }
    }
}

/// Snippets taken (more than anyone has; keeps a strange file small).
const MAX_SNIPPETS: usize = 200;
const MAX_SNIPPET_TEXT: usize = 10_000;

fn parse_prefs(v: &Value) -> Prefs {
    let d = Prefs::default();
    let format = |key: &str, default: String| {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 100)
            .map_or(default, String::from)
    };
    let snippets = v
        .get("snippets")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|s| {
                    let trigger = s.get("trigger")?.as_str()?.trim().trim_start_matches('/');
                    let text = s.get("text")?.as_str()?;
                    (!trigger.is_empty()
                        && trigger.len() <= 64
                        && !trigger.contains(char::is_whitespace)
                        && text.len() <= MAX_SNIPPET_TEXT)
                        .then(|| (trigger.to_string(), text.to_string()))
                })
                .take(MAX_SNIPPETS)
                .collect()
        })
        .unwrap_or_default();
    Prefs {
        date_format: format("dateFormat", d.date_format),
        time_format: format("timeFormat", d.time_format),
        reminder_notifications: v
            .get("reminderNotifications")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        countdown_notifications: v
            .get("countdownNotifications")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        snippets,
    }
}

/// Reads `notesFolder`, `aiAllowEdits` and the writing preferences ([`Prefs`]);
/// every other key is ignored, and a value of the wrong type counts as missing.
pub fn parse_settings(text: &str) -> Result<Settings, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !v.is_object() {
        return Err("expected a JSON object".into());
    }
    Ok(Settings {
        prefs: parse_prefs(&v),
        notes_folder: v
            .get("notesFolder")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        ai_allow_edits: v
            .get("aiAllowEdits")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn read_settings(path: &Path) -> Result<Settings, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "Notter's settings file wasn't found at {}. Open Notter and choose a notes folder \
                 (or start notter-mcp with --notes <folder>).",
                path.display()
            ));
        }
        Err(e) => {
            return Err(format!(
                "Couldn't read Notter's settings file {}: {e}",
                path.display()
            ));
        }
    };
    parse_settings(&text).map_err(|e| {
        format!(
            "Couldn't read Notter's settings file {}: {e}",
            path.display()
        )
    })
}

fn absolute(p: PathBuf) -> PathBuf {
    std::path::absolute(&p).unwrap_or(p)
}

/// Where everything comes from, decided once at startup.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    notes: Option<PathBuf>,
    settings: Option<PathBuf>,
    allow_edits: bool,
    /// `None`: keep the index in memory only.
    pub index_dir: Option<PathBuf>,
    /// Notter's version history folder (`<app data>/history`). `None`: AI
    /// edits aren't recorded there.
    pub history_dir: Option<PathBuf>,
}

/// The live configuration (settings re-read).
#[derive(Debug, Clone, PartialEq)]
pub struct Current {
    /// The notes folder, or a message explaining why there is none.
    pub notes_dir: Result<PathBuf, String>,
    pub allow_edits: bool,
    /// From Notter's settings (defaults with `--notes` alone).
    pub prefs: Prefs,
}

impl Config {
    /// `exe` is the path of this program (for the defaults next to it).
    pub fn new(args: Args, exe: Option<&Path>) -> Self {
        let exe_dir = exe.and_then(Path::parent);
        let settings = match (args.settings, &args.notes) {
            (Some(s), _) => Some(absolute(s)),
            // An explicit notes folder means "don't look at the app's settings".
            (None, Some(_)) => None,
            (None, None) => exe_dir.map(default_settings_path),
        };
        // The app keeps its history next to its settings file.
        let history_dir = args.history_dir.map(absolute).or_else(|| {
            settings
                .as_deref()
                .and_then(Path::parent)
                .map(|d| d.join("history"))
        });
        Self {
            notes: args.notes.map(absolute),
            settings,
            allow_edits: args.allow_edits,
            index_dir: args
                .index_dir
                .map(absolute)
                .or_else(|| exe_dir.map(|d| d.join("index"))),
            history_dir,
        }
    }

    pub fn settings_file(&self) -> Option<&Path> {
        self.settings.as_deref()
    }

    /// True when the editing tools can come and go while running (they follow
    /// the app's setting), so clients should be told when the tool list changes.
    pub fn edits_follow_settings(&self) -> bool {
        !self.allow_edits && self.settings.is_some()
    }

    pub fn current(&self) -> Current {
        let settings = self.settings.as_deref().map(read_settings);
        let allow_edits = self.allow_edits || matches!(&settings, Some(Ok(s)) if s.ai_allow_edits);
        let prefs = match &settings {
            Some(Ok(s)) => s.prefs.clone(),
            _ => Prefs::default(),
        };
        let notes_dir = match (&self.notes, settings) {
            (Some(dir), _) => Ok(dir.clone()),
            (None, Some(Ok(s))) => s
                .notes_folder
                .map(|f| absolute(PathBuf::from(f)))
                .ok_or_else(|| {
                    "No notes folder is set up in Notter yet. Open Notter and choose where to keep \
                 your notes (or start notter-mcp with --notes <folder>)."
                        .to_string()
                }),
            (None, Some(Err(e))) => Err(e),
            (None, None) => Err(
                "No notes folder is configured. Start notter-mcp with --notes <folder> \
                 (or --settings <Notter's settings.json>)."
                    .to_string(),
            ),
        };
        Current {
            notes_dir,
            allow_edits,
            prefs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_flags() {
        assert_eq!(parse(&[]).unwrap(), Command::Run(Args::default()));
        assert_eq!(
            parse(&[
                "--notes",
                "/n",
                "--allow-edits",
                "--index-dir=/i",
                "--settings",
                "s.json",
                "--history-dir",
                "/h"
            ])
            .unwrap(),
            Command::Run(Args {
                notes: Some("/n".into()),
                settings: Some("s.json".into()),
                allow_edits: true,
                index_dir: Some("/i".into()),
                history_dir: Some("/h".into()),
            })
        );
        assert_eq!(
            parse(&["--notes=/a b"]).unwrap(),
            Command::Run(Args {
                notes: Some("/a b".into()),
                ..Default::default()
            })
        );
        assert_eq!(parse(&["--help"]).unwrap(), Command::Help);
        assert_eq!(parse(&["-V"]).unwrap(), Command::Version);
    }

    #[test]
    fn rejects_bad_flags() {
        assert!(
            parse(&["--notes"])
                .unwrap_err()
                .contains("--notes needs a value")
        );
        assert!(parse(&["--notes", "--allow-edits"]).is_err());
        assert!(parse(&["--notes="]).is_err());
        assert!(parse(&["--allow-edits=yes"]).is_err());
        assert!(parse(&["--nope"]).unwrap_err().contains("unknown argument"));
        assert!(parse(&["notes"]).is_err());
    }

    #[test]
    fn settings_file_keys() {
        let s = parse_settings(r##"{"notesFolder":"C:\\Users\\me\\Notes","aiAllowEdits":true,"accent":"#fff","sync":{}}"##).unwrap();
        assert_eq!(s.notes_folder.as_deref(), Some("C:\\Users\\me\\Notes"));
        assert!(s.ai_allow_edits);
        let s = parse_settings(r#"{"notesFolder":null,"aiAllowEdits":"yes"}"#).unwrap();
        assert_eq!(s, Settings::default());
        let s = parse_settings(
            r##"{"dateFormat":"dddd, D MMMM","timeFormat":" h:mm a ","reminderNotifications":false,
               "snippets":[{"trigger":"/meeting","text":"Meeting {date}"},{"trigger":"two words","text":"x"},{"trigger":"sig"}]}"##,
        )
        .unwrap();
        assert_eq!(s.prefs.date_format, "dddd, D MMMM");
        assert_eq!(s.prefs.time_format, "h:mm a");
        assert!(!s.prefs.reminder_notifications);
        assert_eq!(
            s.prefs.snippets,
            vec![("meeting".to_string(), "Meeting {date}".to_string())]
        );
        assert_eq!(
            parse_settings(r#"{"notesFolder":"  "}"#)
                .unwrap()
                .notes_folder,
            None
        );
        assert!(parse_settings("not json").is_err());
        assert!(parse_settings("[]").is_err());
    }

    #[test]
    fn default_paths_next_to_the_program() {
        let exe = Path::new("/data/notter/addons/notter-mcp");
        assert_eq!(
            default_settings_path(exe.parent().unwrap()),
            Path::new("/data/notter/settings.json")
        );
        let c = Config::new(Args::default(), Some(exe));
        assert_eq!(
            c.settings_file(),
            Some(Path::new("/data/notter/settings.json"))
        );
        assert_eq!(
            c.index_dir.as_deref(),
            Some(Path::new("/data/notter/addons/index"))
        );
        assert_eq!(
            c.history_dir.as_deref(),
            Some(Path::new("/data/notter/history"))
        );
        assert!(c.edits_follow_settings());

        // --notes alone: the app's settings aren't consulted.
        let c = Config::new(
            Args {
                notes: Some("/n".into()),
                ..Default::default()
            },
            Some(exe),
        );
        assert_eq!(c.settings_file(), None);
        assert_eq!(c.history_dir, None);
        assert!(!c.edits_follow_settings());
        assert_eq!(
            c.current(),
            Current {
                notes_dir: Ok("/n".into()),
                allow_edits: false,
                prefs: Prefs::default(),
            }
        );

        // --allow-edits forces editing on.
        let c = Config::new(
            Args {
                notes: Some("/n".into()),
                allow_edits: true,
                ..Default::default()
            },
            None,
        );
        assert!(c.current().allow_edits);
        assert_eq!(c.index_dir, None);

        // Nothing known at all: a clear message.
        let c = Config::new(Args::default(), None);
        assert!(c.current().notes_dir.unwrap_err().contains("--notes"));
    }

    #[test]
    fn reads_settings_each_time() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        let c = Config::new(
            Args {
                settings: Some(file.clone()),
                ..Default::default()
            },
            None,
        );
        assert!(c.current().notes_dir.unwrap_err().contains("wasn't found"));
        std::fs::write(&file, r#"{"theme":"dark"}"#).unwrap();
        let cur = c.current();
        assert!(
            cur.notes_dir
                .unwrap_err()
                .contains("No notes folder is set up")
        );
        assert!(!cur.allow_edits);
        let notes = tmp.path().join("Notes");
        std::fs::write(
            &file,
            serde_json::json!({"notesFolder": notes, "aiAllowEdits": true}).to_string(),
        )
        .unwrap();
        assert_eq!(
            c.current(),
            Current {
                notes_dir: Ok(notes),
                allow_edits: true,
                prefs: Prefs::default(),
            }
        );
    }
}
