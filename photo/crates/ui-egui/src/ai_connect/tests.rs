//! The settings files: what Connect writes for each AI app, what it keeps and what it drops.

use super::*;

const SERVER: &str = "pixeldigital-photo";
const CLI: &str = r"C:\Users\u\AppData\Local\Programs\PixelDigital\PixelDigitalPhoto\pixeldigital-photo-cli.exe";
/// A folder as a person's computer has them: a space in the user's name and letters outside ASCII.
const FOLDER: &str = r"C:\Users\Mai Anh\Pictures\Ảnh cưới";

fn nothing_exists(_: &str) -> bool {
    false
}

fn args() -> Vec<String> {
    server_args(FOLDER)
}

fn json_register(text: &str, exists: &dyn Fn(&str) -> bool) -> Registered {
    register_json(text, SERVER, CLI, &args(), exists).unwrap()
}

fn toml_register(text: &str, exists: &dyn Fn(&str) -> bool) -> Registered {
    register_toml(text, SERVER, CLI, &args(), exists).unwrap()
}

fn servers(text: &str) -> Map<String, Value> {
    let v: Value = serde_json::from_str(text).unwrap();
    v["mcpServers"].as_object().unwrap().clone()
}

fn toml_servers(text: &str) -> toml_edit::Table {
    let doc: toml_edit::DocumentMut = text.parse().unwrap();
    doc["mcp_servers"].as_table().unwrap().clone()
}

fn toml_args(entry: &Item) -> Vec<String> {
    entry["args"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect()
}

#[test]
fn an_empty_or_missing_file_gets_just_this_server() {
    for text in ["", "  \n", "{}"] {
        let (out, removed) = json_register(text, &nothing_exists);
        let s = servers(&out.unwrap());
        assert_eq!(s.len(), 1);
        assert_eq!(s[SERVER], json!({"command": CLI, "args": ["mcp", "--headless", "--automation-read-root", FOLDER, "--automation-write-root", FOLDER]}));
        assert!(removed.is_empty());
    }
}

/// The folder is one argument whatever it holds: the AI app starts the program with the array's
/// items as they are, so nothing may split at the space or change a letter.
#[test]
fn a_folder_with_spaces_and_other_alphabets_stays_one_argument_in_both_formats() {
    for folder in [FOLDER, "/home/mai anh/Ảnh cưới", r"D:\Công việc\ảnh 2026 (bản 'cuối')", r#"C:\a "b"\c"#] {
        let args = server_args(folder);
        assert_eq!(args.len(), 6);
        assert_eq!([&args[3], &args[5]], [folder, folder]);
        let (out, _) = register_json("", SERVER, CLI, &args, &nothing_exists).unwrap();
        let out = out.unwrap();
        assert_eq!(servers(&out)[SERVER]["args"], json!(args), "{out}");
        assert_eq!(register_json(&out, SERVER, CLI, &args, &nothing_exists).unwrap(), (None, vec![]), "written and read back the same");
        let (out, _) = register_toml("", SERVER, CLI, &args, &nothing_exists).unwrap();
        let out = out.unwrap();
        assert_eq!(toml_args(&toml_servers(&out)[SERVER]), args, "{out}");
        assert_eq!(register_toml(&out, SERVER, CLI, &args, &nothing_exists).unwrap(), (None, vec![]), "written and read back the same");
        let shown: Value = serde_json::from_str(&snippet(SERVER, CLI, &args)).unwrap();
        assert_eq!(shown["mcpServers"][SERVER], json!({"command": CLI, "args": args}));
    }
}

#[test]
fn claudes_own_settings_and_other_servers_are_kept() {
    let text = r#"{
  "coworkUserFilesPath": "C:\\Users\\u\\Claude",
  "preferences": {"menuBarEnabled": false, "sidebarMode": "chat"},
  "mcpServers": {"other": {"command": "node", "args": ["server.js"], "env": {"K": "v"}}}
}"#;
    let (out, _) = json_register(text, &nothing_exists);
    let v: Value = serde_json::from_str(&out.unwrap()).unwrap();
    assert_eq!(v["coworkUserFilesPath"], r"C:\Users\u\Claude");
    assert_eq!(v["preferences"], json!({"menuBarEnabled": false, "sidebarMode": "chat"}));
    assert_eq!(v["mcpServers"]["other"], json!({"command": "node", "args": ["server.js"], "env": {"K": "v"}}));
    assert_eq!(v["mcpServers"][SERVER]["command"], CLI);
}

/// Both apps of a brand write to the same files. Whatever state the video editor's entry is in
/// (installed, uninstalled, another brand's, the upstream tool on `PATH`), Connect here leaves it
/// exactly as it was.
#[test]
fn the_video_editors_entries_in_the_same_file_are_left_as_they_are() {
    let installed = r"C:\Users\u\AppData\Local\Programs\PixelDigital\PixelDigitalEditor\pixeldigital-editor-cli.exe";
    let uninstalled = r"C:\Users\u\AppData\Local\Programs\NTMDigital\NTMDigitalEditor\ntmdigital-editor-cli.exe";
    let editors = json!({
        "pixeldigital-editor": {"command": installed, "args": ["mcp", "--headless"]},
        "ntmdigital-editor": {"command": uninstalled, "args": ["mcp", "--headless"]},
        "filmcraft": {"command": "filmcraft-cli", "args": ["mcp"]},
    });
    let text = json!({"mcpServers": editors}).to_string();
    let exists = |p: &str| p == installed;
    let (out, removed) = json_register(&text, &exists);
    assert!(removed.is_empty(), "{removed:?}");
    let s = servers(&out.unwrap());
    for (name, entry) in editors.as_object().unwrap() {
        assert_eq!(&s[name], entry, "{name}");
    }
    assert!(s.contains_key(SERVER));

    let text = format!(
        "# the video editor\n[mcp_servers.pixeldigital-editor]\ncommand = '{installed}'\nargs = [\"mcp\", \"--headless\"]\ntool_timeout_sec = 1800\n\n[mcp_servers.ntmdigital-editor]\ncommand = '{uninstalled}'\nargs = [\"mcp\", \"--headless\"]\n\n[mcp_servers.ntmdigital-editor.env]\nA = \"1\"\n"
    );
    let (out, removed) = toml_register(&text, &exists);
    let out = out.unwrap();
    assert!(removed.is_empty(), "{removed:?}");
    assert!(out.starts_with(&text), "the editor's lines are untouched and this app's entry follows them:\n{out}");
    assert_eq!(toml_servers(&out)[SERVER]["command"].as_str(), Some(CLI));
}

#[test]
fn an_uninstalled_copys_entry_goes_and_an_installed_one_stays() {
    let ntm = r"C:\Users\u\AppData\Local\Programs\NTMDigital\NTMDigitalPhoto\ntmdigital-photo-cli.exe";
    let text = json!({"mcpServers": {
        "ntm-photo": {"command": ntm, "args": ["mcp"]},
        "unrelated-missing": {"command": r"C:\gone\tool.exe", "args": []},
        // the upstream tool by its bare name: the AI app finds it on PATH, so nothing says it is gone
        "photocraft": {"command": "photocraft-cli", "args": ["mcp", "--headless"]},
    }})
    .to_string();
    // NTM's copy was uninstalled: its entry would only fail in the AI app
    let (out, removed) = json_register(&text, &nothing_exists);
    assert_eq!(removed, ["ntm-photo"]);
    let s = servers(&out.unwrap());
    assert!(!s.contains_key("ntm-photo"));
    assert!(s.contains_key("unrelated-missing"), "only this image editor's tools are cleaned up");
    assert!(s.contains_key("photocraft"));
    // both brands installed side by side: each keeps its own entry
    let (out, removed) = json_register(&text, &|p| p == ntm);
    assert!(removed.is_empty());
    assert!(servers(&out.unwrap()).contains_key("ntm-photo"));
}

#[test]
fn the_same_program_under_another_name_is_not_listed_twice() {
    let other_case = CLI.to_uppercase();
    let text = json!({"mcpServers": {"my-photo": {"command": if cfg!(windows) { other_case.as_str() } else { CLI }, "args": ["mcp"]}}}).to_string();
    let (out, removed) = json_register(&text, &|_| true);
    assert_eq!(removed, ["my-photo"]);
    assert_eq!(servers(&out.unwrap()).keys().collect::<Vec<_>>(), [SERVER]);
}

#[test]
fn connecting_again_changes_nothing_and_another_folder_or_place_moves_the_entry() {
    let (first, _) = json_register("{}", &nothing_exists);
    let first = first.unwrap();
    assert_eq!(json_register(&first, &nothing_exists), (None, vec![]));
    // a moved install points the entry at the new place
    let moved = r"C:\Program Files\PixelDigital\PixelDigitalPhoto\pixeldigital-photo-cli.exe";
    let (out, _) = register_json(&first, SERVER, moved, &args(), &nothing_exists).unwrap();
    assert_eq!(servers(&out.unwrap())[SERVER]["command"], moved);
    // another folder replaces both roots, in JSON and in TOML
    let other = server_args(r"D:\Work");
    let (out, _) = register_json(&first, SERVER, CLI, &other, &nothing_exists).unwrap();
    assert_eq!(servers(&out.unwrap())[SERVER]["args"], json!(other));
    let (first, _) = toml_register("", &nothing_exists);
    let (out, _) = register_toml(&first.unwrap(), SERVER, CLI, &other, &nothing_exists).unwrap();
    assert_eq!(toml_args(&toml_servers(&out.unwrap())[SERVER]), other);
}

/// An entry written by hand without the folders starts a session that can open and save nothing:
/// connecting gives it both.
#[test]
fn an_entry_without_folders_gains_them() {
    let text = json!({"mcpServers": {SERVER: {"command": CLI, "args": ["mcp", "--headless"]}}}).to_string();
    let (out, removed) = json_register(&text, &|_| true);
    assert!(removed.is_empty());
    assert_eq!(servers(&out.unwrap())[SERVER], json!({"command": CLI, "args": args()}));
    let text = format!("[mcp_servers.{SERVER}]\ncommand = '{CLI}'\nargs = [\"mcp\", \"--headless\"]\ntool_timeout_sec = 90\n");
    let (out, _) = toml_register(&text, &|_| true);
    let e = toml_servers(&out.unwrap())[SERVER].clone();
    assert_eq!(toml_args(&e), args());
    assert_eq!(e["tool_timeout_sec"].as_integer(), Some(90), "the person's choice stays");
}

#[test]
fn a_byte_order_mark_is_read_and_not_written_back() {
    let (out, _) = json_register("\u{feff}{\"a\": 1}", &nothing_exists);
    let out = out.unwrap();
    assert!(!out.starts_with('\u{feff}'));
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["a"], 1);
    let (out, _) = toml_register("\u{feff}model = \"x\"\n", &nothing_exists);
    assert!(out.unwrap().starts_with("model = \"x\"\n"));
}

#[test]
fn damaged_settings_are_refused_with_where_they_break() {
    // the mistake people make by hand: a block pasted after the closing brace
    let text = "{\n  \"preferences\": {}\n}\n{ \"mcpServers\": {} }\n";
    let err = register_json(text, SERVER, CLI, &args(), &nothing_exists).unwrap_err();
    assert!(err.contains("line 4"), "{err}");
    for bad in ["[1, 2]", "\"text\"", "{\"mcpServers\": [1]}", "{\"a\": 1,}"] {
        assert!(register_json(bad, SERVER, CLI, &args(), &nothing_exists).is_err(), "{bad}");
    }
    let err = register_toml("[desktop]\nsansFontSize = 14\ncommand = C:\\x\n", SERVER, CLI, &args(), &nothing_exists).unwrap_err();
    assert!(err.contains("line 3"), "{err}");
    for bad in ["mcp_servers = 3\n", "mcp_servers = [1]\n", "[a]\nb = 1\n[a]\nb = 2\n"] {
        assert!(register_toml(bad, SERVER, CLI, &args(), &nothing_exists).is_err(), "{bad}");
    }
}

/// A ChatGPT desktop config.toml like a real one: its own servers, sub-tables, literal strings, and
/// this app's entry written by hand with the folder.
const CODEX_CONFIG: &str = r#"notify = [ "C:\\Program Files\\WindowsApps\\OpenAI.Codex\\codex-computer-use.exe", "turn-ended" ]

[plugins."browser@openai-bundled"]
enabled = true

[mcp_servers.node_repl]
args = []
command = 'C:\Program Files\WindowsApps\OpenAI.Codex\node_repl.exe'
startup_timeout_sec = 120

[mcp_servers.node_repl.env]
CODEX_HOME = 'C:\Users\u\.codex'

[windows]
sandbox = "elevated"

# set by hand
[mcp_servers.pixeldigital-photo]
command = 'C:\Users\u\AppData\Local\Programs\PixelDigital\PixelDigitalPhoto\pixeldigital-photo-cli.exe'
args = ["mcp", "--headless", "--automation-read-root", 'C:\Users\Mai Anh\Pictures\Ảnh cưới', "--automation-write-root", 'C:\Users\Mai Anh\Pictures\Ảnh cưới']
"#;

#[test]
fn chatgpts_config_keeps_every_line_and_only_gains_the_timeouts() {
    let (out, removed) = toml_register(CODEX_CONFIG, &nothing_exists);
    let out = out.unwrap();
    assert!(removed.is_empty());
    // the person's file, untouched up to the end of the entry they wrote, then the two timeouts
    assert_eq!(out, format!("{CODEX_CONFIG}tool_timeout_sec = {TOOL_TIMEOUT_SECS}\nstartup_timeout_sec = {STARTUP_TIMEOUT_SECS}\n"));
    let s = toml_servers(&out);
    assert_eq!(s["node_repl"]["startup_timeout_sec"].as_integer(), Some(120));
    assert_eq!(s["node_repl"]["env"]["CODEX_HOME"].as_str(), Some(r"C:\Users\u\.codex"));
    // connecting again changes nothing
    assert_eq!(toml_register(&out, &nothing_exists), (None, vec![]));
}

#[test]
fn chatgpts_config_gets_a_new_entry_and_loses_an_uninstalled_copys_with_its_sub_tables() {
    let ntm = r"C:\Program Files\NTMDigital\NTMDigitalPhoto\ntmdigital-photo-cli.exe";
    let text = format!(
        "model = \"gpt-5\"\n\n[mcp_servers.ntm]\ncommand = '{ntm}'\nargs = [\"mcp\"]\n\n[mcp_servers.ntm.env]\nA = \"1\"\n\n[mcp_servers.other]\ncommand = \"node\"\n"
    );
    let (out, removed) = toml_register(&text, &nothing_exists);
    let out = out.unwrap();
    assert_eq!(removed, ["ntm"]);
    assert!(!out.contains("[mcp_servers.ntm"), "{out}");
    assert!(out.starts_with("model = \"gpt-5\"\n"));
    let s = toml_servers(&out);
    assert_eq!(s["other"]["command"].as_str(), Some("node"));
    let e = &s[SERVER];
    assert_eq!(e["command"].as_str(), Some(CLI));
    assert_eq!(toml_args(e), args());
    assert_eq!(e["tool_timeout_sec"].as_integer(), Some(TOOL_TIMEOUT_SECS));
    // an empty file gets just the entry, under its own header
    let (out, _) = toml_register("", &nothing_exists);
    let out = out.unwrap();
    assert!(out.starts_with(&format!("[mcp_servers.{SERVER}]\n")), "{out}");
    assert_eq!(toml_servers(&out).len(), 1);
}

#[test]
fn chatgpts_config_keeps_the_persons_own_timeout_and_moves_the_program() {
    let text = format!("[mcp_servers.{SERVER}]\ncommand = 'C:\\old\\pixeldigital-photo-cli.exe'\nargs = [\"mcp\", \"--x\"]\ntool_timeout_sec = 90\n");
    let (out, _) = toml_register(&text, &nothing_exists);
    let e = toml_servers(&out.unwrap())[SERVER].clone();
    assert_eq!(e["command"].as_str(), Some(CLI));
    assert_eq!(toml_args(&e), args());
    assert_eq!(e["tool_timeout_sec"].as_integer(), Some(90), "the person's choice stays");
    assert_eq!(e["startup_timeout_sec"].as_integer(), Some(STARTUP_TIMEOUT_SECS));
    // servers written inline are made a table and kept
    let (out, _) = toml_register("mcp_servers = { other = { command = \"node\" } }\n", &nothing_exists);
    let s = toml_servers(&out.unwrap());
    assert_eq!(s["other"]["command"].as_str(), Some("node"));
    assert_eq!(s[SERVER]["command"].as_str(), Some(CLI));
}

#[test]
fn this_image_editors_tools_are_recognised_by_their_file_name_and_the_video_editors_are_not() {
    for yes in [CLI, r"C:\x\NTMDIGITAL-PHOTO-CLI.EXE", "/usr/bin/photocraft-cli", "pixeldigital-photo-cli"] {
        assert!(is_photo_cli(yes), "{yes}");
    }
    for no in ["node", r"C:\x\pixeldigital-editor-cli.exe", "/usr/bin/filmcraft-cli", r"C:\x\photo-cli-helper.exe", ""] {
        assert!(!is_photo_cli(no), "{no}");
    }
}

#[test]
fn claudes_folders_are_found_for_each_way_it_installs() {
    let tmp = tempfile::tempdir().unwrap();
    let roaming = tmp.path().join("Roaming");
    let local = tmp.path().join("Local");
    let classic = roaming.join("Claude");
    let msix = local.join("Packages").join("Claude_abc123").join("LocalCache").join("Roaming").join("Claude");
    let data = local.join("Claude-Data").join("claude_abc123");
    for d in [&classic, &msix, &data, &local.join("Packages").join("Other_1"), &local.join("Claude-Data").join("logs")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let env = |k: &str| match k {
        "APPDATA" => Some(roaming.display().to_string()),
        "LOCALAPPDATA" => Some(local.display().to_string()),
        _ => None,
    };
    assert_eq!(claude_dirs(&env), [classic.clone(), msix, data]);
    // a computer without Claude Desktop has none
    std::fs::remove_dir_all(&roaming).unwrap();
    std::fs::remove_dir_all(&local).unwrap();
    assert!(claude_dirs(&env).is_empty());
    assert!(claude_dirs(&|_| None).is_empty());
}

#[test]
fn chatgpt_and_cursor_are_found_in_the_home_folder_or_codex_home() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("u");
    let roaming = tmp.path().join("Roaming");
    std::fs::create_dir_all(roaming.join("Claude")).unwrap();
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    std::fs::create_dir_all(home.join(".cursor")).unwrap();
    let t = |app, dir: PathBuf| Target { app, dir: dir.display().to_string() };
    let env = |k: &str| match k {
        "APPDATA" => Some(roaming.display().to_string()),
        "USERPROFILE" => Some(home.display().to_string()),
        _ => None,
    };
    let found = find_targets(&env);
    assert_eq!(found, [t(AiApp::Claude, roaming.join("Claude")), t(AiApp::Codex, home.join(".codex")), t(AiApp::Cursor, home.join(".cursor"))]);
    assert_eq!(found_apps(&found), APPS);
    // CODEX_HOME moves Codex's folder; HOME stands in for USERPROFILE outside Windows
    let elsewhere = tmp.path().join("codex-home");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let env = |k: &str| match k {
        "HOME" => Some(home.display().to_string()),
        "CODEX_HOME" => Some(elsewhere.display().to_string()),
        _ => None,
    };
    let found = find_targets(&env);
    assert_eq!(found, [t(AiApp::Codex, elsewhere.clone()), t(AiApp::Cursor, home.join(".cursor"))]);
    assert_eq!(missing_apps(&found), [AiApp::Claude]);
    // apps that were never opened have no folder and are not set up
    std::fs::remove_dir_all(&home).unwrap();
    std::fs::remove_dir_all(&elsewhere).unwrap();
    assert!(find_targets(&env).is_empty());
}

#[test]
fn the_pictures_folder_is_the_profiles_then_onedrives_then_the_home_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("Mai Anh");
    let cloud = tmp.path().join("OneDrive");
    std::fs::create_dir_all(cloud.join("Pictures")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let env = |k: &str| match k {
        "USERPROFILE" => Some(home.display().to_string()),
        "OneDrive" => Some(cloud.display().to_string()),
        _ => None,
    };
    // the pictures were moved into OneDrive: the profile has no Pictures folder of its own
    assert_eq!(pictures_folder(&env), Some(cloud.join("Pictures")));
    std::fs::create_dir_all(home.join("Pictures")).unwrap();
    assert_eq!(pictures_folder(&env), Some(home.join("Pictures")));
    // no Pictures folder anywhere: the home folder; no home folder: the person chooses
    std::fs::remove_dir_all(home.join("Pictures")).unwrap();
    std::fs::remove_dir_all(&cloud).unwrap();
    assert_eq!(pictures_folder(&env), Some(home.clone()));
    std::fs::remove_dir_all(&home).unwrap();
    assert_eq!(pictures_folder(&env), None);
    assert_eq!(pictures_folder(&|_| None), None);
}

#[test]
fn the_folder_must_be_an_existing_folder_given_by_its_full_path() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("Ảnh của Mai Anh");
    std::fs::create_dir_all(&folder).unwrap();
    let plain = folder.display().to_string();
    assert_eq!(usable_folder(&plain), Ok(plain.clone()));
    // typed with spaces around it and a separator after it
    assert_eq!(usable_folder(&format!("  {plain}{}  ", std::path::MAIN_SEPARATOR)), Ok(plain.clone()));
    // pasted in the quotes a file manager's "copy as path" puts around it
    assert_eq!(usable_folder(&format!("\"{plain}\"")), Ok(plain.clone()));
    for bad in ["", "   ", "\"\"", "Pictures", &format!("{plain}-missing")] {
        assert!(usable_folder(bad).is_err(), "{bad:?}");
    }
    let file = folder.join("a.png");
    std::fs::write(&file, b"").unwrap();
    assert!(usable_folder(&file.display().to_string()).is_err(), "a file is not a folder");
}

#[test]
fn connect_writes_each_app_keeps_a_copy_and_leaves_damaged_files_until_replaced() {
    let tmp = tempfile::tempdir().unwrap();
    let (fresh, kept, damaged, codex, cursor) =
        (tmp.path().join("a"), tmp.path().join("b"), tmp.path().join("c"), tmp.path().join(".codex"), tmp.path().join(".cursor"));
    // the folder the AI apps get: a space and letters outside ASCII, as on a person's computer
    let pictures = tmp.path().join("Mai Anh").join("Ảnh cưới");
    for d in [&fresh, &kept, &damaged, &codex, &cursor, &pictures] {
        std::fs::create_dir_all(d).unwrap();
    }
    const CLAUDE: &str = "claude_desktop_config.json";
    std::fs::write(kept.join(CLAUDE), "{\"preferences\": {\"x\": 1}}").unwrap();
    std::fs::write(damaged.join(CLAUDE), "{\"preferences\": {}} }").unwrap();
    std::fs::write(codex.join("config.toml"), "# mine\nmodel = \"gpt-5\"\n").unwrap();
    let cli = tmp.path().join("pixeldigital-photo-cli.exe");
    let t = |app, dir: &PathBuf| Target { app, dir: dir.display().to_string() };
    let targets = [t(AiApp::Claude, &fresh), t(AiApp::Claude, &kept), t(AiApp::Claude, &damaged), t(AiApp::Codex, &codex), t(AiApp::Cursor, &cursor)];
    let folder = pictures.display().to_string();
    let r = connect(&targets, Some(&cli), &folder, false);
    let path = |dir: &PathBuf, f: &str| dir.join(f).display().to_string();
    assert_eq!(
        r.connected,
        [
            Connected { app: AiApp::Claude, path: path(&fresh, CLAUDE) },
            Connected { app: AiApp::Claude, path: path(&kept, CLAUDE) },
            Connected { app: AiApp::Codex, path: path(&codex, "config.toml") },
            Connected { app: AiApp::Cursor, path: path(&cursor, "mcp.json") },
        ]
    );
    assert_eq!(r.connected_apps(), APPS);
    assert!(r.missing_apps().is_empty());
    assert_eq!(r.broken.len(), 1);
    assert!(r.error.is_empty());
    assert_eq!(r.folder, folder);
    assert!(!fresh.join("claude_desktop_config.json.bak").exists(), "nothing to back up");
    assert_eq!(std::fs::read_to_string(kept.join("claude_desktop_config.json.bak")).unwrap(), "{\"preferences\": {\"x\": 1}}");
    assert_eq!(std::fs::read_to_string(codex.join("config.toml.bak")).unwrap(), "# mine\nmodel = \"gpt-5\"\n");
    assert_eq!(std::fs::read_to_string(damaged.join(CLAUDE)).unwrap(), "{\"preferences\": {}} }", "left as it was");
    let wanted = json!({"command": cli.display().to_string(), "args": server_args(&folder)});
    let kept_now: Value = serde_json::from_str(&std::fs::read_to_string(kept.join(CLAUDE)).unwrap()).unwrap();
    assert_eq!(kept_now["preferences"]["x"], 1);
    assert_eq!(kept_now["mcpServers"][server_name()], wanted);
    let codex_now = std::fs::read_to_string(codex.join("config.toml")).unwrap();
    assert!(codex_now.starts_with("# mine\nmodel = \"gpt-5\"\n"), "{codex_now}");
    let entry = toml_servers(&codex_now)[server_name()].clone();
    assert_eq!(entry["command"].as_str(), Some(cli.display().to_string().as_str()));
    assert_eq!(toml_args(&entry), server_args(&folder));
    assert_eq!(servers(&std::fs::read_to_string(cursor.join("mcp.json")).unwrap())[server_name()], wanted);
    // Replace starts the damaged one afresh and keeps a copy
    let r = connect(&targets, Some(&cli), &folder, true);
    assert_eq!(r.connected.len(), 5);
    assert!(r.broken.is_empty());
    assert_eq!(std::fs::read_to_string(damaged.join("claude_desktop_config.json.bak")).unwrap(), "{\"preferences\": {}} }");
    assert!(servers(&std::fs::read_to_string(damaged.join(CLAUDE)).unwrap()).contains_key(server_name()));
    assert!(!damaged.join("claude_desktop_config.json.tmp").exists());
}

/// The copy of a damaged file is all that is left of what the person had in it. The next Connect, here with another
/// folder and in practice also the video editor's on the same file, keeps its own copy and leaves that one.
#[test]
fn a_later_connect_never_overwrites_the_copy_of_a_damaged_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Claude");
    std::fs::create_dir_all(&dir).unwrap();
    let damaged = "{\"mcpServers\": {\"mine\": {\"command\": \"C:/mine.exe\"}}} }";
    std::fs::write(dir.join("claude_desktop_config.json"), damaged).unwrap();
    let targets = [Target { app: AiApp::Claude, dir: dir.display().to_string() }];
    let cli = tmp.path().join("pixeldigital-photo-cli.exe");
    for folder in ["one", "two", "three"] {
        let folder = tmp.path().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let r = connect(&targets, Some(&cli), &folder.display().to_string(), true);
        assert!(r.error.is_empty() && r.connected.len() == 1, "{}", r.error);
        let mut files = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().path());
        assert!(files.any(|file| std::fs::read_to_string(file).unwrap() == damaged), "the damaged settings are still kept");
    }
}

#[test]
fn connect_says_what_is_missing_and_writes_nothing_then() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().display().to_string();
    let cli = tmp.path().join("x-photo-cli.exe");
    let r = connect(&[], Some(&cli), &folder, false);
    assert!(r.error.contains("claude.ai/download"), "{}", r.error);
    assert_eq!(r.missing_apps(), APPS);
    let target = Target { app: AiApp::Cursor, dir: tmp.path().display().to_string() };
    let r = connect(std::slice::from_ref(&target), None, &folder, false);
    assert!(r.error.contains("-cli"), "{}", r.error);
    // a folder that is not there would only give the AI app a server that fails to start
    let r = connect(std::slice::from_ref(&target), Some(&cli), &tmp.path().join("gone").display().to_string(), false);
    assert!(!r.error.is_empty() && r.connected.is_empty());
    assert!(!tmp.path().join("mcp.json").exists());
}

/// One app's settings cannot be written (here its folder is a file): the others are connected all
/// the same, and the report names the file that was not, so the person is not left guessing.
#[test]
fn a_settings_file_that_cannot_be_changed_is_named_while_the_other_apps_are_connected() {
    let tmp = tempfile::tempdir().unwrap();
    let cursor = tmp.path().join(".cursor");
    std::fs::create_dir_all(&cursor).unwrap();
    let not_a_folder = tmp.path().join("Claude");
    std::fs::write(&not_a_folder, b"").unwrap();
    let target = |app, dir: &Path| Target { app, dir: dir.display().to_string() };
    let targets = [target(AiApp::Claude, &not_a_folder), target(AiApp::Cursor, &cursor)];
    let r = connect(&targets, Some(&tmp.path().join("pixeldigital-photo-cli.exe")), &tmp.path().display().to_string(), false);
    assert_eq!(r.connected_apps(), [AiApp::Cursor]);
    assert!(r.error.contains(&not_a_folder.join(AiApp::Claude.file()).display().to_string()), "{}", r.error);
    assert!(servers(&std::fs::read_to_string(cursor.join("mcp.json")).unwrap()).contains_key(server_name()));
}

#[test]
fn the_cli_beside_the_app_is_found_by_the_brand_name_or_the_developer_name() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("app.exe");
    assert_eq!(cli_beside(&exe), None);
    let dev = tmp.path().join(format!("photocraft-cli{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&dev, b"").unwrap();
    assert_eq!(cli_beside(&exe), Some(dev));
    let branded = tmp.path().join(cli_name());
    std::fs::write(&branded, b"").unwrap();
    assert_eq!(cli_beside(&exe), Some(branded));
}
