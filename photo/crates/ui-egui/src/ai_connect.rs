//! Help ▸ Connect AI Apps…: registers this app's MCP server (`<exe>-cli mcp --headless` with one
//! folder as both automation roots, the headless session of `docs/mcp.md`) in the settings of the
//! AI apps found on this computer, so that people who are not developers never edit those files by
//! hand. Fork-only (the NTM Digital / Pixel Digital builds).
//!
//! - **Claude Desktop**: `claude_desktop_config.json`, under `mcpServers` (JSON). Where it keeps
//!   that file depends on how it was installed: `%APPDATA%\Claude` for the classic installer,
//!   `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude` for the packaged (MSIX) one,
//!   `%LOCALAPPDATA%\Claude-Data\claude_*` for builds that keep their data there, and
//!   `~/Library/Application Support/Claude` on macOS. Every one of those folders that exists gets
//!   the entry; a folder this Claude does not read only holds a file nobody uses.
//! - **ChatGPT desktop**, and the Codex CLI and IDE extension, which share its settings:
//!   `config.toml` in `%CODEX_HOME%`, else `~/.codex`, under `[mcp_servers.<name>]` (TOML). Codex
//!   gives a tool 60 seconds unless told otherwise, too short for a large export, so a missing
//!   `tool_timeout_sec` is set to half an hour (and `startup_timeout_sec` to a minute, for a first
//!   start under a virus scan).
//! - **Cursor**: `~/.cursor/mcp.json`, under `mcpServers` (JSON).
//!
//! The folder: a headless session opens and saves files only inside the folders its two root flags
//! name (`--automation-read-root`, `--automation-write-root`), and reads no saved preference for
//! them, so the entry always carries both flags with the one folder the person chose. Each argument
//! is an item of its own in the settings (a JSON or TOML array), so a folder with spaces or
//! non-ASCII letters needs no quoting.
//!
//! An app is connected only when its settings folder exists: it is installed and was opened once.
//! Connecting keeps everything else in each file (the app's own preferences, other MCP servers,
//! the comments and layout of a TOML file) and copies the file to `<file>.bak` before changing it
//! (`.bak2`, `.bak3`, … when there is one: a copy is never overwritten).
//! It also drops the entries an uninstalled copy of this image editor left behind (their program is
//! gone, so the app would only report a failed server) and other entries that run this same program
//! under another name. Only this image editor's command-line tool counts for that
//! ([`is_photo_cli`]): the video editor of the same brand writes to the same files, and its entry
//! is never touched. A file that cannot be read is left alone until the person asks to replace it.
//! For any other AI app, the window shows the entry in the `mcpServers` form most of them take,
//! with a button that copies it.
//!
//! Only a person connects: Connect is refused to an agent and to synthetic input, because it changes
//! other apps' settings outside the automation folders and names the folder agents may use. The
//! command takes no parameters for the same reason: the program, the files and the folder are never
//! a request's to choose.
//!
//! The functions up to [`connect`] mirror the video editor's module of the same name (there the
//! arguments are fixed, here they carry the folder), so both can move into one shared crate later.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use toml_edit::{Item, Table};

#[cfg(test)]
mod tests;
mod window;
#[cfg(test)]
mod window_tests;

pub(crate) use window::{family, run};

/// The Help menu command.
pub const COMMAND: &str = "help.connectAiApps";
/// The start of what the AI app runs the CLI with: the MCP server on a session of its own, without
/// a window. Plain `mcp` would drive the open window once agents are let in (Preferences ▸ AI
/// Integrations).
pub const ARGS: [&str; 2] = ["mcp", "--headless"];
/// The flag before the folder the session may open files from.
pub const READ_ROOT: &str = "--automation-read-root";
/// The flag before the folder the session may save files to.
pub const WRITE_ROOT: &str = "--automation-write-root";
/// Seconds Codex lets one tool call run (its own default is 60).
pub const TOOL_TIMEOUT_SECS: i64 = 1800;
/// Seconds Codex waits for the server to start (its own default is 10).
pub const STARTUP_TIMEOUT_SECS: i64 = 60;

/// An AI app whose settings can hold this app's MCP server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiApp {
    Claude,
    /// ChatGPT desktop and the Codex CLI / IDE extension (one settings file).
    Codex,
    Cursor,
}

/// The apps this window knows, in the order it lists them.
pub const APPS: [AiApp; 3] = [AiApp::Claude, AiApp::Codex, AiApp::Cursor];

impl AiApp {
    /// The product's name (not translated).
    pub fn name(self) -> &'static str {
        match self {
            AiApp::Claude => "Claude Desktop",
            AiApp::Codex => "ChatGPT desktop / Codex",
            AiApp::Cursor => "Cursor",
        }
    }

    /// The settings file in each of its folders.
    pub fn file(self) -> &'static str {
        match self {
            AiApp::Claude => "claude_desktop_config.json",
            AiApp::Codex => "config.toml",
            AiApp::Cursor => "mcp.json",
        }
    }
}

/// A settings folder of one AI app.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub app: AiApp,
    pub dir: String,
}

/// A settings file that now holds this app's entry.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connected {
    pub app: AiApp,
    pub path: String,
}

/// What a Connect did.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// The name the AI apps list this app's tools under.
    pub server: String,
    /// The command-line tool they run; empty when it is missing.
    pub cli: String,
    /// The folder they may open and save pictures in; empty when it could not be used.
    pub folder: String,
    /// The settings folders that were looked at (Replace uses them again).
    pub targets: Vec<Target>,
    /// Settings files that now hold the entry.
    pub connected: Vec<Connected>,
    /// Entries taken out: an uninstalled copy's, or this program's under another name.
    pub removed: Vec<String>,
    /// Settings files left as they were because they could not be read, with the reason.
    pub broken: Vec<(String, String)>,
    /// Why nothing could be connected, or which settings files could not be changed while others
    /// were; empty when all went well.
    pub error: String,
}

impl Report {
    /// The apps that were connected, each once, in [`APPS`] order.
    pub fn connected_apps(&self) -> Vec<AiApp> {
        APPS.into_iter().filter(|a| self.connected.iter().any(|c| c.app == *a)).collect()
    }

    /// The apps with no settings folder on this computer.
    pub fn missing_apps(&self) -> Vec<AiApp> {
        missing_apps(&self.targets)
    }
}

/// The apps none of `targets` belongs to: they have no settings folder on this computer.
pub fn missing_apps(targets: &[Target]) -> Vec<AiApp> {
    APPS.into_iter().filter(|a| !targets.iter().any(|t| t.app == *a)).collect()
}

/// The apps `targets` belong to, each once, in [`APPS`] order.
pub fn found_apps(targets: &[Target]) -> Vec<AiApp> {
    APPS.into_iter().filter(|a| targets.iter().any(|t| t.app == *a)).collect()
}

/// The name the AI apps list the tools under: the brand's program name, such as
/// `pixeldigital-photo`.
pub fn server_name() -> &'static str {
    ntm_brand::photo::EXE
}

/// The file name of the command-line tool as installed, such as `pixeldigital-photo-cli.exe`.
pub fn cli_name() -> String {
    format!("{}-cli{}", ntm_brand::photo::EXE, std::env::consts::EXE_SUFFIX)
}

/// The command-line tool beside the running app: `<exe>-cli.exe` as installed, or `photocraft-cli`
/// in a developer build.
pub fn cli_beside(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    [cli_name(), format!("photocraft-cli{}", std::env::consts::EXE_SUFFIX)].into_iter().map(|name| dir.join(name)).find(|p| p.is_file())
}

/// What the AI app runs the CLI with to work in `folder`: [`ARGS`], then the folder as the place
/// the session may open from and as the place it may save to.
pub fn server_args(folder: &str) -> Vec<String> {
    [ARGS[0], ARGS[1], READ_ROOT, folder, WRITE_ROOT, folder].map(str::to_owned).to_vec()
}

/// `text` as the folder the entry names: an existing folder given by its full path, without the
/// quotes a pasted path may come in (Explorer's "Copy as path" adds them) or the separator a person
/// may have typed after it (a drive's root keeps its own). `Err` says what to do when it cannot be
/// used: the command-line tool refuses to start with a root that is missing.
pub fn usable_folder(text: &str) -> Result<String, String> {
    let text = text.trim();
    let text = text.strip_prefix('"').and_then(|inner| inner.strip_suffix('"')).unwrap_or(text).trim();
    if text.is_empty() {
        return Err(tl!("Choose the folder the AI apps may use.").to_string());
    }
    let folder: PathBuf = Path::new(text).components().collect();
    if !folder.is_absolute() {
        return Err(tl!("Give the folder's full path, or choose the folder with Browse…").to_string());
    }
    if !folder.is_dir() {
        return Err(crate::i18n::fmt(tl!("This folder does not exist: {folder}"), &[("folder", &folder.display().to_string())]));
    }
    Ok(folder.display().to_string())
}

/// The folder a first Connect offers: the person's Pictures folder, read from the environment
/// variables `env` returns. Windows keeps it in the profile folder, or in OneDrive when the
/// pictures are backed up there; the home folder stands in when neither has one. `None` when no
/// such folder exists: the person chooses one.
pub fn pictures_folder(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let var = |k: &str| env(k).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
    let home = var("USERPROFILE").or_else(|| var("HOME"));
    let clouds = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(var);
    let pictures: Vec<PathBuf> = home.iter().cloned().chain(clouds).map(|dir| dir.join("Pictures")).collect();
    pictures.into_iter().chain(home).find(|dir| dir.is_absolute() && dir.is_dir())
}

/// The settings folders of every known AI app that exist on this computer, read from the
/// environment variables `env` returns (see the module docs for the places).
pub fn find_targets(env: &dyn Fn(&str) -> Option<String>) -> Vec<Target> {
    let var = |k: &str| env(k).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
    let target = |app, dir: PathBuf| Target { app, dir: dir.display().to_string() };
    let mut out: Vec<Target> = claude_dirs(env).into_iter().map(|d| target(AiApp::Claude, d)).collect();
    // Windows names the home folder USERPROFILE; HOME is the others' (and Git Bash's)
    let home = var("USERPROFILE").or_else(|| var("HOME"));
    let codex = var("CODEX_HOME").or_else(|| home.as_ref().map(|h| h.join(".codex")));
    if let Some(dir) = codex.filter(|d| d.is_dir()) {
        out.push(target(AiApp::Codex, dir));
    }
    if let Some(dir) = home.map(|h| h.join(".cursor")).filter(|d| d.is_dir()) {
        out.push(target(AiApp::Cursor, dir));
    }
    out
}

/// Claude Desktop's settings folders that exist on this computer.
pub fn claude_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let var = |k: &str| env(k).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
    if let Some(appdata) = var("APPDATA") {
        out.push(appdata.join("Claude"));
    }
    if let Some(local) = var("LOCALAPPDATA") {
        for dir in subdirs(&local.join("Packages"), "claude_") {
            out.push(dir.join("LocalCache").join("Roaming").join("Claude"));
        }
        out.extend(subdirs(&local.join("Claude-Data"), "claude"));
    }
    if let Some(home) = var("HOME") {
        out.push(home.join("Library").join("Application Support").join("Claude"));
        if var("XDG_CONFIG_HOME").is_none() {
            out.push(home.join(".config").join("Claude"));
        }
    }
    if let Some(config) = var("XDG_CONFIG_HOME") {
        out.push(config.join("Claude"));
    }
    out.retain(|d| d.is_dir());
    out.dedup();
    out
}

/// The folders in `dir` whose names start with `prefix`, ignoring case, in name order (none when
/// `dir` cannot be read).
fn subdirs(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<PathBuf> =
        entries.flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(prefix)).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    found.sort();
    found
}

/// Whether `command` runs a copy of this image editor's command-line tool, whatever its brand. The
/// video editor's tool (`<brand>-editor-cli`) is not one: its entries are never looked at.
fn is_photo_cli(command: &str) -> bool {
    let name = command.rsplit(['/', '\\']).next().unwrap_or(command).to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    name.ends_with("-photo-cli") || name == "photocraft-cli"
}

/// Whether two program paths name the same file (case and slash direction aside on Windows).
fn same_program(a: &str, b: &str) -> bool {
    if cfg!(windows) { a.replace('/', "\\").eq_ignore_ascii_case(&b.replace('/', "\\")) } else { a == b }
}

/// Whether `command` names a file that is gone. A bare program name is found on `PATH` by the AI
/// app, so nothing here can say it is gone.
fn gone(command: &str, exists: &dyn Fn(&str) -> bool) -> bool {
    command.contains(['/', '\\']) && !exists(command)
}

/// Whether an entry running `command` under `name` is stale next to this app's `server` running
/// `cli`: another copy of the image editor that is gone, or this same program under another name.
fn stale(name: &str, command: &str, server: &str, cli: &str, exists: &dyn Fn(&str) -> bool) -> bool {
    name != server && is_photo_cli(command) && (same_program(command, cli) || gone(command, exists))
}

/// What a `register_*` function returns: the new text (`None` when nothing changed) and the names
/// of the entries taken out ([`Report::removed`]).
pub type Registered = (Option<String>, Vec<String>);

/// The JSON settings `text` (Claude Desktop, Cursor) with `server` registered under `mcpServers` to
/// run `cli` with `args`. `Err` when `text` is not a JSON object (with the line and column), so it
/// is never overwritten by mistake. `exists` says whether a program file is there.
pub fn register_json(text: &str, server: &str, cli: &str, args: &[String], exists: &dyn Fn(&str) -> bool) -> Result<Registered, String> {
    // Notepad may save a byte-order mark, which no JSON reader accepts
    let text = text.trim_start_matches('\u{feff}');
    let mut root = if text.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str::<Value>(text).map_err(|e| {
            crate::i18n::fmt(tl!("not valid JSON at line {line}, column {column}"), &[("line", &e.line().to_string()), ("column", &e.column().to_string())])
        })?
    };
    let Some(settings) = root.as_object_mut() else { return Err(tl!("not a JSON object").to_string()) };
    let servers = settings.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
    let Some(servers) = servers.as_object_mut() else { return Err(tl!("its \"mcpServers\" is not a JSON object").to_string()) };
    let removed: Vec<String> = servers
        .iter()
        .filter_map(|(name, entry)| {
            let command = entry.get("command").and_then(Value::as_str)?;
            stale(name, command, server, cli, exists).then(|| name.clone())
        })
        .collect();
    for name in &removed {
        servers.remove(name);
    }
    let wanted = json!({"command": cli, "args": args});
    if servers.get(server) == Some(&wanted) && removed.is_empty() {
        return Ok((None, removed));
    }
    servers.insert(server.to_string(), wanted);
    let mut out = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok((Some(out), removed))
}

/// The table under `key` in `parent`, made a table if it is written inline (`{ … }`) and created
/// when missing. `None` when `key` holds something that is not a table.
fn child_table<'a>(parent: &'a mut Table, key: &str, implicit: bool) -> Option<&'a mut Table> {
    if !parent.contains_key(key) {
        let mut t = Table::new();
        // an implicit table prints no `[mcp_servers]` header of its own, only its sub-tables
        t.set_implicit(implicit);
        parent.insert(key, Item::Table(t));
    }
    let item = parent.get_mut(key)?;
    if let Some(inline) = item.as_inline_table() {
        *item = Item::Table(inline.clone().into_table());
    }
    item.as_table_mut()
}

/// The TOML settings `text` (ChatGPT desktop / Codex) with `server` registered under
/// `[mcp_servers.<server>]` to run `cli` with `args`, with room for long tools
/// ([`TOOL_TIMEOUT_SECS`]) unless the person set their own. Everything else keeps its text,
/// comments and order. `Err` when `text` is not valid TOML (with where it breaks).
pub fn register_toml(text: &str, server: &str, cli: &str, args: &[String], exists: &dyn Fn(&str) -> bool) -> Result<Registered, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
        let why = e.to_string();
        crate::i18n::fmt(tl!("not valid TOML ({why})"), &[("why", why.lines().next().unwrap_or_default().trim())])
    })?;
    let root = doc.as_table_mut();
    if root.get("mcp_servers").is_some_and(|i| !i.is_table_like()) {
        return Err(tl!("its \"mcp_servers\" is not a table").to_string());
    }
    let Some(servers) = child_table(root, "mcp_servers", true) else { return Err(tl!("its \"mcp_servers\" is not a table").to_string()) };
    let removed: Vec<String> = servers
        .iter()
        .filter_map(|(name, entry)| {
            let command = entry.as_table_like()?.get("command")?.as_str()?;
            stale(name, command, server, cli, exists).then(|| name.to_string())
        })
        .collect();
    for name in &removed {
        servers.remove(name);
    }
    if servers.get(server).is_some_and(|i| !i.is_table_like()) {
        servers.remove(server);
    }
    let Some(entry) = child_table(servers, server, false) else { return Err(tl!("its \"mcp_servers\" is not a table").to_string()) };
    // only what is missing or different is written: the person's own keys (env, timeouts) stay
    if entry.get("command").and_then(Item::as_str) != Some(cli) {
        entry.insert("command", toml_edit::value(cli));
    }
    let args_ok = entry.get("args").and_then(Item::as_array).is_some_and(|a| a.iter().map(|v| v.as_str()).eq(args.iter().map(|arg| Some(arg.as_str()))));
    if !args_ok {
        entry.insert("args", toml_edit::value(toml_edit::Array::from_iter(args.iter().map(String::as_str))));
    }
    if !entry.contains_key("tool_timeout_sec") {
        entry.insert("tool_timeout_sec", toml_edit::value(TOOL_TIMEOUT_SECS));
    }
    if !entry.contains_key("startup_timeout_sec") {
        entry.insert("startup_timeout_sec", toml_edit::value(STARTUP_TIMEOUT_SECS));
    }
    let mut out = doc.to_string();
    if out == text {
        return Ok((None, removed));
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok((Some(out), removed))
}

/// The entry for any other AI app, in the `mcpServers` form most of them take.
pub fn snippet(server: &str, cli: &str, args: &[String]) -> String {
    let v = json!({"mcpServers": {server: {"command": cli, "args": args}}});
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// Register this app, working in `folder`, in the settings file of each of `targets`. A file that
/// cannot be read is left alone and listed in [`Report::broken`], unless `replace_broken`: then it
/// is copied to `.bak` (`back_up`) and started afresh with this app's entry.
pub fn connect(targets: &[Target], cli: Option<&Path>, folder: &str, replace_broken: bool) -> Report {
    let mut report = Report {
        server: server_name().to_string(),
        cli: cli.map(|c| c.display().to_string()).unwrap_or_default(),
        targets: targets.to_vec(),
        ..Report::default()
    };
    if cli.is_none() {
        report.error = crate::i18n::fmt(
            tl!("The command-line tool ({name}) is missing from this app's folder. Install {product} again, then try once more."),
            &[("name", &cli_name()), ("product", ntm_brand::photo::PRODUCT)],
        );
        return report;
    }
    match usable_folder(folder) {
        Ok(folder) => report.folder = folder,
        Err(why) => {
            report.error = why;
            return report;
        }
    }
    if targets.is_empty() {
        report.error = no_app_found();
        return report;
    }
    let args = server_args(&report.folder);
    let mut failures: Vec<String> = Vec::new();
    for t in targets {
        let path = Path::new(&t.dir).join(t.app.file());
        match connect_file(&path, t.app, &report.cli, &args, replace_broken) {
            Ok(removed) => {
                report.connected.push(Connected { app: t.app, path: path.display().to_string() });
                for name in removed {
                    if !report.removed.contains(&name) {
                        report.removed.push(name);
                    }
                }
            }
            Err(FileError::Broken(why)) => report.broken.push((path.display().to_string(), why)),
            Err(FileError::Io(why)) => failures.push(format!("{}: {why}", path.display())),
        }
    }
    // a file that could not be read or written is named even when the other apps were connected
    if !failures.is_empty() {
        report.error = crate::i18n::fmt(tl!("The AI apps' settings could not be changed: {why}"), &[("why", &failures.join("; "))]);
    }
    report
}

/// What the window says when none of the apps it can set up is on this computer.
pub fn no_app_found() -> String {
    tl!(
        "No AI app that this window can set up was found on this computer. Install Claude Desktop (claude.ai/download), ChatGPT desktop or Cursor, open it once, then try again. For another AI app, copy the settings below into it."
    )
    .to_string()
}

enum FileError {
    /// Not readable as JSON / TOML: left as it was.
    Broken(String),
    /// Reading or writing failed.
    Io(String),
}

/// NTMapp: copies the file `path`, which holds `old`, beside it: to `.bak`, or to the first of `.bak2`, `.bak3`, …
/// that is free. A copy is never overwritten: it may be all that is left of a damaged file, and the video editor of
/// the same brand keeps its copies of the same files under the same names.
fn back_up(path: &Path, old: &str) -> std::io::Result<()> {
    let mut number = 1u32;
    loop {
        let mut copy = path.as_os_str().to_owned();
        copy.push(".bak");
        if number > 1 {
            copy.push(number.to_string());
        }
        let copy = PathBuf::from(copy);
        if !copy.try_exists()? {
            return std::fs::copy(path, copy).map(drop);
        }
        if std::fs::read(&copy).is_ok_and(|kept| kept == old.as_bytes()) {
            return Ok(());
        }
        number += 1;
    }
}

/// Register this app in one settings file; returns the entries taken out.
fn connect_file(path: &Path, app: AiApp, cli: &str, args: &[String], replace_broken: bool) -> Result<Vec<String>, FileError> {
    let old = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(FileError::Io(e.to_string())),
    };
    let exists = |p: &str| Path::new(p).is_file();
    let server = server_name();
    let register = match app {
        AiApp::Codex => register_toml,
        AiApp::Claude | AiApp::Cursor => register_json,
    };
    let (new, removed) = match register(old.as_deref().unwrap_or_default(), server, cli, args, &exists) {
        Ok(r) => r,
        Err(why) if !replace_broken => return Err(FileError::Broken(why)),
        Err(_) => register("", server, cli, args, &exists).map_err(FileError::Broken)?,
    };
    let Some(new) = new else { return Ok(removed) };
    if let Some(old) = &old {
        back_up(path, old).map_err(|e| FileError::Io(e.to_string()))?;
    }
    // write beside it, then swap it in: a failed write never leaves the app a half-written file
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, new).map_err(|e| FileError::Io(e.to_string()))?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        FileError::Io(e.to_string())
    })?;
    Ok(removed)
}
