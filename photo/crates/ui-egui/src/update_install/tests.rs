use craft::ui::dialog::StackDialog as _;
use craft::update::msi_context::ProbeError;

use super::*;

const REPO: &str = "hylecuoicung/NTMapp";
const STEM: &str = "ntmdigital-photo";
const TAG: &str = "photo-v99.1.0";
const CODE: &str = "{12345678-ABCD-EF01-2345-6789ABCDEF01}";

fn asset(name: &str) -> Asset {
    Asset { name: name.into(), size: 3, url: format!("https://github.com/{REPO}/releases/download/{TAG}/{name}"), sha256: None }
}

fn release() -> Release {
    Release {
        tag: TAG.into(),
        version: craft::update::parse_version("99.1.0"),
        html_url: format!("https://github.com/{REPO}/releases/tag/{TAG}"),
        assets: vec![
            asset("ntmdigital-photo-99.1.0-windows-x64.msi"),
            asset("ntmdigital-photo-99.1.0-windows-x64-portable.zip"),
            asset("ntmdigital-photo-99.1.0-windows-x64-symbols.zip"),
            asset("SHA256SUMS.txt"),
        ],
        ..Default::default()
    }
}

#[test]
fn the_install_kind_decides_the_package() {
    let asked = std::cell::Cell::new(false);
    let scope = |s: Option<MsiScope>| {
        asked.set(true);
        s
    };
    assert_eq!(install_kind(true, true, || scope(Some(MsiScope::PerUser))), None, "a cargo build keeps the browser");
    assert_eq!(install_kind(false, true, || scope(Some(MsiScope::PerUser))), Some(InstallKind::Portable));
    assert!(!asked.get(), "a portable copy never asks Windows Installer");
    assert_eq!(install_kind(false, false, || scope(Some(MsiScope::PerMachine))), Some(InstallKind::Msi(MsiScope::PerMachine)));
    assert_eq!(install_kind(false, false, || None), None, "an unconfirmed context keeps the browser");

    let r = release();
    let msi = package_for(&r, InstallKind::Msi(MsiScope::PerUser), REPO, STEM).unwrap();
    assert_eq!(msi.asset.name, "ntmdigital-photo-99.1.0-windows-x64.msi");
    assert_eq!(msi.sums.name, "SHA256SUMS.txt");
    let zip = package_for(&r, InstallKind::Portable, REPO, STEM).unwrap();
    assert_eq!(zip.asset.name, "ntmdigital-photo-99.1.0-windows-x64-portable.zip", "not the symbols zip");
    // The other brand's file is not this copy's.
    assert!(matches!(package_for(&r, InstallKind::Portable, REPO, "pixeldigital-photo"), Err(Refusal::NoPackage(_))));
}

#[test]
fn a_link_that_is_not_this_releases_download_is_refused() {
    let name = "ntmdigital-photo-99.1.0-windows-x64.msi";
    let msi = InstallKind::Msi(MsiScope::PerUser);
    for url in [
        format!("https://github.com/someone/NTMapp/releases/download/{TAG}/{name}"),
        format!("https://github.com/{REPO}/releases/download/photo-v1.0.0/{name}"),
        format!("https://example.com/{REPO}/releases/download/{TAG}/{name}"),
        format!("http://github.com/{REPO}/releases/download/{TAG}/{name}"),
        format!("https://github.com/{REPO}/releases/download/{TAG}/../../../x/{name}"),
        format!("https://github.com/{REPO}/releases/download/{TAG}/{name}?x=1"),
    ] {
        let mut r = release();
        r.assets[0].url = url.clone();
        assert_eq!(package_for(&r, msi, REPO, STEM), Err(Refusal::ForeignLink(name.into())), "{url}");
    }
    let mut r = release();
    r.assets[3].url = format!("https://github.com/someone/NTMapp/releases/download/{TAG}/SHA256SUMS.txt");
    assert_eq!(package_for(&r, msi, REPO, STEM), Err(Refusal::ForeignLink("SHA256SUMS.txt".into())), "the checksum list passes the same check");
    let mut r = release();
    r.assets.retain(|a| a.name != "SHA256SUMS.txt");
    assert!(matches!(package_for(&r, msi, REPO, STEM), Err(Refusal::NotListed(_))), "no checksum list, no install");
}

#[test]
fn a_file_that_does_not_match_its_checksum_is_deleted_and_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("ntmdigital-photo-99.1.0-windows-x64.msi");
    std::fs::write(&file, b"abc").unwrap();
    let right = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let sums = format!("{right}  ntmdigital-photo-99.1.0-windows-x64.msi\n{}  other.zip\n", "0".repeat(64));
    assert_eq!(published_sha(&sums, "ntmdigital-photo-99.1.0-windows-x64.msi").as_deref(), Ok(right));
    assert!(matches!(published_sha(&sums, "ntmdigital-photo-99.1.0-windows-x64-portable.zip"), Err(Refusal::NotListed(_))), "a missing line refuses");
    verify(&file, right).expect("the published checksum");
    assert!(file.is_file());
    let wrong = "0".repeat(64);
    assert!(matches!(verify(&file, &wrong), Err(Refusal::Mismatch(_))));
    assert!(!file.exists(), "a mismatching file is deleted");
}

/// A user folder with a space and Vietnamese letters, and a quote in a folder name.
fn helper(step: Step) -> Helper {
    let home = PathBuf::from(r"C:\Users\Nguyễn Thị Mai Anh\AppData\Local\Temp\NTMDigitalPhoto-update");
    Helper { pid: 4242, exe: PathBuf::from(r"D:\Ứng dụng\Mai's Photo\ntmdigital-photo.exe"), version: "99.1.0".into(), work: home, step }
}

#[test]
fn the_helper_script_carries_paths_with_spaces_and_vietnamese_letters_intact() {
    assert_eq!(ps_literal("Mai's ‘ảnh’"), "'Mai''s ‘‘ảnh’’'", "every quote PowerShell reads is doubled");
    let work = PathBuf::from(r"C:\Users\Nguyễn Thị Mai Anh\AppData\Local\Temp\NTMDigitalPhoto-update");
    let msi = work.join(r"downloads\photo-v99.1.0\ntmdigital-photo-99.1.0-windows-x64.msi");
    let line = msiexec_arguments(&msi, MsiScope::PerUser, &msi_log(&work)).unwrap();
    assert_eq!(line, format!("/i \"{}\" /passive /norestart ALLUSERS=2 MSIINSTALLPERUSER=1 /l*v \"{}\"", msi.display(), msi_log(&work).display()));

    let script = script(&helper(Step::Msi { msi: msi.clone(), scope: MsiScope::PerUser })).unwrap();
    assert!(script.contains(&ps_literal(&line)), "msiexec's line is one literal: {script}");
    assert!(script.contains(r"$exe = 'D:\Ứng dụng\Mai''s Photo\ntmdigital-photo.exe'"), "{script}");
    assert!(script.contains("Get-Process -Id 4242"), "it waits for this process");
    assert!(script.contains("($code -eq 1641) -or ($code -eq 3010)"), "a restart-needed install is a success");
    assert!(script.contains("version = '99.1.0'") && script.contains("kind = 'msi'"));
    assert!(script.contains(&format!("Start-Transcript -LiteralPath {}", ps_literal(&helper_log(&work).to_string_lossy()))));

    // The encoded command is the script as UTF-16LE, whatever letters it holds.
    let args = powershell_arguments(&script);
    assert_eq!(&args[..7], ["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-EncodedCommand"]);
    let bytes = base64::engine::general_purpose::STANDARD.decode(&args[7]).unwrap();
    let units: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    assert_eq!(String::from_utf16(&units).unwrap(), script);

    let zip = work.join("downloads").join("ntmdigital-photo-99.1.0-windows-x64-portable.zip");
    let portable = script_for_portable(&zip);
    assert!(portable.contains(&format!("Expand-Archive -LiteralPath {}", ps_literal(&zip.to_string_lossy()))), "{portable}");
    assert!(portable.contains(r"$dest = 'D:\Ứng dụng\Mai''s Photo'"), "{portable}");
    assert!(portable.contains("-ieq 'PhotoCraftData'"), "the settings folder is never written");
    assert!(portable.contains("kind = 'portable'"));
    assert!(portable.contains("[IO.Path]::Combine($staging, 'ntmdigital-photo.exe')"), "the exe must be at the zip's root: {portable}");
}

fn script_for_portable(zip: &Path) -> String {
    let h = helper(Step::Portable { zip: zip.to_path_buf(), dir: PathBuf::from(r"D:\Ứng dụng\Mai's Photo") });
    script(&h).unwrap()
}

#[test]
fn the_installed_copys_context_decides_the_scope_arguments() {
    assert_eq!(scope_arguments(MsiScope::PerUser), ["ALLUSERS=2", "MSIINSTALLPERUSER=1"]);
    assert_eq!(scope_arguments(MsiScope::PerMachine), ["ALLUSERS=1"]);
    let codes = vec![CODE.to_owned()];
    let unavailable = |_: &str| Err(ProbeError::Unavailable("no access".into()));
    assert_eq!(decide_scope(&[MsiScope::PerMachine], &codes, |_| Ok(MsiScope::PerMachine)), Some(MsiScope::PerMachine));
    assert_eq!(decide_scope(&[MsiScope::PerUser], &codes, |_| Ok(MsiScope::PerUser)), Some(MsiScope::PerUser));
    assert_eq!(decide_scope(&[MsiScope::PerUser], &codes, unavailable), Some(MsiScope::PerUser), "the package's own App Paths entry stands");
    // Anything unconfirmed is never guessed.
    assert_eq!(decide_scope(&[MsiScope::PerUser], &codes, |_| Ok(MsiScope::PerMachine)), None, "another copy's registration");
    assert_eq!(decide_scope(&[MsiScope::PerUser], &codes, |_| Err(ProbeError::Unknown)), None);
    assert_eq!(decide_scope(&[MsiScope::PerUser], &codes, |_| Err(ProbeError::Conflicting)), None);
    assert_eq!(decide_scope(&[], &codes, |_| Ok(MsiScope::PerUser)), None, "the running exe is not the registered one");
    assert_eq!(decide_scope(&[MsiScope::PerUser, MsiScope::PerMachine], &codes, |_| Ok(MsiScope::PerUser)), None);
    let two = vec![CODE.to_owned(), "{0BE5923F-1AAB-4240-8174-2F0CCC05E14C}".to_owned()];
    assert_eq!(decide_scope(&[MsiScope::PerUser], &two, |_| Ok(MsiScope::PerUser)), None, "two products");
    assert_eq!(decide_scope(&[MsiScope::PerUser], &[CODE.to_owned(), CODE.to_lowercase()], |_| Ok(MsiScope::PerUser)), Some(MsiScope::PerUser));
    assert_eq!(decide_scope(&[MsiScope::PerUser], &["NotACode".to_owned()], |_| Ok(MsiScope::PerUser)), None);
}

#[test]
fn the_first_window_after_an_install_waits_for_the_new_shortcut() {
    let result =
        |kind: &str, ok: bool, code: i64| serde_json::json!({"version": "99.1.0", "kind": kind, "ok": ok, "code": code, "message": "", "log": ""}).to_string();
    let at = Duration::from_millis;
    for code in [0, 1641, 3010] {
        assert_eq!(settle_time(&result("msi", true, code), at(800)), SETTLE - at(800), "{code}");
    }
    let installed = result("msi", true, 0);
    assert_eq!(settle_time(&format!("\u{feff}{installed}"), at(0)), SETTLE, "as Windows PowerShell writes it");
    assert_eq!(settle_time(&installed, SETTLE), Duration::ZERO, "the time is over");
    assert_eq!(settle_time(&installed, at(86_400_000)), Duration::ZERO, "a result nobody read");
    assert_eq!(settle_time(&result("msi", false, 1603), at(0)), Duration::ZERO, "the old version's shortcut is known");
    assert_eq!(settle_time(&result("portable", true, 0), at(0)), Duration::ZERO, "a portable copy has none");
    assert_eq!(settle_time("not json", at(0)), Duration::ZERO);
}

#[test]
fn the_result_file_is_read_once_and_reported_plainly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("result.json");
    let log = r"C:\Users\Nguyễn Thị Mai Anh\AppData\Local\Temp\NTMDigitalPhoto-update\msiexec.log";
    let json = serde_json::json!({"version": "99.1.0", "kind": "msi", "ok": false, "code": 1603, "message": "", "log": log});
    std::fs::write(&path, format!("\u{feff}{json}")).unwrap();
    let outcome = take_outcome(&path).expect("the helper's result");
    assert!(!path.exists(), "reported once");
    assert_eq!(take_outcome(&path), None);
    assert_eq!(outcome.log, log);

    let arg = |args: &[(String, String)], key: &str| args.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default();
    let (title, args, failed) = report(&outcome, "99.0.0");
    assert!(failed);
    assert_eq!(title, "The update could not be installed: {reason}");
    let reason = arg(&args, "reason");
    assert!(reason.contains("1603") && reason.ends_with(log), "the code, then where the log is: {reason}");

    let ok = |code| Outcome { version: "99.1.0".into(), kind: "msi".into(), ok: true, code, message: String::new(), log: log.into() };
    let (title, args, failed) = report(&ok(0), "99.1.0");
    assert!(!failed);
    assert_eq!(title, "{app} updated to {version}.");
    assert_eq!(arg(&args, "version"), "99.1.0");
    assert_eq!(arg(&args, "app"), ntm_brand::photo::PRODUCT);
    let restart = arg(&report(&ok(3010), "99.1.0").1, "version");
    assert!(restart.starts_with("99.1.0") && restart.contains("restart Windows"), "a restart-needed install says so: {restart}");
    let (_, args, failed) = report(&ok(0), "99.0.0");
    assert!(failed, "an install that left the old version is no success");
    let reason = arg(&args, "reason");
    assert!(reason.contains("99.0.0") && reason.contains("99.1.0") && reason.ends_with(log), "{reason}");
    let portable = Outcome { kind: "portable".into(), ok: false, code: -1, message: "the zip has no ntmdigital-photo.exe at its root".into(), ..ok(0) };
    let reason = arg(&report(&portable, "99.0.0").1, "reason");
    assert!(reason.starts_with(&portable.message) && reason.ends_with(log), "the helper's own words, then the log: {reason}");
    let stuck = Outcome { message: NOT_CLOSED.into(), ..portable.clone() };
    let reason = arg(&report(&stuck, "99.0.0").1, "reason");
    assert!(reason.contains(ntm_brand::photo::PRODUCT) && !reason.contains(log), "nothing ran, so no log is named: {reason}");

    std::fs::write(&path, "not json").unwrap();
    assert_eq!(take_outcome(&path), None);
    assert!(!path.exists(), "an unreadable result is dropped too");
}

#[test]
fn download_and_install_downloads_only_this_copys_file_and_only_with_the_work_saved() {
    let mut r = release();
    r.assets.iter_mut().for_each(|a| a.name = a.name.replace("ntmdigital-photo", ntm_brand::photo::EXE));
    r.assets.iter_mut().for_each(|a| a.url = format!("https://github.com/{}/releases/download/{TAG}/{}", crate::UPDATE_APP.repo, a.name));
    let zip = format!("{}-99.1.0{PORTABLE_SUFFIX}", ntm_brand::photo::EXE);
    assert!(matches!(opening(&r, InstallKind::Portable, false), Opening::Download(p) if p.asset.name == zip));
    assert!(matches!(opening(&r, InstallKind::Portable, true), Opening::SaveFirst(_)), "unsaved work downloads nothing");
    let mut bare = r.clone();
    bare.assets.clear();
    assert_eq!(opening(&bare, InstallKind::Portable, false), Opening::Browser, "no file for this copy: the browser, as before");

    let mut foreign = r.clone();
    foreign.assets.iter_mut().for_each(|a| a.url = a.url.replace(crate::UPDATE_APP.repo, "someone/else"));
    assert!(matches!(opening(&foreign, InstallKind::Portable, false), Opening::Failed(_)));
    let mut app = crate::PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
    let mut state = State::default();
    assert!(offer_as(&mut app, &mut state, &foreign, InstallKind::Portable), "a foreign link is refused in the window");
    let window = state.job.as_ref().unwrap().window;
    let view = app.framework.dialogs.get_by_id::<dialog::InstallDialog>(window).and_then(|d| d.json_fields()).unwrap();
    assert_eq!(view["state"], "failed");
    assert!(!offer_as(&mut app, &mut state, &bare, InstallKind::Portable));
}

#[test]
fn the_prompt_says_download_and_install_only_where_this_copy_installs_it() {
    let mut state = State::default();
    note_prompt(&mut state, false);
    assert!(prompt_words(&state).is_none());
    state.kind = Some(Some(InstallKind::Portable));
    assert!(prompt_words(&state).is_none(), "not while the prompt is closed");
    note_prompt(&mut state, true);
    let words = prompt_words(&state).expect("an installable copy renames the button");
    assert_eq!(words.text(craft::i18n::Word::keyed("updateDialog.download", "Download")), Some("Download and Install"));
    state.kind = Some(None);
    assert!(prompt_words(&state).is_none(), "a copy that can't install keeps Download");
}

#[test]
fn a_download_that_pauses_for_good_says_the_part_is_kept() {
    let paused = download_error(craft::update::protocol::PAUSED.into());
    let other = download_error("timed out".into());
    assert_ne!(paused, other);
    assert!(paused.contains("kept") && !paused.contains(craft::update::protocol::PAUSED));
    assert!(other.contains("timed out"));
}

/// NTMapp: Explorer opens the app in the folder of the double-clicked file, and `Start-Process` reads a `[` in its
/// working folder as a wildcard: started there, the helper installed nothing and the app stayed closed.
#[test]
fn a_folder_with_brackets_does_not_stop_the_helper() {
    let cmd = powershell(&[]);
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    assert_eq!(cmd.get_current_dir(), Some(root.as_path()), "the Windows folder, not the one the app was opened in");

    let dir = r"D:\[KH ABC] TVC Tết\Photo";
    let zip = PathBuf::from(r"C:\Temp\ntmdigital-photo-99.1.0-windows-x64-portable.zip");
    let h = Helper { exe: PathBuf::from(format!(r"{dir}\ntmdigital-photo.exe")), ..helper(Step::Portable { zip, dir: dir.into() }) };
    let script = script(&h).unwrap();
    assert!(script.contains(&format!("$dest = '{dir}'")), "the files go into the folder as it is named: {script}");
    assert!(!script.contains(&format!("-WorkingDirectory '{dir}'")), "the app would not open again: {script}");
    assert!(script.contains(&format!("Escape('{dir}')")), "{script}");
}

/// NTMapp: what only the helper can say, since the app is gone or the file belongs to a running program.
#[test]
fn the_helper_tells_where_the_package_is_and_what_still_runs() {
    let msi = r"C:\Temp\ntmdigital-photo-99.1.0-windows-x64.msi";
    let zip = r"C:\Temp\ntmdigital-photo-99.1.0-windows-x64-portable.zip";
    let msi_script = script(&helper(Step::Msi { msi: msi.into(), scope: MsiScope::PerUser })).unwrap();
    let zip_script = script_for_portable(Path::new(zip));
    for (script, package) in [(&msi_script, msi), (&zip_script, zip)] {
        let (_, gone) = script.rsplit_once("} else {").expect("a branch for an app that is gone");
        assert!(gone.contains("MessageBox") && gone.contains(package), "the way back is named: {gone}");
    }
    assert!(zip_script.contains("{programs}") && zip_script.contains(ntm_brand::photo::PRODUCT), "{zip_script}");
    assert!(zip_script.contains(&ps_literal(REPLACED_FOLDER)), "busy files go where a later start removes them: {zip_script}");
}

/// NTMapp: security software may end the helper as soon as it starts, before it can say anything.
#[test]
fn a_helper_that_was_stopped_is_told_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("update");
    std::fs::create_dir(&work).unwrap();
    let step = Step::Portable { zip: work.join("update.zip"), dir: dir.path().join("app") };
    let h = Helper { work: work.clone(), ..helper(step) };
    let started = 1_800_000_000;
    assert_eq!(take_last_update(&work, "99.0.0"), None, "no update ran");

    note_started(&h, 4242, started);
    assert!(helper_works(&work, started + 60, |pid| pid == 4242), "it still works: nothing is told yet");
    assert!(!helper_works(&work, started + 60, |_| false));
    assert!(!helper_works(&work, started + 24 * 60 * 60, |_| true), "another program has its number by now");
    let stopped = take_last_update(&work, "99.0.0").expect("the update that never came");
    assert_eq!(stopped, LastUpdate::Stopped { kind: "portable".into(), version: "99.1.0".into() });
    assert_eq!(take_last_update(&work, "99.0.0"), None, "told once");

    // the window says so, with the browser's link to the package, and the prompt waits for it
    let mut app = crate::PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
    let mut state = State::default();
    assert!(!tells_failure(&state));
    tell_last_update(&mut app, &mut state, &work, &stopped);
    assert!(tells_failure(&state));
    let job = state.job.as_ref().unwrap();
    let view = app.framework.dialogs.get_by_id::<dialog::InstallDialog>(job.window).and_then(|d| d.json_fields()).unwrap();
    assert!(view["state"] == "failed" && view["message"].as_str().unwrap().contains("99.1.0"), "{view}");
    let url = &job.package.as_ref().unwrap().asset.url;
    assert!(url.contains(crate::UPDATE_APP.repo) && url.ends_with("-99.1.0-windows-x64-portable.zip"), "{url}");

    // a result says more than the note of the start, and both are done with
    note_started(&h, 4242, started);
    let result = serde_json::json!({"version": "99.1.0", "kind": "portable", "ok": false, "code": -1, "message": "disk full"});
    std::fs::write(work.join(RESULT_FILE), result.to_string()).unwrap();
    assert!(!helper_works(&work, started + 60, |_| true), "it wrote its result");
    assert!(matches!(take_last_update(&work, "99.0.0"), Some(LastUpdate::Finished(o)) if o.message == "disk full"));
    assert_eq!(take_last_update(&work, "99.0.0"), None);

    // installed by hand since: nothing to tell, and nothing is left behind
    note_started(&h, 4242, started);
    assert_eq!(take_last_update(&work, "99.1.0"), None);
    assert!(!work.exists());
}

#[test]
fn a_link_is_only_built_from_a_version() {
    let (release, package) = past_release("msi", "99.1.0");
    let expected = format!("/{}v99.1.0/{}-99.1.0{MSI_SUFFIX}", crate::release_feed::TAG_PREFIX, ntm_brand::photo::EXE);
    assert!(package.unwrap().asset.url.ends_with(&expected), "{expected}");
    assert!(release.html_url.ends_with(&release.tag));
    for odd in ["", "../../../someone/else", "99.1.0?x=1"] {
        assert_eq!(past_release("msi", odd).1, None, "{odd}");
    }
}

/// NTMapp: the old files a running program kept busy are renamed by the update and removed by a later start.
#[test]
fn files_moved_aside_by_an_update_go_at_a_later_start() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("ntmdigital-photo.exe");
    std::fs::write(&exe, "new").unwrap();
    remove_replaced(dir.path());
    let folder = dir.path().join(REPLACED_FOLDER);
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("20261224101500-0-ntmdigital-photo-cli.exe"), "old").unwrap();
    remove_replaced(dir.path());
    assert!(!folder.exists());
    assert!(exe.exists(), "only that folder is emptied");
}

/// NTMapp: the zip holds no file of a renamed exe's name, so that copy keeps the browser.
#[test]
fn a_renamed_portable_exe_keeps_the_browser() {
    let shipped = format!("{}.exe", ntm_brand::photo::EXE);
    assert!(is_shipped_exe(&Path::new("app").join(&shipped)));
    assert!(is_shipped_exe(&Path::new("app").join(shipped.to_uppercase())), "Windows names ignore case");
    assert!(!is_shipped_exe(Path::new("app/Photo cua toi.exe")));
}

/// NTMapp: the helper run for real, by the Windows PowerShell of the computer the tests run on.
#[cfg(windows)]
mod on_windows {
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::process::{Child, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    const EXE: &str = "ntmdigital-photo.exe";
    const DATA: &str = PORTABLE_DATA_DIR;

    fn job(copy: &Portable) -> Helper {
        let step = Step::Portable { zip: copy.zip.clone(), dir: copy.dest.clone() };
        Helper { pid: ended(), exe: copy.dest.join(EXE), version: "99.1.0".into(), work: copy.work.clone(), step }
    }

    /// Waits for `child`; a helper that hangs (a window nobody answers) is ended and fails the test.
    fn finish(mut child: Child) -> bool {
        let started = Instant::now();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status.success();
            }
            if started.elapsed() > Duration::from_secs(150) {
                let _ = child.kill();
                panic!("the helper hangs");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// A process that has ended, for the app that closed.
    fn ended() -> u32 {
        let mut app = craft::update::process::command("cmd.exe").args(["/c", "exit"]).spawn().unwrap();
        app.wait().unwrap();
        assert!(!process_runs(app.id()));
        app.id()
    }

    fn system(file: &str) -> PathBuf {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join(file)
    }

    /// A portable copy in a folder with `[ ]`, Vietnamese letters and an apostrophe, a program running from it, and
    /// the update's zip beside it.
    struct Portable {
        _root: tempfile::TempDir,
        dest: PathBuf,
        work: PathBuf,
        zip: PathBuf,
        cli: PathBuf,
        running: Child,
    }

    impl Drop for Portable {
        fn drop(&mut self) {
            let _ = self.running.kill();
            let _ = self.running.wait();
        }
    }

    fn portable() -> Portable {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work");
        // Windows' own long name: programs are found by the path they run from.
        let long = std::fs::canonicalize(root.path()).unwrap();
        let long = PathBuf::from(long.to_str().unwrap().trim_start_matches(r"\\?\"));
        let (dest, new) = (long.join("[KH ABC] TVC Tết's").join("Photo app"), root.path().join("new"));
        for dir in [&work, &dest.join(DATA), &new.join(DATA), &new.join("docs")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let cli_name = EXE.replace(".exe", "-cli.exe");
        // the app itself ends at once when it is opened again
        for dir in [&dest, &new] {
            std::fs::copy(system("whoami.exe"), dir.join(EXE)).unwrap();
        }
        std::fs::write(dest.join("a.txt"), "old").unwrap();
        std::fs::write(dest.join(DATA).join("settings.txt"), "mine").unwrap();
        std::fs::write(dest.join("z.txt"), "old").unwrap();
        let cli = dest.join(&cli_name);
        std::fs::copy(system("cmd.exe"), &cli).unwrap();
        std::fs::write(new.join("a.txt"), "new").unwrap();
        std::fs::write(new.join(&cli_name), "new").unwrap();
        std::fs::write(new.join("docs").join("b.txt"), "new").unwrap();
        std::fs::write(new.join(DATA).join("settings.txt"), "theirs").unwrap();
        std::fs::write(new.join("z.txt"), "new").unwrap();
        let zip = work.join("update.zip");
        let pack = format!("Compress-Archive -Path '{}\\*' -DestinationPath '{}'", new.display(), zip.display());
        assert!(finish(powershell(&["-NoProfile".to_owned(), "-Command".to_owned(), pack]).spawn().unwrap()), "the zip");
        // it reads commands from a pipe that stays open: it runs until it is ended
        let running = craft::update::process::command(&cli).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        assert!(process_runs(running.id()));
        Portable { _root: root, dest, work, zip, cli, running }
    }

    fn read(file: &Path) -> String {
        String::from_utf8_lossy(&std::fs::read(file).unwrap()).into_owned()
    }

    #[test]
    fn a_portable_copy_updates_while_its_command_line_program_runs() {
        let mut copy = portable();
        assert!(run(&job(&copy)), "the helper ends well: the app was opened again");
        let outcome = take_outcome(&copy.work.join(RESULT_FILE)).unwrap();
        assert!(outcome.ok && outcome.version == "99.1.0", "{outcome:?}");
        for file in ["a.txt", "docs/b.txt", "z.txt"] {
            assert_eq!(read(&copy.dest.join(file)), "new", "{file}");
        }
        assert_eq!(read(&copy.cli), "new", "the program that runs is replaced too");
        assert_eq!(read(&copy.dest.join(DATA).join("settings.txt")), "mine");
        assert!(copy.running.try_wait().unwrap().is_none(), "and goes on running");

        // its old file stays while it runs, and goes at a later start
        let aside = copy.dest.join(REPLACED_FOLDER);
        assert_eq!(std::fs::read_dir(&aside).unwrap().count(), 1);
        remove_replaced(&copy.dest);
        assert!(aside.exists());
        copy.running.kill().unwrap();
        copy.running.wait().unwrap();
        // Windows lets go of an ended program's file a moment later
        for _ in 0..50 {
            remove_replaced(&copy.dest);
            if !aside.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("the old file is still there");
    }

    #[test]
    fn a_portable_copy_that_cannot_be_updated_is_put_back_and_names_what_runs() {
        let copy = portable();
        // open in a program that lets nobody write or rename it (FILE_SHARE_READ only)
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(copy.dest.join("z.txt")).unwrap();
        run(&job(&copy));
        drop(held);
        let outcome = take_outcome(&copy.work.join(RESULT_FILE)).unwrap();
        assert!(!outcome.ok);
        let why = outcome.message;
        assert!(why.contains(copy.cli.file_name().unwrap().to_str().unwrap()), "{why}");
        for file in ["a.txt", "z.txt"] {
            assert_eq!(read(&copy.dest.join(file)), "old", "{file}");
        }
        assert_eq!(std::fs::metadata(&copy.cli).unwrap().len(), std::fs::metadata(system("cmd.exe")).unwrap().len(), "the old program is back");
    }

    #[test]
    fn the_installers_own_answer_reaches_the_next_start() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work [1]");
        std::fs::create_dir_all(&work).unwrap();
        let exe = root.path().join(EXE);
        std::fs::copy(system("whoami.exe"), &exe).unwrap();
        let package = work.join("missing.msi");
        assert!(run(&Helper { pid: ended(), exe, version: "99.1.0".into(), work: work.clone(), step: Step::Msi { msi: package, scope: MsiScope::PerUser } }));
        // 1619: the package can't be opened. msiexec did run, and said so.
        let outcome = take_outcome(&work.join(RESULT_FILE)).unwrap();
        assert!(!outcome.ok && outcome.code == 1619, "{outcome:?}");
    }

    /// Runs the helper for `job`; whether it ended without an error.
    fn run(job: &Helper) -> bool {
        finish(powershell(&powershell_arguments(&script(job).unwrap())).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
    }
}
