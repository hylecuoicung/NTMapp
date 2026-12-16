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
