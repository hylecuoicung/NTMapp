//! NTMapp: Download and Install for the fork's unsigned Windows builds.
//!
//! craft-update installs an update itself only for a code-signed copy, so the update prompt of this unsigned build
//! offers Download. On Windows, when this copy is an installed MSI or the portable zip, the prompt's button reads
//! Download and Install ([`prompt_words`]) and opens the window here instead of the browser: it downloads this copy's package of the offered release into the temporary folder,
//! checks it against the release's `SHA256SUMS.txt`, starts a hidden PowerShell helper and closes the app. The helper
//! waits for the app to exit, runs `msiexec` in the installed copy's own context (or unpacks the portable zip over
//! the program folder, keeping the settings folder), writes what happened to a result file and starts the app again.
//! The next start reads the result file and says plainly whether the update installed ([`report_outcome`]). A helper
//! that was stopped before it wrote one leaves the note of its start ([`note_started`]), and the next start says that.
//!
//! Anything else (a cargo build, a copy whose Windows Installer context cannot be confirmed, other systems) keeps
//! the browser link of [`crate::updates_ui`].
//!
//! Why PowerShell: it ships with every supported Windows, waits on a process id, runs `msiexec` and reads its exit
//! code, and unpacks a zip with no code of ours and no `unsafe`. `-EncodedCommand` carries the script as UTF-16, so
//! paths with spaces and Vietnamese letters pass untouched, and the script is built here, by plain functions the
//! Linux tests check ([`script`], [`msiexec_arguments`], [`ps_literal`]). A helper mode of the app's own exe would
//! have to be copied out of the folder it replaces and would duplicate what PowerShell already does.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use craft::update::msi_context::{MsiScope, scope_arguments};
use craft::update::release::{expected_download_url, parse_sha256sums, same_download_url};
use craft::update::{Asset, Release, Stop};
use serde::Deserialize;

use crate::PhotocraftApp;

pub(crate) mod dialog;
#[cfg(test)]
mod tests;

/// The installer's file name ends with this: `ntmdigital-photo-0.24.7-windows-x64.msi`.
pub(crate) const MSI_SUFFIX: &str = "-windows-x64.msi";
/// The portable copy's: `ntmdigital-photo-0.24.7-windows-x64-portable.zip`.
pub(crate) const PORTABLE_SUFFIX: &str = "-windows-x64-portable.zip";
/// The checksum list every release carries (`.github/workflows/photo-release.yml`).
const SUMS: &str = "SHA256SUMS.txt";
/// The largest checksum list read.
const MAX_SUMS: usize = 1 << 20;
/// What the helper writes once it is done, in [`work_dir`].
const RESULT_FILE: &str = "result.json";
/// NTMapp: the note in [`work_dir`] that a helper was started ([`note_started`]).
const STARTED_FILE: &str = "started.json";
/// The portable copy's settings folder beside the exe (`photocraft_automation::app_dirs::PORTABLE_DATA_DIR`): never
/// written by an update.
const PORTABLE_DATA_DIR: &str = "PhotoCraftData";
/// How long the helper waits for the app to exit before it gives up, in seconds.
const EXIT_WAIT_SECONDS: u32 = 600;
/// The helper's message when the app did not exit in time ([`script`], [`report`]).
const NOT_CLOSED: &str = "the app did not close";
/// NTMapp: how long after its start a helper can still be at work, in seconds. Later, its process id may be
/// another program's.
const HELPER_SECONDS: i64 = 60 * 60;
/// NTMapp: the folder beside a portable copy's exe for the old files that a running program kept busy during an
/// update, until a later start removes them ([`remove_replaced`]).
const REPLACED_FOLDER: &str = "replaced-by-update";
/// NTMapp: how long after the installer's end the first window opens ([`settle_time`]).
const SETTLE: Duration = Duration::from_secs(5);

/// How this copy is installed, when this updater can replace it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstallKind {
    /// Installed by its MSI in this Windows Installer context.
    Msi(MsiScope),
    /// The portable zip: `portable.txt` beside the exe.
    Portable,
}

impl InstallKind {
    /// The end of the release file this kind installs from.
    pub(crate) fn suffix(self) -> &'static str {
        match self {
            InstallKind::Msi(_) => MSI_SUFFIX,
            InstallKind::Portable => PORTABLE_SUFFIX,
        }
    }
}

/// How a copy is installed: never one inside a cargo build tree, the portable copy when `portable.txt` sits beside
/// the exe, else an MSI copy when its context is confirmed (`msi_scope`, asked only then). `None` keeps the browser.
pub(crate) fn install_kind(cargo_tree: bool, portable: bool, msi_scope: impl FnOnce() -> Option<MsiScope>) -> Option<InstallKind> {
    if cargo_tree {
        return None;
    }
    if portable {
        return Some(InstallKind::Portable);
    }
    msi_scope().map(InstallKind::Msi)
}

/// NTMapp: whether `exe` has the name it ships under. A portable copy whose exe was renamed keeps the browser: the zip
/// holds no file of its name, so the update would fail after the whole download.
pub(crate) fn is_shipped_exe(exe: &Path) -> bool {
    exe.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(&format!("{}.exe", ntm_brand::photo::EXE)))
}

/// Whether `dir` lies in a cargo build tree: under a `target` folder beside a `Cargo.toml`.
pub(crate) fn is_cargo_tree(dir: &Path) -> bool {
    dir.ancestors().any(|a| a.file_name().is_some_and(|n| n == "target") && a.parent().is_some_and(|p| p.join("Cargo.toml").is_file()))
}

/// The Windows Installer context of this MSI copy, or `None` when it is not confirmed; it is never guessed.
///
/// - `app_paths`: the contexts whose `App Paths` entry for the exe (written by the MSI to HKMU: HKLM for everyone,
///   HKCU for this account) names the running exe. Exactly one must.
/// - `codes`: the product codes of the uninstall records named after the product. Exactly one must be.
/// - `probe`: Windows Installer's own registration of that product (`msi_context::probe`). It must agree with the
///   `App Paths` context; only when the lookup cannot run at all does the `App Paths` context stand, as
///   `msi_context::update_scope` keeps the uninstall record's.
#[cfg(any(windows, test))]
pub(crate) fn decide_scope(
    app_paths: &[MsiScope],
    codes: &[String],
    probe: impl FnOnce(&str) -> Result<MsiScope, craft::update::msi_context::ProbeError>,
) -> Option<MsiScope> {
    let first = *app_paths.first()?;
    if app_paths.iter().any(|s| *s != first) {
        return None;
    }
    let mut valid: Vec<&String> = codes.iter().filter(|c| craft::update::msi_context::valid_product_code(c)).collect();
    valid.sort_by_key(|c| c.to_ascii_uppercase());
    valid.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    let [code] = valid.as_slice() else { return None };
    match probe(code) {
        Ok(scope) => (scope == first).then_some(scope),
        Err(craft::update::msi_context::ProbeError::Unavailable(reason)) => {
            log::warn!("Windows Installer context lookup could not run ({reason}); keeping the App Paths context");
            Some(first)
        }
        Err(_) => None,
    }
}

/// Why a release cannot be installed from here. Each says what the user sees ([`Refusal::text`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The release has no file for this copy (named).
    NoPackage(String),
    /// The file's link is not this repository's download of this release and file.
    ForeignLink(String),
    /// `SHA256SUMS.txt` does not list the file, or lists it twice with different checksums.
    NotListed(String),
    /// The downloaded file does not match its published checksum; it was deleted.
    Mismatch(String),
}

impl Refusal {
    /// What the update window says.
    pub(crate) fn text(&self) -> String {
        let (line, file) = match self {
            Refusal::NoPackage(file) => (tl!("The release has no {file} for this copy."), file),
            Refusal::ForeignLink(file) => (tl!("The download link of {file} is not this app's release download, so it was not used."), file),
            Refusal::NotListed(file) => (tl!("SHA256SUMS.txt does not list {file}, so it was not installed."), file),
            Refusal::Mismatch(file) => (tl!("{file} does not match its published checksum, so it was deleted and not installed."), file),
        };
        crate::i18n::fmt(line, &[("file", file)])
    }
}

/// The two release files an update reads: this copy's package and the checksum list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Package {
    pub asset: Asset,
    pub sums: Asset,
}

/// Whether `asset`'s link is exactly `https://github.com/<repo>/releases/download/<tag>/<name>`.
fn own_link(asset: &Asset, repo: &str, tag: &str) -> bool {
    expected_download_url(repo, tag, &asset.name).is_some_and(|expected| same_download_url(&asset.url, &expected))
}

/// This copy's package of `release` (`<stem>-<version><suffix>`) and its `SHA256SUMS.txt`, both linked to this
/// repository's download of this very release.
pub(crate) fn package_for(release: &Release, kind: InstallKind, repo: &str, stem: &str) -> Result<Package, Refusal> {
    let name = format!("{stem}-{}{}", release.version_label(), kind.suffix());
    let asset = release.assets.iter().find(|a| a.name == name).ok_or_else(|| Refusal::NoPackage(name.clone()))?;
    if !own_link(asset, repo, &release.tag) {
        return Err(Refusal::ForeignLink(name));
    }
    let sums = release.sums_asset().ok_or_else(|| Refusal::NotListed(name.clone()))?;
    if !own_link(sums, repo, &release.tag) {
        return Err(Refusal::ForeignLink(SUMS.into()));
    }
    Ok(Package { asset: asset.clone(), sums: sums.clone() })
}

/// The checksum `SHA256SUMS.txt` (`text`) publishes for `name`.
pub(crate) fn published_sha(text: &str, name: &str) -> Result<String, Refusal> {
    parse_sha256sums(text).into_iter().find(|(_, n)| n == name).map(|(hash, _)| hash).ok_or_else(|| Refusal::NotListed(name.into()))
}

/// Checks the downloaded `path` against `sha256`; a file that does not match is deleted.
pub(crate) fn verify(path: &Path, sha256: &str) -> Result<(), Refusal> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match craft::update::http::sha256_file(path) {
        Ok(hash) if hash.eq_ignore_ascii_case(sha256) => Ok(()),
        _ => {
            let _ = std::fs::remove_file(path);
            Err(Refusal::Mismatch(name))
        }
    }
}

/// Where downloads, the helper's logs and its result file go: the temporary folder, never the program folder.
pub(crate) fn work_dir() -> PathBuf {
    std::env::temp_dir().join(format!("{}-update", ntm_brand::photo::FOLDER))
}

/// What the helper does after the app exits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// `msiexec /i <msi>` in `scope`.
    Msi { msi: PathBuf, scope: MsiScope },
    /// Unpack `zip` and copy it over `dir`, the folder of the exe.
    Portable { zip: PathBuf, dir: PathBuf },
}

/// Everything the helper script needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Helper {
    /// The app's process, which the helper waits for.
    pub pid: u32,
    /// The exe started again afterwards.
    pub exe: PathBuf,
    /// The version being installed, for the result file.
    pub version: String,
    /// [`work_dir`].
    pub work: PathBuf,
    pub step: Step,
}

/// `s` as a PowerShell single-quoted string: every quote PowerShell reads as one (the ASCII one and the typographic
/// U+2018 to U+201B) is doubled, and nothing inside is expanded.
pub(crate) fn ps_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// `path` as text, or an error for a path that is not valid Unicode (it could not be written into the script).
fn text(path: &Path) -> Result<&str, String> {
    path.to_str().ok_or_else(|| format!("{} is not valid Unicode", path.to_string_lossy()))
}

/// `msiexec`'s argument line: install `msi` quietly with a progress bar, no restart, in `scope`, with a verbose log.
/// One line, as `Start-Process -ArgumentList` passes it: the two paths in double quotes (a Windows path holds none).
pub(crate) fn msiexec_arguments(msi: &Path, scope: MsiScope, log: &Path) -> Result<String, String> {
    let (msi, log) = (text(msi)?, text(log)?);
    if msi.contains('"') || log.contains('"') {
        return Err("a path holds a double quote".into());
    }
    Ok(format!("/i \"{msi}\" /passive /norestart {} /l*v \"{log}\"", scope_arguments(scope).join(" ")))
}

/// The helper's log: the transcript of the script.
pub(crate) fn helper_log(work: &Path) -> PathBuf {
    work.join("helper.log")
}

/// `msiexec`'s verbose log.
pub(crate) fn msi_log(work: &Path) -> PathBuf {
    work.join("msiexec.log")
}

/// The helper's PowerShell script. It waits for the app, installs, writes [`RESULT_FILE`] (UTF-8 JSON: `version`,
/// `kind`, `ok`, `code`, `message`, `log`) and starts the exe again when it is there. `msiexec`'s 0, 1641 and 3010
/// are success (the last two want Windows restarted).
///
/// NTMapp: a company policy can forbid .NET calls in scripts. Everything that can fail is inside a `try`, and the way
/// of an MSI copy is cmdlets only, so the app is opened again there too. When the exe is gone at the end, no start of
/// the app can say so: the helper does, in a message box.
pub(crate) fn script(h: &Helper) -> Result<String, String> {
    let work = text(&h.work)?;
    let result = text(&h.work.join(RESULT_FILE))?.to_owned();
    let exe = text(&h.exe)?;
    // Split by hand: the script is for Windows, whichever system builds it (the tests).
    let (exe_dir, exe_name) = exe.rsplit_once(['\\', '/']).unwrap_or(("", exe));
    let transcript = text(&helper_log(&h.work))?.to_owned();
    let app = ntm_brand::photo::PRODUCT;
    let (kind, log, package, body) = match &h.step {
        Step::Msi { msi, scope } => {
            let log = msi_log(&h.work);
            let arguments = msiexec_arguments(msi, *scope, &log)?;
            let body = format!(
                "$msiexec = Join-Path $env:SystemRoot 'System32\\msiexec.exe'\n\
                 $p = Start-Process -FilePath $msiexec -ArgumentList {args} -Wait -PassThru\n\
                 $code = $p.ExitCode\n\
                 $ok = ($code -eq 0) -or ($code -eq 1641) -or ($code -eq 3010)\n\
                 if (-not $ok) {{ $reason = {stopped}.Replace('{{code}}', [string]$code) }}\n\
                 Write-Result $ok $code ''\n",
                args = ps_literal(&arguments),
                stopped = ps_literal(tl!("The installer stopped with code {code}.")),
            );
            ("msi", text(&log)?.to_owned(), msi, body)
        }
        Step::Portable { zip, dir } => {
            let staging = text(&h.work.join("staging"))?.to_owned();
            let backup = text(&h.work.join("backup"))?.to_owned();
            let still_running = crate::i18n::fmt(
                tl!(
                    "Still running from the same folder: {programs}. Close every {app} window, quit the AI app that is connected to {app}, and install the update again."
                ),
                &[("app", app)],
            );
            let body = format!(
                "$staging = {staging}\n\
                 $backup = {backup}\n\
                 $dest = {dest}\n\
                 foreach ($dir in @($staging, $backup)) {{ if (Test-Path -LiteralPath $dir) {{ Remove-Item -LiteralPath $dir -Recurse -Force }} }}\n\
                 Expand-Archive -LiteralPath {zip} -DestinationPath $staging -Force\n\
                 if (-not (Test-Path -LiteralPath ([IO.Path]::Combine($staging, {exe_name})))) {{ throw ('the zip has no ' + {exe_name} + ' at its root') }}\n\
                 $root = (Get-Item -LiteralPath $staging).FullName.TrimEnd('\\') + '\\'\n\
                 $files = @(Get-ChildItem -LiteralPath $staging -Recurse -File -Force | ForEach-Object {{ $_.FullName.Substring($root.Length) }} | Where-Object {{ -not ($_.Split('\\')[0] -ieq {data}) }})\n\
                 $saved = @()\n\
                 foreach ($rel in $files) {{\n\
                 \x20 $target = [IO.Path]::Combine($dest, $rel)\n\
                 \x20 if (Test-Path -LiteralPath $target) {{\n\
                 \x20   $keep = [IO.Path]::Combine($backup, $rel)\n\
                 \x20   [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($keep))\n\
                 \x20   [IO.File]::Copy($target, $keep, $true)\n\
                 \x20   $saved += $rel\n\
                 \x20 }}\n\
                 }}\n\
                 $replaced = [IO.Path]::Combine($dest, {replaced})\n\
                 $moved = @{{}}\n\
                 function Move-Aside([string] $rel) {{\n\
                 \x20 $target = [IO.Path]::Combine($dest, $rel)\n\
                 \x20 $old = [IO.Path]::Combine($replaced, (Get-Date).ToString('yyyyMMddHHmmss') + '-' + $moved.Count + '-' + [IO.Path]::GetFileName($rel))\n\
                 \x20 $new = $old + '.new'\n\
                 \x20 [void][IO.Directory]::CreateDirectory($replaced)\n\
                 \x20 [IO.File]::Copy([IO.Path]::Combine($staging, $rel), $new, $true)\n\
                 \x20 try {{ [IO.File]::Move($target, $old) }} catch {{ $why = $_; Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue; throw $why }}\n\
                 \x20 try {{ [IO.File]::Move($new, $target) }} catch {{ $why = $_; [IO.File]::Move($old, $target); throw $why }}\n\
                 \x20 $moved[$rel] = $old\n\
                 }}\n\
                 try {{\n\
                 \x20 foreach ($rel in $files) {{\n\
                 \x20   $srcFile = [IO.Path]::Combine($staging, $rel)\n\
                 \x20   $target = [IO.Path]::Combine($dest, $rel)\n\
                 \x20   [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))\n\
                 \x20   for ($try = 1; ; $try++) {{\n\
                 \x20     try {{ [IO.File]::Copy($srcFile, $target, $true); break }} catch {{ $failure = $_ }}\n\
                 \x20     try {{ Move-Aside $rel; break }} catch {{ }}\n\
                 \x20     if ($try -ge 10) {{ throw $failure }}\n\
                 \x20     Start-Sleep -Milliseconds 500\n\
                 \x20   }}\n\
                 \x20 }}\n\
                 }} catch {{\n\
                 \x20 $failure = $_\n\
                 \x20 foreach ($rel in $saved) {{\n\
                 \x20   $target = [IO.Path]::Combine($dest, $rel)\n\
                 \x20   try {{\n\
                 \x20     if ($moved.ContainsKey($rel)) {{ if (Test-Path -LiteralPath $target) {{ Remove-Item -LiteralPath $target -Force }}; [IO.File]::Move($moved[$rel], $target) }}\n\
                 \x20     else {{ [IO.File]::Copy([IO.Path]::Combine($backup, $rel), $target, $true) }}\n\
                 \x20   }} catch {{ }}\n\
                 \x20 }}\n\
                 \x20 $names = @()\n\
                 \x20 try {{ $names = @(Get-Process | ForEach-Object {{ try {{ $_.Path }} catch {{ }} }} | Where-Object {{ $_ -and $_.StartsWith($dest.TrimEnd('\\') + '\\', [StringComparison]::OrdinalIgnoreCase) }} | ForEach-Object {{ Split-Path -Leaf $_ }} | Sort-Object -Unique) }} catch {{ }}\n\
                 \x20 if ($names.Count -gt 0) {{ throw ($failure.Exception.Message + ' ' + {still_running}.Replace('{{programs}}', ($names -join ', '))) }}\n\
                 \x20 throw $failure\n\
                 }}\n\
                 Write-Result $true 0 ''\n",
                staging = ps_literal(&staging),
                backup = ps_literal(&backup),
                dest = ps_literal(text(dir)?),
                zip = ps_literal(text(zip)?),
                exe_name = ps_literal(exe_name),
                data = ps_literal(PORTABLE_DATA_DIR),
                replaced = ps_literal(REPLACED_FOLDER),
                still_running = ps_literal(&still_running),
            );
            ("portable", transcript.clone(), zip, body)
        }
    };
    let say = |line: &str, args: &[(&str, &str)]| ps_literal(&crate::i18n::fmt(line, args));
    // NTMapp: `Start-Process` reads a `[` in its working folder as a wildcard, so the folder goes in escaped.
    Ok(format!(
        "$ErrorActionPreference = 'Stop'\n\
         $result = {result}\n\
         $exe = {exe}\n\
         $reason = ''\n\
         function Write-Result($ok, $code, $message) {{\n\
         \x20 $fields = @{{ version = {version}; kind = {kind}; ok = [bool]$ok; code = [int64]$code; message = [string]$message; log = {log} }}\n\
         \x20 try {{ Set-Content -LiteralPath $result -Value (ConvertTo-Json -InputObject $fields -Compress) -Encoding UTF8 }} catch {{ Write-Output ('could not write the result: ' + $_.Exception.Message) }}\n\
         }}\n\
         try {{ New-Item -ItemType Directory -Force -Path {work} | Out-Null }} catch {{ }}\n\
         try {{ Start-Transcript -LiteralPath {transcript} -Force | Out-Null }} catch {{ }}\n\
         try {{\n\
         \x20 $app = Get-Process -Id {pid} -ErrorAction SilentlyContinue\n\
         \x20 if ($app) {{ Wait-Process -InputObject $app -Timeout {EXIT_WAIT_SECONDS} -ErrorAction SilentlyContinue }}\n\
         \x20 if ($app -and -not $app.HasExited) {{ Write-Result $false -1 {not_closed}; exit 1 }}\n\
         {body}\
         }} catch {{\n\
         \x20 $reason = $_.Exception.Message\n\
         \x20 Write-Result $false -1 $reason\n\
         }}\n\
         try {{ Stop-Transcript | Out-Null }} catch {{ }}\n\
         if (Test-Path -LiteralPath $exe) {{\n\
         \x20 try {{ Start-Process -FilePath $exe -WorkingDirectory ([Management.Automation.WildcardPattern]::Escape({exe_dir})) }} catch {{ Start-Process -FilePath $exe }}\n\
         }} else {{\n\
         \x20 $text = @({gone})\n\
         \x20 if ($reason) {{ $text += {failed}.Replace('{{reason}}', $reason) }}\n\
         \x20 $text += @({again}, {logged})\n\
         \x20 try {{ Add-Type -AssemblyName System.Windows.Forms; [void][Windows.Forms.MessageBox]::Show(($text -join \"`r`n`r`n\"), {title}, 'OK', 'Warning', 'Button1', 'DefaultDesktopOnly') }} catch {{ }}\n\
         }}\n",
        work = ps_literal(work),
        transcript = ps_literal(&transcript),
        result = ps_literal(&result),
        exe = ps_literal(exe),
        exe_dir = ps_literal(exe_dir),
        version = ps_literal(&h.version),
        kind = ps_literal(kind),
        pid = h.pid,
        not_closed = ps_literal(NOT_CLOSED),
        body = indent(&body),
        gone = say(tl!("{app} can't be opened after the update: {exe} is missing."), &[("app", app), ("exe", exe)]),
        failed = ps_literal(tl!("The update could not be installed: {reason}")),
        again = say(tl!("To get it back, open {file}."), &[("file", text(package)?)]),
        logged = say(tl!("The log is at {log}"), &[("log", &log)]),
        title = ps_literal(app),
        log = ps_literal(&log),
    ))
}

/// `body` indented one step inside the script's `try`.
fn indent(body: &str) -> String {
    body.lines().map(|line| format!("  {line}\n")).collect()
}

/// `script` as `-EncodedCommand` takes it: base64 of its UTF-16LE.
pub(crate) fn encoded(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// PowerShell's arguments for the helper: no profile, no prompts, no window, the script encoded.
pub(crate) fn powershell_arguments(script: &str) -> Vec<String> {
    ["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-EncodedCommand"]
        .into_iter()
        .map(str::to_owned)
        .chain([encoded(script)])
        .collect()
}

/// What the helper wrote ([`script`]).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub version: String,
    pub kind: String,
    pub ok: bool,
    pub code: i64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub log: String,
}

/// The result file at `path`, read and then deleted so it is reported once. `None` when there is none or it is
/// unreadable.
pub(crate) fn take_outcome(path: &Path) -> Option<Outcome> {
    let bytes = std::fs::read(path).ok()?;
    let _ = std::fs::remove_file(path);
    let text = String::from_utf8_lossy(&bytes);
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// NTMapp: how much longer the first window waits, `age` after the helper wrote `result`. An installer has only just
/// put the new Start menu shortcut in place, and a window that opens before Windows has read it keeps a blank icon on
/// the taskbar until the app is closed. A portable copy has no shortcut, and a failed install brought no new one.
fn settle_time(result: &str, age: Duration) -> Duration {
    let last = serde_json::from_str::<Outcome>(result.trim_start_matches('\u{feff}'));
    if last.is_ok_and(|last| last.ok && last.kind == "msi") { SETTLE.saturating_sub(age) } else { Duration::ZERO }
}

/// NTMapp: sleeps for the [`settle_time`] of the update installed just now, if there was one. For the program's
/// start, right before its window: it blocks. The helper of the version before this one may have started it, so the
/// wait is here and not in the helper.
pub fn wait_for_the_new_shortcut() {
    if !cfg!(windows) {
        return;
    }
    let path = work_dir().join(RESULT_FILE);
    let Ok(written) = std::fs::metadata(&path).and_then(|file| file.modified()) else { return };
    // A time still to come (the clock was set back) says nothing.
    let (Ok(age), Ok(result)) = (SystemTime::now().duration_since(written), std::fs::read_to_string(&path)) else { return };
    let wait = settle_time(&result, age);
    if !wait.is_zero() {
        log::info!("an update was installed just now: the window opens in {} ms", wait.as_millis());
        std::thread::sleep(wait);
    }
}

/// What the next start says about `outcome`, run as version `running`: a notice's title (an English key, translated
/// when shown) with the values to fill in (already translated), and whether it is a failure. The words are craft's update result words, as the Editor shows
/// them: `{app} updated to {version}.` and `The update could not be installed: {reason}`.
pub(crate) fn report(outcome: &Outcome, running: &str) -> (&'static str, Vec<(String, String)>, bool) {
    let app = ntm_brand::photo::PRODUCT;
    let installed = craft::update::parse_version(&outcome.version);
    let same = installed.is_some() && installed == craft::update::parse_version(running);
    let restart = matches!(outcome.code, 1641 | 3010);
    if outcome.ok && (same || restart) {
        let version =
            if restart { crate::i18n::fmt(tl!("{version} (restart Windows to finish)"), &[("version", &outcome.version)]) } else { outcome.version.clone() };
        return ("{app} updated to {version}.", vec![("app".to_owned(), app.to_owned()), ("version".to_owned(), version)], false);
    }
    let (reason, log) = if outcome.ok {
        (
            crate::i18n::fmt(
                tl!("The installer finished, but this copy is still {running}, not {version}."),
                &[("running", running), ("version", &outcome.version)],
            ),
            true,
        )
    } else if outcome.message == NOT_CLOSED {
        (crate::i18n::fmt(tl!("{app} didn't close in time, so nothing was installed."), &[("app", app)]), false)
    } else if outcome.kind == "msi" && outcome.code >= 0 {
        (crate::i18n::fmt(tl!("The installer stopped with code {code}."), &[("code", &outcome.code.to_string())]), true)
    } else {
        (outcome.message.clone(), true)
    };
    let reason =
        if log && !outcome.log.is_empty() { format!("{reason} {}", crate::i18n::fmt(tl!("The log is at {log}"), &[("log", &outcome.log)])) } else { reason };
    ("The update could not be installed: {reason}", vec![("reason".to_owned(), reason)], true)
}

/// NTMapp: the note a started helper leaves until its result is there: security software may stop it at once, and it
/// can't say so itself.
#[derive(serde::Serialize, Deserialize)]
struct Started {
    kind: String,
    version: String,
    /// The helper's process, and when it started (Unix seconds).
    #[serde(default)]
    helper: u32,
    #[serde(default)]
    at: i64,
}

/// NTMapp: notes in `h`'s folder that it runs as the process `helper` since `now`.
fn note_started(h: &Helper, helper: u32, now: i64) {
    let kind = if matches!(h.step, Step::Portable { .. }) { "portable" } else { "msi" };
    let note = Started { kind: kind.into(), version: h.version.clone(), helper, at: now };
    if let Ok(text) = serde_json::to_string(&note)
        && let Err(e) = std::fs::write(h.work.join(STARTED_FILE), text)
    {
        log::warn!("the start of the update helper couldn't be noted: {e}");
    }
}

/// NTMapp: whether the last helper is still at work in `work` at `now`: it wrote no result yet, and its process is
/// there (`runs`). It may only just have started: someone opened the app without waiting for it.
pub(crate) fn helper_works(work: &Path, now: i64, runs: impl FnOnce(u32) -> bool) -> bool {
    let started = || serde_json::from_str::<Started>(&std::fs::read_to_string(work.join(STARTED_FILE)).ok()?).ok();
    !work.join(RESULT_FILE).exists() && started().is_some_and(|s| (0..HELPER_SECONDS).contains(&now.saturating_sub(s.at)) && runs(s.helper))
}

/// NTMapp: whether the process `pid` runs.
#[cfg(windows)]
fn process_runs(pid: u32) -> bool {
    !craft::update::process::wait_for_exit(pid, std::time::Duration::ZERO)
}

/// Off Windows no helper is ever started.
#[cfg(not(windows))]
fn process_runs(_pid: u32) -> bool {
    false
}

/// NTMapp: what the last update left in `work` came to, for a start running `running`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LastUpdate {
    /// The helper wrote its result.
    Finished(Outcome),
    /// The helper started but was ended before it wrote a result, and `version` isn't installed.
    Stopped { kind: String, version: String },
}

/// NTMapp: reads what the last update left in `work`, once. `None` when there is nothing to tell.
pub(crate) fn take_last_update(work: &Path, running: &str) -> Option<LastUpdate> {
    let note = work.join(STARTED_FILE);
    let started = std::fs::read_to_string(&note).ok();
    let _ = std::fs::remove_file(&note);
    if let Some(outcome) = take_outcome(&work.join(RESULT_FILE)) {
        return Some(LastUpdate::Finished(outcome));
    }
    let last: Started = serde_json::from_str(&started?).ok()?;
    let versions = craft::update::parse_version(&last.version).zip(craft::update::parse_version(running));
    if !versions.is_some_and(|(new, now)| craft::update::is_newer(&new, &now)) {
        // The version is in place, by the helper or by hand: nothing is left to look at.
        let _ = std::fs::remove_dir_all(work);
        return None;
    }
    Some(LastUpdate::Stopped { kind: last.kind, version: last.version })
}

/// NTMapp: the release `version` with only what the failure window needs, built from this app's own release names: its
/// page and this copy's package (`kind` as the helper's files name it).
fn past_release(kind: &str, version: &str) -> (Release, Option<Package>) {
    let suffix = if kind == "portable" { PORTABLE_SUFFIX } else { MSI_SUFFIX };
    let repo = crate::UPDATE_APP.repo;
    let parsed = craft::update::parse_version(version);
    let tag = format!("{}v{version}", crate::release_feed::TAG_PREFIX);
    let name = format!("{}-{version}{suffix}", ntm_brand::photo::EXE);
    let url = parsed.as_ref().and_then(|_| expected_download_url(repo, &tag, &name));
    let page = if parsed.is_some() { format!("https://github.com/{repo}/releases/tag/{tag}") } else { format!("https://github.com/{repo}/releases") };
    let package = url.map(|url| Package { asset: Asset { name, url, ..Default::default() }, sums: Asset::default() });
    (Release { tag, version: parsed, html_url: page, ..Default::default() }, package)
}

/// NTMapp: removes the old files an update moved aside in the portable copy's folder `dir`, because a program was
/// running from them. One that still runs stays until a later start.
pub(crate) fn remove_replaced(dir: &Path) {
    let folder = dir.join(REPLACED_FOLDER);
    // Never through a link: only the folder an update made is emptied.
    if !std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
        return;
    }
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let _ = std::fs::remove_file(entry.path());
    }
    let _ = std::fs::remove_dir(&folder);
}

/// At start, once: says how the update the helper ran ended, when it ran one. A success is a notice.
///
/// NTMapp: a failure shows in the window of a failed download, as in the Editor, with the way to the browser.
fn report_outcome(app: &mut PhotocraftApp, state: &mut State) {
    let work = work_dir();
    if helper_works(&work, craft::update::now(), process_runs) {
        log::info!("the update helper is still at work");
        return;
    }
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        remove_replaced(dir);
    }
    if let Some(last) = take_last_update(&work, photocraft_engine::build_info::VERSION) {
        tell_last_update(app, state, &work, &last);
    }
}

/// Says how `last` ended ([`report_outcome`]).
pub(crate) fn tell_last_update(app: &mut PhotocraftApp, state: &mut State, work: &Path, last: &LastUpdate) {
    let (reason, kind, version) = match last {
        LastUpdate::Finished(outcome) => {
            let (title, args, failed) = report(outcome, photocraft_engine::build_info::VERSION);
            if !failed {
                let _ = std::fs::remove_dir_all(work);
                let id = app.ui.alloc_id();
                app.ui.notices.push(crate::notices::Notice {
                    id,
                    title: title.into(),
                    lines: Vec::new(),
                    tone: crate::notices::Tone::Good,
                    dismiss_pref: None,
                    args,
                    sticky: false,
                });
                return;
            }
            let reason = args.into_iter().find(|(key, _)| key == "reason").map(|(_, reason)| reason).unwrap_or_default();
            (reason, &outcome.kind, &outcome.version)
        }
        LastUpdate::Stopped { kind, version } => {
            let line = tl!("The update to {version} was stopped before it finished, probably by security software on this computer.");
            (crate::i18n::fmt(line, &[("version", version)]), kind, version)
        }
    };
    log::warn!("the last update failed: {reason}");
    let (release, package) = past_release(kind, version);
    let phase = Phase::Failed(reason);
    let window = app.framework.dialogs.open(dialog::InstallDialog::new(view(&release, InstallKind::Portable, package.as_ref(), &phase)));
    state.job = Some(Job { release, kind: InstallKind::Portable, package, window, phase });
}

/// NTMapp: whether the window says why an update failed. The prompt that offers it again waits for that window.
pub(crate) fn tells_failure(state: &State) -> bool {
    matches!(state.job, Some(Job { phase: Phase::Failed(_), .. }))
}

/// How the running copy is installed (Windows; `None` elsewhere).
fn current_kind() -> Option<InstallKind> {
    if !cfg!(windows) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let portable = dir.join("portable.txt").is_file();
    if portable && !is_shipped_exe(&exe) {
        return None;
    }
    install_kind(is_cargo_tree(dir), portable, || msi_scope(&exe))
}

#[cfg(windows)]
fn msi_scope(exe: &Path) -> Option<MsiScope> {
    windows::msi_scope(exe)
}

#[cfg(not(windows))]
fn msi_scope(_exe: &Path) -> Option<MsiScope> {
    None
}

/// The registry reads of [`decide_scope`].
#[cfg(windows)]
mod windows {
    use std::path::{Path, PathBuf};

    use craft::update::msi_context::MsiScope;
    use winsafe::{HKEY, RegistryValue, co};

    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

    /// The hives the MSI writes to with HKMU, each with its context.
    fn hives() -> [(HKEY, co::KEY, MsiScope); 3] {
        [
            (HKEY::LOCAL_MACHINE, co::KEY::READ | co::KEY::WOW64_64KEY, MsiScope::PerMachine),
            (HKEY::LOCAL_MACHINE, co::KEY::READ | co::KEY::WOW64_32KEY, MsiScope::PerMachine),
            (HKEY::CURRENT_USER, co::KEY::READ, MsiScope::PerUser),
        ]
    }

    fn string(value: RegistryValue) -> Option<String> {
        match value {
            RegistryValue::Sz(s) | RegistryValue::ExpandSz(s) => Some(s),
            _ => None,
        }
    }

    fn same_file(a: &Path, b: &Path) -> bool {
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
            _ => false,
        }
    }

    pub(super) fn msi_scope(exe: &Path) -> Option<MsiScope> {
        let app_paths_key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{}.exe", ntm_brand::photo::EXE);
        let mut app_paths = Vec::new();
        let mut codes = Vec::new();
        for (hive, access, scope) in hives() {
            if let Ok(key) = hive.RegOpenKeyEx(Some(&app_paths_key), co::REG_OPTION::default(), access)
                && let Some(target) = key.RegQueryValueEx(None).ok().and_then(string)
                && same_file(&PathBuf::from(target.trim().trim_matches('"')), exe)
            {
                app_paths.push(scope);
            }
            let Ok(root) = hive.RegOpenKeyEx(Some(UNINSTALL), co::REG_OPTION::default(), access) else { continue };
            let Ok(names) = root.RegEnumKeyEx() else { continue };
            for name in names.flatten().take(4096) {
                let Ok(entry) = root.RegOpenKeyEx(Some(&name), co::REG_OPTION::default(), access) else { continue };
                if entry.RegQueryValueEx(Some("DisplayName")).ok().and_then(string).is_some_and(|n| n == ntm_brand::photo::PRODUCT) {
                    codes.push(name);
                }
            }
        }
        super::decide_scope(&app_paths, &codes, craft::update::msi_context::probe)
    }
}

/// A download in progress, read by the window each pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    /// Reading the checksum list.
    Starting,
    Bytes {
        done: u64,
        total: u64,
    },
    Reconnecting {
        done: u64,
        total: u64,
    },
    /// Downloaded and checked.
    Done(PathBuf),
    Failed(String),
    Cancelled,
}

/// A running download: its stop switch and what it reports.
struct Download {
    stop: Arc<Stop>,
    cancelled: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
}

impl Download {
    fn progress(&self) -> Progress {
        self.progress.lock().map(|p| p.clone()).unwrap_or(Progress::Failed(String::new()))
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.stop.cancel();
    }
}

/// Downloads `package` of the release tagged `tag` on a thread: the checksum list, then the package into
/// `<work>/downloads/<tag>/`, checked against the list.
fn start_download(package: Package, tag: String) -> Download {
    let stop = Arc::new(Stop::default());
    let cancelled = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(Mutex::new(Progress::Starting));
    let set = {
        let progress = progress.clone();
        move |p: Progress| {
            if let Ok(mut slot) = progress.lock() {
                *slot = p;
            }
        }
    };
    let (thread_stop, thread_cancelled) = (stop.clone(), cancelled.clone());
    let spawned = std::thread::Builder::new().name("update-download".into()).spawn({
        let set = set.clone();
        move || {
            let outcome = download(&package, &tag, &thread_stop, &mut |p| set(p));
            set(match outcome {
                _ if thread_cancelled.load(Ordering::SeqCst) => Progress::Cancelled,
                Ok(path) => Progress::Done(path),
                Err(why) => Progress::Failed(why),
            });
        }
    });
    if let Err(e) = spawned {
        set(Progress::Failed(crate::i18n::fmt(tl!("The download failed: {why}"), &[("why", &e.to_string())])));
    }
    Download { stop, cancelled, progress }
}

/// The download itself ([`start_download`]).
fn download(package: &Package, tag: &str, stop: &Stop, report: &mut dyn FnMut(Progress)) -> Result<PathBuf, String> {
    let failed = |why: String| crate::i18n::fmt(tl!("The download failed: {why}"), &[("why", &why)]);
    let http = craft::update::Http::new(&format!("{}/Update", ntm_brand::photo::FOLDER)).map_err(failed)?;
    let sums = http.get_bytes(&package.sums.url, MAX_SUMS).map_err(failed)?.ok_or_else(|| Refusal::NotListed(package.asset.name.clone()).text())?;
    let sha = published_sha(&String::from_utf8_lossy(&sums), &package.asset.name).map_err(|r| r.text())?;
    let dest = work_dir().join("downloads").join(tag).join(&package.asset.name);
    http.download(&package.asset.url, &dest, package.asset.size, &sha, stop, &mut |t| {
        report(match t {
            craft::update::http::Transfer::Bytes { done, total } => Progress::Bytes { done, total },
            craft::update::http::Transfer::Reconnecting { done, total } => Progress::Reconnecting { done, total },
        })
    })
    .map_err(download_error)?;
    verify(&dest, &sha).map_err(|r| r.text())?;
    Ok(dest)
}

/// What the window says when the package's download ends in `error`: a connection that stayed down pauses it
/// (craft keeps the part already downloaded).
pub(crate) fn download_error(error: String) -> String {
    if error == craft::update::protocol::PAUSED {
        tl!("The connection was lost. Try again later; the part already downloaded is kept.").to_owned()
    } else {
        crate::i18n::fmt(tl!("The download failed: {why}"), &[("why", &error)])
    }
}

/// Starts the helper ([`script`]) without waiting for it.
///
/// NTMapp: the note of its start stays until it wrote its result ([`take_last_update`]).
fn spawn_helper(helper: &Helper) -> Result<(), String> {
    let script = script(helper)?;
    for last in [RESULT_FILE, STARTED_FILE] {
        let _ = std::fs::remove_file(helper.work.join(last));
    }
    let mut cmd = powershell(&powershell_arguments(&script));
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let pid = cmd.spawn().map(|child| child.id()).map_err(|e| format!("couldn't start it ({e})"))?;
    note_started(helper, pid, craft::update::now());
    Ok(())
}

/// Windows PowerShell with `args`.
///
/// NTMapp: it works in the Windows folder, never in the one it would inherit: Explorer opens the app in the folder of
/// the file that was double-clicked, and `Start-Process` fails when that folder's name has a `[`.
fn powershell(args: &[String]) -> std::process::Command {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let program = Some(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")).filter(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("powershell.exe"));
    let mut cmd = craft::update::process::command(program);
    cmd.args(args).current_dir(root);
    cmd
}

/// Where one Download and Install stands.
enum Phase {
    /// Unsaved work holds it back; nothing was downloaded.
    SaveFirst,
    /// The package is downloading; `cancelling` once Cancel was picked.
    Downloading { download: Download, cancelling: bool },
    /// The helper started and the app was asked to close.
    Closing,
    /// It cannot be installed from here, for this reason.
    Failed(String),
}

/// One Download and Install, from the prompt's button to the app closing.
pub(crate) struct Job {
    release: Release,
    kind: InstallKind,
    /// This copy's package; `None` when the release's links were refused.
    package: Option<Package>,
    window: craft::ui::dialog::DialogId,
    phase: Phase,
}

/// The update installer's state in the app.
#[derive(Default)]
pub(crate) struct State {
    job: Option<Job>,
    /// The last update's result file was read.
    reported: bool,
    /// How this copy is installed, read once when the first update prompt shows (`None` until then).
    kind: Option<Option<InstallKind>>,
    /// The updater's prompt is open.
    prompt_open: bool,
}

/// Each pass of the updater: whether its prompt is open and, the first time it is, how this copy is installed.
pub(crate) fn note_prompt(state: &mut State, prompt_open: bool) {
    state.prompt_open = prompt_open;
    if prompt_open && state.kind.is_none() {
        state.kind = Some(current_kind());
    }
}

/// The words the update prompt shows with: its Download reads Download and Install where this copy installs the
/// update itself, as in the Editor; only while the prompt is open. `None` keeps craft's words.
pub(crate) fn prompt_words(state: &State) -> Option<craft::i18n::WordRows> {
    if !state.prompt_open {
        return None;
    }
    state.kind.flatten()?;
    Some(craft::i18n::WordRows::new().row(craft::i18n::Word::keyed("updateDialog.download", "Download"), tl!("Download and Install")))
}

/// What Download and Install of a release does first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Opening {
    /// The release has no file for this copy: the browser, as before.
    Browser,
    /// The release's links were refused; the window says why.
    Failed(String),
    /// Unsaved work: the window asks for a save first.
    SaveFirst(Package),
    /// Download this package.
    Download(Package),
}

/// What Download and Install of `release` does first for a copy installed as `kind`, with or without unsaved work.
pub(crate) fn opening(release: &Release, kind: InstallKind, unsaved: bool) -> Opening {
    match package_for(release, kind, crate::UPDATE_APP.repo, ntm_brand::photo::EXE) {
        Err(Refusal::NoPackage(_)) => Opening::Browser,
        Err(refusal) => Opening::Failed(refusal.text()),
        Ok(package) if unsaved => Opening::SaveFirst(package),
        Ok(package) => Opening::Download(package),
    }
}

/// The prompt's Download and Install of `release`: opens the window and returns `true` when this copy installs
/// updates from here, else `false` (the caller opens the browser).
pub(crate) fn offer(app: &mut PhotocraftApp, state: &mut State, release: &Release) -> bool {
    let kind = *state.kind.get_or_insert_with(current_kind);
    let Some(kind) = kind else { return false };
    offer_as(app, state, release, kind)
}

/// [`offer`] for a copy installed as `kind`.
pub(crate) fn offer_as(app: &mut PhotocraftApp, state: &mut State, release: &Release, kind: InstallKind) -> bool {
    let (package, phase) = match opening(release, kind, app.has_unsaved_work()) {
        Opening::Browser => return false,
        Opening::Failed(why) => (None, Phase::Failed(why)),
        Opening::SaveFirst(package) => (Some(package), Phase::SaveFirst),
        Opening::Download(package) => {
            let download = start_download(package.clone(), release.tag.clone());
            (Some(package), Phase::Downloading { download, cancelling: false })
        }
    };
    if let Some(old) = state.job.take() {
        if let Phase::Downloading { download, .. } = &old.phase {
            download.cancel();
        }
        app.framework.dialogs.close_by_id(old.window);
    }
    let window = app.framework.dialogs.open(dialog::InstallDialog::new(view(release, kind, package.as_ref(), &phase)));
    state.job = Some(Job { release: release.clone(), kind, package, window, phase });
    true
}

/// What the window shows for an update of `release` to a copy installed as `kind`, at `phase`.
fn view(release: &Release, kind: InstallKind, package: Option<&Package>, phase: &Phase) -> dialog::View {
    match phase {
        Phase::SaveFirst => dialog::View::SaveFirst,
        Phase::Downloading { download, cancelling } => {
            let size = package.map_or(0, |p| p.asset.size);
            let (done, total, reconnecting) = match download.progress() {
                Progress::Bytes { done, total } => (done, total, false),
                Progress::Reconnecting { done, total } => (done, total, true),
                _ => (0, 0, false),
            };
            dialog::View::Downloading {
                version: release.version_label(),
                done,
                total: if total > 0 { total } else { size },
                reconnecting,
                cancelling: *cancelling,
                elevates: kind == InstallKind::Msi(MsiScope::PerMachine),
            }
        }
        Phase::Closing => dialog::View::Closing,
        Phase::Failed(why) => dialog::View::Failed(why.clone()),
    }
}

/// Each pass, before the dialog host runs: answers the window, follows the download and, once the package is
/// checked, starts the helper and closes the app. Closing the window during the download cancels it.
pub(crate) fn pump(app: &mut PhotocraftApp, state: &mut State, ctx: &egui::Context) {
    if !state.reported {
        state.reported = true;
        report_outcome(app, state);
    }
    let Some(job) = state.job.as_mut() else { return };
    let window = job.window;
    if let Some(answer) = app.framework.dialogs.take_by_id::<dialog::InstallDialog>(window) {
        if let Phase::Downloading { download, .. } = &job.phase {
            download.cancel();
        }
        if answer.ok() == Some(dialog::Choice::Browser) {
            let url = match &job.package {
                Some(package) if package.asset.url.starts_with("https://") => Some(package.asset.url.clone()),
                _ => craft::update::release::safe_release_html_url(crate::UPDATE_APP.repo, &job.release.html_url),
            };
            if let Some(url) = url {
                let _ = crate::links::open(app, ctx, &url);
            }
        }
        state.job = None;
        return;
    }
    let cancel = app.framework.dialogs.get_mut_by_id::<dialog::InstallDialog>(window).is_some_and(dialog::InstallDialog::take_cancel);
    let mut finished = false;
    if let Phase::Downloading { download, cancelling } = &mut job.phase {
        if cancel && !*cancelling {
            download.cancel();
            *cancelling = true;
        }
        let progress = download.progress();
        let next = match progress {
            // A cancelled download closes the window, whatever it came to.
            Progress::Cancelled | Progress::Done(_) | Progress::Failed(_) if *cancelling => {
                finished = true;
                None
            }
            Progress::Failed(why) => Some(Phase::Failed(why)),
            Progress::Done(_) if app.has_unsaved_work() => Some(Phase::SaveFirst),
            Progress::Done(path) => Some(match install(app, job.kind, &job.release, path) {
                Ok(()) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    Phase::Closing
                }
                Err(why) => Phase::Failed(why),
            }),
            _ => None,
        };
        if let Some(next) = next {
            job.phase = next;
        }
    }
    if finished {
        app.framework.dialogs.cancel_by_id(ctx, window);
        let _ = app.framework.dialogs.take_by_id::<dialog::InstallDialog>(window);
        state.job = None;
        return;
    }
    let view = view(&job.release, job.kind, job.package.as_ref(), &job.phase);
    if let Some(dialog) = app.framework.dialogs.get_mut_by_id::<dialog::InstallDialog>(window) {
        dialog.set_view(view);
    }
    if matches!(job.phase, Phase::Downloading { .. }) {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}

/// Starts the helper for the checked package at `path` of `release`, unless work is unsaved.
fn install(app: &PhotocraftApp, kind: InstallKind, release: &Release, path: PathBuf) -> Result<(), String> {
    if app.has_unsaved_work() {
        return Err(tl!("Save or close your open work first; the update restarts the app.").to_owned());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let work = work_dir();
    if work.starts_with(&dir) {
        return Err(tl!("The temporary folder is inside the program folder, so the update was not installed.").to_owned());
    }
    let step = match kind {
        InstallKind::Msi(scope) => Step::Msi { msi: path, scope },
        InstallKind::Portable => Step::Portable { zip: path, dir },
    };
    let helper = Helper { pid: std::process::id(), exe, version: release.version_label(), work, step };
    spawn_helper(&helper).map_err(|why| crate::i18n::fmt(tl!("The installer could not be started: {why}"), &[("why", &why)]))
}
