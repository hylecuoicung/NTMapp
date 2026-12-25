//! Download and Install: the update prompt's way to put a new release in place in a copy that is not
//! code-signed.
//!
//! craft-update's own self-update only trusts Authenticode-signed Windows copies, and this fork's builds
//! are not signed. So the fork does it itself, with craft-update's public pieces: the release's own
//! download links (`release::expected_download_url`), its `SHA256SUMS.txt`, the resuming download with
//! progress and Stop (`Http::download`), and the Windows Installer context of the copy (`msi_context`).
//!
//! What happens, on Windows only (elsewhere the prompt keeps its browser link):
//! - The copy is an MSI install (no `portable.txt` beside the exe) or a portable one (the marker is there).
//!   A copy that is neither (a cargo build, an exe under another name) keeps the browser link, and so does
//!   an MSI copy whose Windows Installer context can't be told for sure ([`resolve_scope`]).
//! - The release's `.msi` or `-portable.zip` is downloaded into the temp folder, never the install folder,
//!   and checked against the release's `SHA256SUMS.txt`. An unverified file is never installed.
//! - At the app's exit a helper (Windows PowerShell, [`helper_script`]) waits for the app to end, runs
//!   `msiexec` in the copy's own context or copies the portable files over the install folder (keeping its
//!   `data` folder), writes what happened to a result file, and opens the app again. The next start reads
//!   the result ([`take_last_update`]) and says how it went. A helper that was stopped before it wrote one
//!   leaves the note of its start ([`note_started`]), and the next start says that instead.
//!
//! Everything but the registry reads and the spawn is plain Rust that the Linux tests cover.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use craft::update::msi_context::{MsiScope, ProbeError};
use craft::update::{Asset, Release};

/// The end of the installer's file name (`<stem>-<version>-windows-x64.msi`).
pub(crate) const MSI_SUFFIX: &str = "-windows-x64.msi";
/// The end of the portable copy's file name (`<stem>-<version>-windows-x64-portable.zip`).
pub(crate) const PORTABLE_SUFFIX: &str = "-windows-x64-portable.zip";
/// The marker beside the exe of a portable copy (`filmcraft_engine::autosave::PORTABLE_MARKER`).
const PORTABLE_MARKER: &str = filmcraft_engine::autosave::PORTABLE_MARKER;
/// The portable copy's own data folder, beside its exe: the update never touches it.
const DATA_FOLDER: &str = "data";
/// What craft-update's download says when the file fails its checksum twice (it deletes the file).
const CRAFT_MISMATCH: &str = "the download doesn't match its published checksum, so it wasn't installed";

/// The largest `SHA256SUMS.txt` read.
const MAX_SUMS: usize = 1 << 20;
/// How long the helper waits for the app to end before it gives up, in seconds.
const EXIT_WAIT_SECONDS: u32 = 300;
/// NTMapp: how long after its start a helper can still be at work, in seconds. Later, its process id may be
/// another program's.
const HELPER_SECONDS: i64 = 60 * 60;
/// NTMapp: the folder beside a portable copy's exe for the old files that a running program kept busy during
/// an update, until a later start removes them ([`remove_replaced`]).
const REPLACED_FOLDER: &str = "replaced-by-update";
/// NTMapp: how long after the installer's end the first window opens ([`settle_time`]).
const SETTLE: Duration = Duration::from_secs(5);

/// How a copy was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// From the `.msi`.
    Msi,
    /// From the portable `.zip`.
    Portable,
}

impl Kind {
    fn suffix(self) -> &'static str {
        match self {
            Kind::Msi => MSI_SUFFIX,
            Kind::Portable => PORTABLE_SUFFIX,
        }
    }

    /// The kind as the helper's files name it.
    fn name(self) -> &'static str {
        match self {
            Kind::Msi => "msi",
            Kind::Portable => "portable",
        }
    }
}

/// How the copy whose exe is `exe` was installed: portable when `portable.txt` is beside it, else an MSI
/// copy. `None` when the exe is not the shipped one (`exe_name`, the brand's `<stem>.exe`): a cargo build
/// runs `filmcraft.exe`, which no release replaces.
pub(crate) fn kind_of(exe: &Path, exe_name: &str) -> Option<Kind> {
    let name = exe.file_name()?.to_str()?;
    if !name.eq_ignore_ascii_case(exe_name) {
        return None;
    }
    let dir = exe.parent()?;
    Some(if dir.join(PORTABLE_MARKER).is_file() { Kind::Portable } else { Kind::Msi })
}

/// The release's package for a `kind` copy: the one asset named `<stem>-…<suffix>`. `None` when the
/// release has none, or more than one.
pub(crate) fn pick_asset<'a>(release: &'a Release, kind: Kind, stem: &str) -> Option<&'a Asset> {
    let prefix = format!("{stem}-");
    let mut found = release.assets.iter().filter(|a| a.name.starts_with(&prefix) && a.name.ends_with(kind.suffix()));
    let asset = found.next()?;
    found.next().is_none().then_some(asset)
}

/// The release's `SHA256SUMS.txt`, once `asset`'s link and its own are exactly the download links of
/// `repo`'s release `release.tag` for their names. Any other link (another repository, another release,
/// another host, an extra path) refuses the update.
pub(crate) fn checked_links<'a>(repo: &str, release: &'a Release, asset: &Asset) -> Result<&'a Asset, String> {
    let sums = release.sums_asset().ok_or_else(|| not_listed(&asset.name))?;
    for a in [asset, sums] {
        let expected = craft::update::release::expected_download_url(repo, &release.tag, &a.name);
        if !expected.is_some_and(|expected| craft::update::release::same_download_url(&a.url, &expected)) {
            return Err(tlf!("The download link of {file} is not this app's release download, so it was not used.", file = a.name));
        }
    }
    Ok(sums)
}

/// The checksum `SHA256SUMS.txt` (`sums`) lists for `name`. A missing line refuses the file.
pub(crate) fn expected_sha(sums: &str, name: &str) -> Result<String, String> {
    craft::update::release::parse_sha256sums(sums).into_iter().find(|(_, listed)| listed == name).map(|(sha, _)| sha).ok_or_else(|| not_listed(name))
}

/// The refusal of a `file` that `SHA256SUMS.txt` doesn't list (or that has no list at all).
fn not_listed(file: &str) -> String {
    tlf!("SHA256SUMS.txt does not list {file}, so it was not installed.", file)
}

/// The refusal of a `file` that doesn't match its published checksum; it was deleted.
fn mismatch(file: &str) -> String {
    tlf!("{file} does not match its published checksum, so it was deleted and not installed.", file)
}

/// A download error (`why`) other than the checks above, as the failure dialog says it.
pub(crate) fn download_failed(why: &str) -> String {
    tlf!("The download failed: {why}", why)
}

/// Checks the downloaded `file` against `sha`. A file that doesn't match is deleted.
pub(crate) fn verify_file(file: &Path, sha: &str) -> Result<(), String> {
    let actual = craft::update::http::sha256_file(file).map_err(|why| download_failed(&why))?;
    if actual.eq_ignore_ascii_case(sha) {
        return Ok(());
    }
    let _ = std::fs::remove_file(file);
    Err(mismatch(&file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
}

/// The Windows Installer context of the MSI copy at `exe`, or why it can't be told. `app_paths` holds each
/// `App Paths` entry of the exe's name with the context of its hive (the package writes it under `HKMU`,
/// the hive of its own context); `products` holds each uninstall record of the product with the context
/// of its hive. The copy must be named by entries of one context only, the product registered once, and
/// Windows Installer (`probe`, else the records when it can't run) must give that same context. Anything
/// else is never guessed: the update falls back to the browser.
pub(crate) fn resolve_scope(
    exe: &Path,
    app_paths: &[(MsiScope, PathBuf)],
    products: &[(MsiScope, String)],
    probe: impl FnOnce(&str) -> Result<MsiScope, ProbeError>,
) -> Result<MsiScope, String> {
    let mut hives = app_paths.iter().filter(|(_, target)| same_windows_path(target, exe)).map(|(scope, _)| *scope);
    let hive = hives.next().ok_or("Windows doesn't list this copy as installed")?;
    if hives.any(|other| other != hive) {
        return Err("this copy is registered both for this account and for everyone".into());
    }
    let mut codes: Vec<&str> = products.iter().map(|(_, code)| code.as_str()).filter(|code| craft::update::msi_context::valid_product_code(code)).collect();
    codes.sort_unstable_by_key(|code| code.to_ascii_uppercase());
    codes.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    let [code] = codes[..] else { return Err("Windows lists this app's installation more than once or not at all".into()) };
    let records = |code: &str| craft::update::msi_context::single_scope(products.iter().filter(|(_, c)| c.eq_ignore_ascii_case(code)).map(|(scope, _)| *scope));
    let scope = craft::update::msi_context::update_scope(true, Some(code), probe, records)?.ok_or("Windows couldn't confirm who this app is installed for")?;
    if scope != hive {
        return Err("Windows lists this app for a different account setting than this copy".into());
    }
    Ok(scope)
}

/// Whether two Windows paths name the same file: without regard to case or to the `\\?\` prefix, and
/// with `/` read as `\`.
fn same_windows_path(a: &Path, b: &Path) -> bool {
    plain_windows_path(a) == plain_windows_path(b)
}

/// Whether `path` is `dir` or inside it, read as Windows paths.
fn inside_windows_path(path: &Path, dir: &Path) -> bool {
    let (path, dir) = (plain_windows_path(path), plain_windows_path(dir));
    let dir = dir.trim_end_matches('\\');
    path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('\\'))
}

/// `p` as Windows compares it: backslashes, no quotes or `\\?\` prefix, any case.
fn plain_windows_path(p: &Path) -> String {
    let text = p.to_string_lossy().replace('/', "\\");
    let text = text.trim().trim_matches('"');
    text.strip_prefix(r"\\?\").unwrap_or(text).to_lowercase()
}

/// What the helper does once the app has ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HelperJob {
    /// The app's process, which the helper waits for.
    pub pid: u32,
    pub kind: Kind,
    /// The verified download: the `.msi` or the `.zip`.
    pub package: PathBuf,
    /// The folder the exe is in: a portable copy's files are copied over it.
    pub install_dir: PathBuf,
    /// The exe to open again afterwards.
    pub exe: PathBuf,
    /// The MSI copy's Windows Installer context; `None` for a portable copy.
    pub scope: Option<MsiScope>,
    /// The helper's own folder, in the temp folder: the result file, the logs and the unpacked files.
    pub work: PathBuf,
    /// The version being installed.
    pub version: String,
}

impl HelperJob {
    /// Where the helper writes what happened ([`read_result`]).
    pub fn result_file(&self) -> PathBuf {
        result_file(&self.work)
    }

    /// The log the user is pointed to when it fails: msiexec's own verbose log, or the helper's.
    pub fn log_file(&self) -> PathBuf {
        match self.kind {
            Kind::Msi => self.work.join("msiexec.log"),
            Kind::Portable => self.work.join("update.log"),
        }
    }
}

/// The helper's result file in `work`.
pub(crate) fn result_file(work: &Path) -> PathBuf {
    work.join("result.json")
}

/// NTMapp: the note in `work` that a helper was started ([`note_started`]).
fn started_file(work: &Path) -> PathBuf {
    work.join("started.json")
}

/// `path` as a single-quoted PowerShell literal: a `'` inside is written twice, and nothing else is
/// special there. A path that isn't valid Unicode is refused.
fn ps_literal(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("a folder name in the update's paths can't be written")?;
    Ok(ps_quote(text))
}

fn ps_quote(text: &str) -> String {
    // PowerShell treats ASCII `'` and typographic single quotes (U+2018..=U+201B) as string
    // delimiters; doubling each keeps any path literal intact.
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for ch in text.chars() {
        out.push(ch);
        if matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// The `msiexec` command line after the program: install `msi` with basic progress and no restart, in
/// `scope`'s context, with a verbose log at `log`. Windows paths never hold `"`, so quoting them in `"`
/// is enough for msiexec's own parser.
pub(crate) fn msiexec_arguments(msi: &Path, scope: MsiScope, log: &Path) -> String {
    let mut args = vec![format!("/i \"{}\"", msi.display()), "/passive".to_owned(), "/norestart".to_owned()];
    args.extend(craft::update::msi_context::scope_arguments(scope).iter().map(|a| (*a).to_owned()));
    args.push(format!("/l*v \"{}\"", log.display()));
    args.join(" ")
}

/// The helper as a Windows PowerShell 5.1 script. It waits for the app's process to end (up to
/// [`EXIT_WAIT_SECONDS`]), installs, writes the result file (one JSON object: `kind`, `ok` or `code`,
/// `version`, `log`, `error`) and opens the exe again, whatever happened. Every path is a PowerShell
/// literal, so spaces, apostrophes and Vietnamese letters stay as they are.
///
/// NTMapp: a company policy can forbid .NET calls in scripts. Everything that can fail is inside a `try`, and
/// the way of an MSI copy is cmdlets only, so the app is opened again there too. When the exe is gone at the
/// end, no start of the app can say so: the helper does, in a message box.
pub(crate) fn helper_script(job: &HelperJob, exe_name: &str) -> Result<String, String> {
    let result = ps_literal(&job.result_file())?;
    let log = ps_literal(&job.log_file())?;
    let helper_log = ps_literal(&job.work.join("update.log"))?;
    let install_dir = ps_literal(&job.install_dir)?;
    let exe = ps_literal(&job.exe)?;
    let version = ps_quote(&job.version);
    let kind = job.kind.name();
    let app = ntm_brand::editor::PRODUCT;
    let mut s = String::new();
    s.push_str(&format!(
        "$ErrorActionPreference = 'Stop'\n\
         $result = {result}\n\
         $log = {log}\n\
         $helperLog = {helper_log}\n\
         $version = {version}\n\
         $reason = ''\n\
         function Say([string] $text) {{ try {{ Add-Content -LiteralPath $helperLog -Value ((Get-Date).ToString('s') + ' ' + $text) -Encoding UTF8 }} catch {{ }} }}\n\
         function Write-Result($fields) {{ $fields['kind'] = '{kind}'; $fields['version'] = $version; if (-not $fields.ContainsKey('log')) {{ $fields['log'] = $log }}; try {{ Set-Content -LiteralPath $result -Value (ConvertTo-Json -InputObject $fields -Compress) -Encoding UTF8 }} catch {{ Say ('could not write the result: ' + $_.Exception.Message) }} }}\n\
         try {{\n\
         \x20 Say 'waiting for the app to close'\n\
         \x20 $app = Get-Process -Id {pid} -ErrorAction SilentlyContinue\n\
         \x20 if ($app) {{ Wait-Process -InputObject $app -Timeout {EXIT_WAIT_SECONDS} -ErrorAction SilentlyContinue }}\n\
         \x20 if ($app -and -not $app.HasExited) {{ Say 'the app did not close'; Write-Result @{{ ok = $false; closed = $false }}; exit 1 }}\n",
        pid = job.pid,
    ));
    match job.kind {
        Kind::Msi => {
            let scope = job.scope.ok_or("the MSI copy's context is unknown")?;
            let args = ps_quote(&msiexec_arguments(&job.package, scope, &job.log_file()));
            let stopped = ps_quote(tl!("The installer stopped with code {code}."));
            s.push_str(&format!(
                "  Say 'running msiexec'\n\
                 \x20 $msiexec = Join-Path $env:SystemRoot 'System32\\msiexec.exe'\n\
                 \x20 $process = Start-Process -FilePath $msiexec -ArgumentList {args} -Wait -PassThru\n\
                 \x20 $code = $process.ExitCode\n\
                 \x20 Say ('msiexec ended with ' + $code)\n\
                 \x20 if (@(0, 1641, 3010) -notcontains $code) {{ $reason = {stopped}.Replace('{{code}}', [string]$code) }}\n\
                 \x20 Write-Result @{{ code = $code }}\n",
            ));
        }
        Kind::Portable => {
            let package = ps_literal(&job.package)?;
            let staging = ps_literal(&job.work.join("staging"))?;
            let backup = ps_literal(&job.work.join("backup"))?;
            let exe_file = ps_quote(exe_name);
            let data = ps_quote(DATA_FOLDER);
            let replaced = ps_quote(REPLACED_FOLDER);
            let still_running = ps_quote(&tlf!(
                "Still running from the same folder: {programs}. Close every {app} window, quit the AI app that is connected to {app}, and install the update again.",
                programs = "{programs}",
                app
            ));
            s.push_str(&format!(
                "  $staging = {staging}\n\
                 \x20 $backup = {backup}\n\
                 \x20 $dest = {install_dir}\n\
                 \x20 foreach ($dir in @($staging, $backup)) {{ if (Test-Path -LiteralPath $dir) {{ Remove-Item -LiteralPath $dir -Recurse -Force }} }}\n\
                 \x20 Say 'unpacking the portable copy'\n\
                 \x20 Expand-Archive -LiteralPath {package} -DestinationPath $staging -Force\n\
                 \x20 $src = $staging\n\
                 \x20 if (-not (Test-Path -LiteralPath (Join-Path $src {exe_file}))) {{\n\
                 \x20   $dirs = @(Get-ChildItem -LiteralPath $src -Directory)\n\
                 \x20   if ($dirs.Count -eq 1 -and (Test-Path -LiteralPath (Join-Path $dirs[0].FullName {exe_file}))) {{ $src = $dirs[0].FullName }} else {{ throw 'the archive does not hold the app' }}\n\
                 \x20 }}\n\
                 \x20 $src = (Get-Item -LiteralPath $src).FullName\n\
                 \x20 $files = @(Get-ChildItem -LiteralPath $src -Recurse -File -Force | ForEach-Object {{ $_.FullName.Substring($src.Length).TrimStart('\\') }} | Where-Object {{ $_ -ine {data} -and -not $_.StartsWith({data} + '\\', [StringComparison]::OrdinalIgnoreCase) }})\n\
                 \x20 Say ('copying ' + $files.Count + ' files')\n\
                 \x20 $saved = @()\n\
                 \x20 foreach ($rel in $files) {{\n\
                 \x20   $target = Join-Path $dest $rel\n\
                 \x20   if (Test-Path -LiteralPath $target) {{ $keep = Join-Path $backup $rel; New-Item -ItemType Directory -Force -Path (Split-Path -Parent $keep) | Out-Null; Copy-Item -LiteralPath $target -Destination $keep -Force; $saved += $rel }}\n\
                 \x20 }}\n\
                 \x20 $replaced = Join-Path $dest {replaced}\n\
                 \x20 $moved = @{{}}\n\
                 \x20 function Move-Aside([string] $rel) {{\n\
                 \x20   $target = Join-Path $dest $rel\n\
                 \x20   $old = Join-Path $replaced ((Get-Date).ToString('yyyyMMddHHmmss') + '-' + $moved.Count + '-' + (Split-Path -Leaf $rel))\n\
                 \x20   $new = $old + '.new'\n\
                 \x20   New-Item -ItemType Directory -Force -Path $replaced | Out-Null\n\
                 \x20   Copy-Item -LiteralPath (Join-Path $src $rel) -Destination $new -Force\n\
                 \x20   try {{ [IO.File]::Move($target, $old) }} catch {{ $why = $_; Remove-Item -LiteralPath $new -Force -ErrorAction SilentlyContinue; throw $why }}\n\
                 \x20   try {{ [IO.File]::Move($new, $target) }} catch {{ $why = $_; [IO.File]::Move($old, $target); throw $why }}\n\
                 \x20   $moved[$rel] = $old\n\
                 \x20   Say ($rel + ' was in use, so the old one is now ' + $old)\n\
                 \x20 }}\n\
                 \x20 try {{\n\
                 \x20   foreach ($rel in $files) {{\n\
                 \x20     $target = Join-Path $dest $rel\n\
                 \x20     New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null\n\
                 \x20     for ($try = 1; ; $try++) {{\n\
                 \x20       try {{ Copy-Item -LiteralPath (Join-Path $src $rel) -Destination $target -Force; break }} catch {{ $failure = $_ }}\n\
                 \x20       try {{ Move-Aside $rel; break }} catch {{ Say ('could not move ' + $rel + ' aside: ' + $_.Exception.Message) }}\n\
                 \x20       if ($try -ge 10) {{ throw $failure }}\n\
                 \x20       Start-Sleep -Milliseconds 500\n\
                 \x20     }}\n\
                 \x20   }}\n\
                 \x20 }} catch {{\n\
                 \x20   $failure = $_\n\
                 \x20   Say ('copy failed, putting the old files back: ' + $failure.Exception.Message)\n\
                 \x20   foreach ($rel in $saved) {{\n\
                 \x20     $target = Join-Path $dest $rel\n\
                 \x20     try {{\n\
                 \x20       if ($moved.ContainsKey($rel)) {{ if (Test-Path -LiteralPath $target) {{ Remove-Item -LiteralPath $target -Force }}; [IO.File]::Move($moved[$rel], $target) }}\n\
                 \x20       else {{ Copy-Item -LiteralPath (Join-Path $backup $rel) -Destination $target -Force }}\n\
                 \x20     }} catch {{ Say ('could not restore ' + $rel) }}\n\
                 \x20   }}\n\
                 \x20   $names = @()\n\
                 \x20   try {{ $names = @(Get-Process | ForEach-Object {{ try {{ $_.Path }} catch {{ }} }} | Where-Object {{ $_ -and $_.StartsWith($dest.TrimEnd('\\') + '\\', [StringComparison]::OrdinalIgnoreCase) }} | ForEach-Object {{ Split-Path -Leaf $_ }} | Sort-Object -Unique) }} catch {{ }}\n\
                 \x20   if ($names.Count -gt 0) {{ throw ($failure.Exception.Message + ' ' + {still_running}.Replace('{{programs}}', ($names -join ', '))) }}\n\
                 \x20   throw $failure\n\
                 \x20 }}\n\
                 \x20 Say 'copied'\n\
                 \x20 Write-Result @{{ ok = $true }}\n",
            ));
        }
    }
    // NTMapp: `Start-Process` reads a `[` in its working folder as a wildcard, so the folder goes in escaped.
    let gone = ps_quote(&tlf!("{app} can't be opened after the update: {exe} is missing.", app, exe = job.exe.display()));
    let failed = ps_quote(tl!("The update could not be installed: {reason}"));
    let again = ps_quote(&tlf!("To get it back, open {file}.", file = job.package.display()));
    let logged = ps_quote(tl!("The log is at {log}"));
    let title = ps_quote(app);
    s.push_str(&format!(
        "}} catch {{\n\
         \x20 $reason = $_.Exception.Message\n\
         \x20 $log = $helperLog\n\
         \x20 Say ('failed: ' + $reason)\n\
         \x20 Write-Result @{{ ok = $false; error = $reason }}\n\
         }}\n\
         if (Test-Path -LiteralPath {exe}) {{\n\
         \x20 Say 'opening the app again'\n\
         \x20 try {{ Start-Process -FilePath {exe} -WorkingDirectory ([Management.Automation.WildcardPattern]::Escape({install_dir})) }} catch {{ Start-Process -FilePath {exe} }}\n\
         }} else {{\n\
         \x20 Say 'the app is gone'\n\
         \x20 $text = @({gone})\n\
         \x20 if ($reason) {{ $text += {failed}.Replace('{{reason}}', $reason) }}\n\
         \x20 $text += @({again}, {logged}.Replace('{{log}}', $log))\n\
         \x20 try {{ Add-Type -AssemblyName System.Windows.Forms; [void][Windows.Forms.MessageBox]::Show(($text -join \"`r`n`r`n\"), {title}, 'OK', 'Warning', 'Button1', 'DefaultDesktopOnly') }} catch {{ Say ('could not say so: ' + $_.Exception.Message) }}\n\
         }}\n",
    ));
    Ok(s)
}

/// `script` as PowerShell's `-EncodedCommand` takes it: base64 of its UTF-16LE text. Nothing in it is
/// read by a command line parser, so no quoting can go wrong.
pub(crate) fn encoded_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64(&bytes)
}

/// The helper's arguments after `powershell.exe`.
pub(crate) fn powershell_arguments(script: &str) -> Vec<String> {
    ["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-EncodedCommand"]
        .into_iter()
        .map(str::to_owned)
        .chain([encoded_command(script)])
        .collect()
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk.first().copied().unwrap_or(0), chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// What the last update came to, from the helper's result file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The release is in place and this copy runs it; `restart` when Windows still has to restart to finish
    /// (msiexec's 3010 or 1641).
    Updated { version: String, restart: bool },
    /// msiexec failed with `code`; its log is at `log`.
    InstallerFailed { code: i64, log: String },
    /// The helper failed (`error`: the portable files couldn't be copied, or msiexec didn't start); its log
    /// is at `log`.
    Failed { error: String, log: String },
    /// The app didn't end in time, so nothing was installed.
    NotClosed,
    /// The installer said it worked, but this copy still runs `running`.
    StillOld { version: String, running: String, log: String },
    /// NTMapp: the helper started but was ended before it wrote a result, and `version` isn't installed.
    Stopped { version: String },
}

#[derive(serde::Deserialize)]
struct ResultFile {
    kind: String,
    #[serde(default)]
    ok: Option<bool>,
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    closed: Option<bool>,
    #[serde(default)]
    version: String,
    #[serde(default)]
    log: String,
    #[serde(default)]
    error: String,
}

/// What the result file `text` says, for a start running `running`. `None` for a file that isn't one.
pub(crate) fn read_result(text: &str, running: &str) -> Option<Outcome> {
    let file: ResultFile = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    if file.closed == Some(false) {
        return Some(Outcome::NotClosed);
    }
    let restart = match (file.kind.as_str(), file.code, file.ok) {
        ("msi", Some(0), _) => false,
        ("msi", Some(1641 | 3010), _) => true,
        ("msi", Some(code), _) => return Some(Outcome::InstallerFailed { code, log: file.log }),
        ("portable", _, Some(true)) => false,
        ("portable" | "msi", _, _) => {
            let error = if file.error.is_empty() { "unknown error".to_owned() } else { file.error };
            return Some(Outcome::Failed { error, log: file.log });
        }
        _ => return None,
    };
    let same = craft::update::parse_version(&file.version).zip(craft::update::parse_version(running)).is_some_and(|(a, b)| a == b);
    // A restart Windows still owes may leave the old files in place until it happens.
    if same || restart {
        Some(Outcome::Updated { version: file.version, restart })
    } else {
        Some(Outcome::StillOld { version: file.version, running: running.to_owned(), log: file.log })
    }
}

/// NTMapp: how much longer the first window waits, `age` after the helper wrote `result`. An installer has only
/// just put the new Start menu shortcut in place, and a window that opens before Windows has read it keeps a
/// blank icon on the taskbar until the app is closed. A portable copy has no shortcut, and a failed install
/// brought no new one.
fn settle_time(result: &str, age: Duration) -> Duration {
    let last = serde_json::from_str::<ResultFile>(result.trim_start_matches('\u{feff}'));
    if last.is_ok_and(|last| last.kind == "msi" && matches!(last.code, Some(0 | 1641 | 3010))) { SETTLE.saturating_sub(age) } else { Duration::ZERO }
}

/// NTMapp: sleeps for the [`settle_time`] of the update installed just now, if there was one. For the program's
/// start, right before its window: it blocks. The helper of the version before this one may have started it, so
/// the wait is here and not in the helper.
pub fn wait_for_the_new_shortcut() {
    if !cfg!(windows) {
        return;
    }
    let path = result_file(&work_dir());
    let Ok(written) = std::fs::metadata(&path).and_then(|file| file.modified()) else { return };
    // A time still to come (the clock was set back) says nothing.
    let (Ok(age), Ok(result)) = (SystemTime::now().duration_since(written), std::fs::read_to_string(&path)) else { return };
    let wait = settle_time(&result, age);
    if !wait.is_zero() {
        log::info!("an update was installed just now: the window opens in {} ms", wait.as_millis());
        std::thread::sleep(wait);
    }
}

/// NTMapp: the note a started helper leaves until its result is there: security software may stop it at once,
/// and it can't say so itself.
#[derive(serde::Serialize, serde::Deserialize)]
struct Started {
    kind: String,
    version: String,
    /// The helper's process, and when it started (Unix seconds).
    #[serde(default)]
    helper: u32,
    #[serde(default)]
    at: i64,
}

/// NTMapp: notes in `job`'s folder that its helper runs as the process `helper` since `now`.
fn note_started(job: &HelperJob, helper: u32, now: i64) {
    let note = Started { kind: job.kind.name().into(), version: job.version.clone(), helper, at: now };
    if let Ok(text) = serde_json::to_string(&note)
        && let Err(e) = std::fs::write(started_file(&job.work), text)
    {
        log::warn!("the start of the update helper couldn't be noted: {e}");
    }
}

/// NTMapp: whether the last helper is still at work in `work` at `now`: it wrote no result yet, and its process
/// is there (`runs`). It may only just have started: someone opened the app without waiting for it.
pub(crate) fn helper_works(work: &Path, now: i64, runs: impl FnOnce(u32) -> bool) -> bool {
    let started = || serde_json::from_str::<Started>(&std::fs::read_to_string(started_file(work)).ok()?).ok();
    !result_file(work).exists() && started().is_some_and(|s| (0..HELPER_SECONDS).contains(&now.saturating_sub(s.at)) && runs(s.helper))
}

/// NTMapp: whether the process `pid` runs.
#[cfg(windows)]
pub(crate) fn process_runs(pid: u32) -> bool {
    !craft::update::process::wait_for_exit(pid, std::time::Duration::ZERO)
}

/// Off Windows no helper is ever started.
#[cfg(not(windows))]
pub(crate) fn process_runs(_pid: u32) -> bool {
    false
}

/// NTMapp: what the last update left in `work` came to, for a start running `running`, and the browser's link
/// to its package: the helper's result, or [`Outcome::Stopped`] when only the note of its start is there. Both
/// are read once. `None` when there is nothing to tell.
pub(crate) fn take_last_update(work: &Path, running: &str) -> Option<(Outcome, String)> {
    let take = |file: PathBuf| {
        let text = std::fs::read_to_string(&file).ok()?;
        let _ = std::fs::remove_file(&file);
        Some(text)
    };
    let (started, result) = (take(started_file(work)), take(result_file(work)));
    let text = result.as_ref().or(started.as_ref())?.trim_start_matches('\u{feff}');
    let last: Option<Started> = serde_json::from_str(text).ok();
    let outcome = match (&last, &result) {
        (Some(_), Some(_)) => read_result(text, running),
        (Some(last), None) => {
            let versions = craft::update::parse_version(&last.version).zip(craft::update::parse_version(running));
            if !versions.is_some_and(|(new, now)| craft::update::is_newer(&new, &now)) {
                // The version is in place, by the helper or by hand: nothing is left to look at.
                let _ = std::fs::remove_dir_all(work);
                return None;
            }
            Some(Outcome::Stopped { version: last.version.clone() })
        }
        (None, _) => None,
    };
    if outcome.is_none() {
        log::warn!("the last update left a result this version can't read");
    }
    outcome.zip(last.map(|last| package_link(&last.kind, &last.version)))
}

/// NTMapp: the browser's link to the package of `version` for a `kind` copy ([`Kind::name`]), built from this
/// app's own release names, or to the releases when none can be built.
fn package_link(kind: &str, version: &str) -> String {
    let suffix = if kind == Kind::Portable.name() { PORTABLE_SUFFIX } else { MSI_SUFFIX };
    let repo = crate::UPDATE_APP.repo;
    let (tag, name) = (format!("{}v{version}", crate::release_feed::TAG_PREFIX), format!("{}-{version}{suffix}", ntm_brand::editor::EXE));
    craft::update::parse_version(version)
        .and_then(|_| craft::update::release::expected_download_url(repo, &tag, &name))
        .unwrap_or_else(|| format!("https://github.com/{repo}/releases"))
}

/// NTMapp: removes the old files an update moved aside in the portable copy's folder `dir`, because a program
/// was running from them. One that still runs stays until a later start.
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

/// The folder the download, the logs and the result file go in: in the temp folder, apart from the
/// install folder.
pub(crate) fn work_dir() -> PathBuf {
    filmcraft_engine::temp_dir().join(format!("{}-update", ntm_brand::editor::EXE))
}

/// A copy that can install a release itself, as it was found at the first prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Installable {
    pub kind: Kind,
    pub exe: PathBuf,
    pub scope: Option<MsiScope>,
}

/// Whether this running copy can install a release itself, and how. `None` off Windows, for a copy that
/// isn't a shipped one, and for an MSI copy whose context can't be told: those keep the browser link.
pub(crate) fn this_copy() -> Option<Installable> {
    if !cfg!(windows) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let kind = kind_of(&exe, &format!("{}.exe", ntm_brand::editor::EXE))?;
    let scope = match kind {
        Kind::Portable => None,
        Kind::Msi => match msi_scope(&exe) {
            Ok(scope) => Some(scope),
            Err(reason) => {
                log::info!("the update downloads in the browser: {reason}");
                return None;
            }
        },
    };
    Some(Installable { kind, exe, scope })
}

#[cfg(windows)]
fn msi_scope(exe: &Path) -> Result<MsiScope, String> {
    let (app_paths, products) = windows::registrations();
    resolve_scope(exe, &app_paths, &products, craft::update::msi_context::probe)
}

/// Off Windows nothing is registered with the Windows Installer, so no context is ever found.
#[cfg(not(windows))]
fn msi_scope(exe: &Path) -> Result<MsiScope, String> {
    resolve_scope(exe, &[], &[], |_| Err(ProbeError::Unknown))
}

/// Writes a failed result for `job` when its helper couldn't even start, so the next start says so.
pub(crate) fn record_failure(job: &HelperJob, error: &str) {
    let text = serde_json::json!({ "kind": job.kind.name(), "ok": false, "error": error, "version": job.version, "log": "" }).to_string();
    let _ = std::fs::create_dir_all(&job.work);
    let _ = std::fs::write(job.result_file(), text);
}

/// Starts the helper for `job`. It runs on after the app has ended. The error says why, as the next start
/// tells it.
pub(crate) fn start_helper(job: &HelperJob) -> Result<(), String> {
    let not_started = |why: String| tlf!("The installer could not be started: {why}", why);
    let script = helper_script(job, &format!("{}.exe", ntm_brand::editor::EXE)).map_err(not_started)?;
    for last in [job.result_file(), started_file(&job.work)] {
        let _ = std::fs::remove_file(last);
    }
    let helper = spawn_powershell(&powershell_arguments(&script)).map_err(not_started)?;
    note_started(job, helper, craft::update::now());
    Ok(())
}

/// Windows PowerShell with `args`.
///
/// NTMapp: it works in the Windows folder, never in the one it would inherit: Explorer opens the app in the
/// folder of the file that was double-clicked, and `Start-Process` fails when that folder's name has a `[`.
#[cfg(any(windows, test))]
fn powershell(args: &[String]) -> std::process::Command {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut cmd = craft::update::process::command(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    cmd.args(args).current_dir(root);
    cmd
}

/// Starts Windows PowerShell with `args`, with no window, without waiting for it; its process id.
#[cfg(windows)]
fn spawn_powershell(args: &[String]) -> Result<u32, String> {
    use std::process::Stdio;
    let mut cmd = powershell(args);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map(|helper| helper.id()).map_err(|e| format!("couldn't start it ({e})"))
}

#[cfg(not(windows))]
fn spawn_powershell(_args: &[String]) -> Result<u32, String> {
    Err("the update helper runs on Windows only".into())
}

/// What Download and Install fetches for this copy: the package, the checksum list it is checked
/// against, and what the helper needs afterwards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub asset: Asset,
    pub sums: Asset,
    pub version: String,
    pub copy: Installable,
}

/// Why a release can't be installed from the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The release has no package this copy can install: the browser link is kept, as before.
    NoPackage(String),
    /// The package or its checksum list can't be trusted: the failure dialog says why.
    Refused(String),
}

/// The plan for installing `release` in `copy`: its package for the copy's kind, with both links checked
/// against this app's repository.
pub(crate) fn plan(release: &Release, copy: &Installable) -> Result<Plan, Refusal> {
    let stem = ntm_brand::editor::EXE;
    let no_package = |file: &str| Refusal::NoPackage(tlf!("The release has no {file} for this copy.", file));
    let expected = format!("{stem}-{}{}", release.version_label(), copy.kind.suffix());
    let asset = pick_asset(release, copy.kind, stem).ok_or_else(|| no_package(&expected))?;
    // A package of unknown size can't be checked while it downloads.
    if asset.size == 0 {
        return Err(no_package(&asset.name));
    }
    let sums = checked_links(crate::UPDATE_APP.repo, release, asset).map_err(Refusal::Refused)?;
    Ok(Plan { asset: asset.clone(), sums: sums.clone(), version: release.version_label(), copy: copy.clone() })
}

/// How far a download is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Progress {
    pub done: u64,
    pub total: u64,
    /// The connection dropped and the download waits to try again.
    pub reconnecting: bool,
}

/// Downloads `plan`'s package into `work` and checks it against the release's `SHA256SUMS.txt`; the
/// verified file's path. `stop` cancels it; `progress` hears how far it is. A file that doesn't match its
/// checksum is deleted and never returned.
pub(crate) fn download(plan: &Plan, work: &Path, stop: &craft::update::Stop, progress: &mut dyn FnMut(Progress)) -> Result<PathBuf, String> {
    // Pausing and cancelling pass through as they are: the dialog tells them apart.
    let failed = |why: String| match why.as_str() {
        craft::update::protocol::PAUSED | craft::update::protocol::CANCELLED => why,
        CRAFT_MISMATCH => mismatch(&plan.asset.name),
        _ => download_failed(&why),
    };
    let http = craft::update::Http::new(&format!("{}/Update", crate::UPDATE_APP.name)).map_err(failed)?;
    let sums = http.get_bytes(&plan.sums.url, MAX_SUMS).map_err(failed)?.ok_or_else(|| not_listed(&plan.asset.name))?;
    let sha = expected_sha(&String::from_utf8_lossy(&sums), &plan.asset.name)?;
    stop.check()?;
    let dest = work.join(&plan.asset.name);
    http.download(&plan.asset.url, &dest, plan.asset.size, &sha, stop, &mut |t| {
        progress(match t {
            craft::update::http::Transfer::Bytes { done, total } => Progress { done, total, reconnecting: false },
            craft::update::http::Transfer::Reconnecting { done, total } => Progress { done, total, reconnecting: true },
        })
    })
    .map_err(failed)?;
    verify_file(&dest, &sha)?;
    Ok(dest)
}

/// The helper job for a verified `package` of `plan`, for this process. Refused when the copy's folder
/// can't be told, or when `work` is inside it: the install would replace the files it runs from.
pub(crate) fn helper_job(plan: &Plan, package: PathBuf, work: PathBuf) -> Result<HelperJob, String> {
    let install_dir = plan.copy.exe.parent().filter(|dir| !dir.as_os_str().is_empty()).ok_or_else(|| tl!("The app's folder couldn't be found.").to_owned())?;
    if inside_windows_path(&work, install_dir) {
        return Err(tl!("The temporary folder is inside the program folder, so the update was not installed.").to_owned());
    }
    Ok(HelperJob {
        pid: std::process::id(),
        kind: plan.copy.kind,
        package,
        install_dir: install_dir.to_path_buf(),
        exe: plan.copy.exe.clone(),
        scope: plan.copy.scope,
        work,
        version: plan.version.clone(),
    })
}

/// The registry reads.
#[cfg(windows)]
mod windows {
    use std::path::PathBuf;

    use craft::update::msi_context::MsiScope;
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};

    /// Every `App Paths` entry of the shipped exe and every uninstall record of the product (its name and
    /// publisher), each with the context of its hive.
    pub(super) fn registrations() -> (Vec<(MsiScope, PathBuf)>, Vec<(MsiScope, String)>) {
        let exe = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{}.exe", ntm_brand::editor::EXE);
        let uninstall = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        let mut app_paths = Vec::new();
        let mut products = Vec::new();
        let hives = [
            (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, MsiScope::PerMachine),
            (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, MsiScope::PerMachine),
            (HKEY_CURRENT_USER, 0, MsiScope::PerUser),
        ];
        for (hive, flags, scope) in hives {
            let root = RegKey::predef(hive);
            if let Ok(key) = root.open_subkey_with_flags(&exe, KEY_READ | flags)
                && let Ok(value) = key.get_value::<String, _>("")
            {
                app_paths.push((scope, PathBuf::from(value.trim().trim_matches('"'))));
            }
            let Ok(list) = root.open_subkey_with_flags(uninstall, KEY_READ | flags) else { continue };
            for code in list.enum_keys().flatten() {
                let Ok(entry) = list.open_subkey_with_flags(&code, KEY_READ | flags) else { continue };
                let name: String = entry.get_value("DisplayName").unwrap_or_default();
                let publisher: String = entry.get_value("Publisher").unwrap_or_default();
                if name == ntm_brand::editor::PRODUCT && publisher == ntm_brand::COMPANY && !products.contains(&(scope, code.clone())) {
                    products.push((scope, code));
                }
            }
        }
        (app_paths, products)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "hylecuoicung/NTMapp";
    const TAG: &str = "editor-pixel-v0.30.0";

    fn asset(name: &str) -> Asset {
        Asset { name: name.into(), size: 10, url: format!("https://github.com/{REPO}/releases/download/{TAG}/{name}"), sha256: None }
    }

    fn release() -> Release {
        Release {
            tag: TAG.into(),
            version: craft::update::parse_version("0.30.0"),
            assets: vec![
                asset("pixeldigital-editor-0.30.0-windows-x64.msi"),
                asset("pixeldigital-editor-0.30.0-windows-x64-portable.zip"),
                asset("SHA256SUMS.txt"),
            ],
            ..Default::default()
        }
    }

    /// Paths under a Windows profile whose name has a space, Vietnamese letters and an apostrophe.
    fn job(kind: Kind) -> HelperJob {
        let home = r"C:\Users\Quang Huy Trần\AppData\Local\Temp\pixeldigital-editor-update";
        let dir = match kind {
            Kind::Msi => r"C:\Program Files\PixelDigital\Pixel Digital Editor",
            Kind::Portable => r"D:\Công việc\O'Neil's apps\Pixel Digital Editor",
        };
        HelperJob {
            pid: 4242,
            kind,
            package: PathBuf::from(format!(r"{home}\pixeldigital-editor-0.30.0{}", kind.suffix())),
            install_dir: PathBuf::from(dir),
            exe: PathBuf::from(format!(r"{dir}\pixeldigital-editor.exe")),
            scope: (kind == Kind::Msi).then_some(MsiScope::PerUser),
            work: PathBuf::from(home),
            version: "0.30.0".into(),
        }
    }

    /// The text `-EncodedCommand` stands for, as PowerShell reads it.
    fn decoded(encoded: &str) -> String {
        let value = |c: u8| -> u32 {
            match c {
                b'A'..=b'Z' => u32::from(c - b'A'),
                b'a'..=b'z' => u32::from(c - b'a') + 26,
                b'0'..=b'9' => u32::from(c - b'0') + 52,
                b'+' => 62,
                b'/' => 63,
                _ => panic!("not base64: {c}"),
            }
        };
        let mut bytes = Vec::new();
        for chunk in encoded.as_bytes().chunks(4) {
            let pad = chunk.iter().filter(|c| **c == b'=').count();
            let n = chunk.iter().filter(|c| **c != b'=').fold(0u32, |n, c| (n << 6) | value(*c)) << (6 * pad);
            bytes.extend(&n.to_be_bytes()[1..4 - pad]);
        }
        let units: Vec<u16> = bytes.chunks(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn the_package_follows_how_the_copy_was_installed() {
        let r = release();
        assert_eq!(pick_asset(&r, Kind::Msi, "pixeldigital-editor").map(|a| a.name.as_str()), Some("pixeldigital-editor-0.30.0-windows-x64.msi"));
        assert_eq!(pick_asset(&r, Kind::Portable, "pixeldigital-editor").map(|a| a.name.as_str()), Some("pixeldigital-editor-0.30.0-windows-x64-portable.zip"));
        // another brand's stem finds nothing, and two candidates are refused rather than guessed between
        assert!(pick_asset(&r, Kind::Msi, "ntmdigital-editor").is_none());
        let mut two = release();
        two.assets.push(asset("pixeldigital-editor-0.30.0-beta-windows-x64.msi"));
        assert!(pick_asset(&two, Kind::Msi, "pixeldigital-editor").is_none());
    }

    #[test]
    fn a_plan_needs_a_package_and_a_checksum_list_from_this_repository() {
        let copy = Installable { kind: Kind::Msi, exe: PathBuf::from("pixeldigital-editor.exe"), scope: Some(MsiScope::PerUser) };
        let mut r = release();
        let stem = ntm_brand::editor::EXE;
        let repo = crate::UPDATE_APP.repo;
        let link = |name: &str| format!("https://github.com/{repo}/releases/download/{TAG}/{name}");
        r.assets = [format!("{stem}-0.30.0-windows-x64.msi"), "SHA256SUMS.txt".to_owned()]
            .into_iter()
            .map(|name| Asset { url: link(&name), name, size: 10, sha256: None })
            .collect();
        let p = plan(&r, &copy).unwrap();
        assert_eq!(p.asset.name, format!("{stem}-0.30.0-windows-x64.msi"));
        assert_eq!(p.version, "0.30.0");
        // no package for the copy keeps the browser link; a package that can't be trusted is refused
        assert!(matches!(plan(&r, &Installable { kind: Kind::Portable, scope: None, ..copy.clone() }), Err(Refusal::NoPackage(_))), "no portable package");
        let mut foreign = r.clone();
        foreign.assets[1].url = "https://evil.example/SHA256SUMS.txt".into();
        assert!(matches!(plan(&foreign, &copy), Err(Refusal::Refused(_))));
        r.assets[0].size = 0;
        assert!(plan(&r, &copy).is_err(), "a package of unknown size");
    }

    #[test]
    fn the_update_is_never_handed_to_a_helper_working_inside_the_program_folder() {
        let r = release();
        let asset = pick_asset(&r, Kind::Portable, "pixeldigital-editor").unwrap().clone();
        // `/` so the folder is read the same on the host running the test
        let exe = PathBuf::from("C:/Program Files/Pixel Digital Editor/pixeldigital-editor.exe");
        let copy = Installable { kind: Kind::Portable, exe, scope: None };
        let p = Plan { asset, sums: Asset::default(), version: "0.30.0".into(), copy };
        let job = |work: &str| helper_job(&p, PathBuf::from(r"C:\x.zip"), PathBuf::from(work));
        assert!(job(r"C:\Users\Lan\AppData\Local\Temp\pixeldigital-editor-update").is_ok());
        assert!(job(r"C:\Program Files\Pixel Digital Editor Old\update").is_ok(), "a neighbouring folder is apart");
        assert!(job(r"C:\Program Files\Pixel Digital Editor\tmp\pixeldigital-editor-update").is_err());
        assert!(job(r"c:/program files/pixel digital editor/TMP").is_err(), "Windows paths ignore case and slash");
        let nowhere = Plan { copy: Installable { exe: PathBuf::from("pixeldigital-editor.exe"), ..p.copy.clone() }, ..p.clone() };
        assert!(helper_job(&nowhere, PathBuf::from("x.zip"), PathBuf::from("work")).is_err(), "no folder to install into");
    }

    #[test]
    fn the_install_kind_comes_from_the_marker_and_the_exe_name() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pixeldigital-editor.exe");
        assert_eq!(kind_of(&exe, "pixeldigital-editor.exe"), Some(Kind::Msi));
        assert_eq!(kind_of(&exe, "PIXELDIGITAL-EDITOR.EXE"), Some(Kind::Msi), "Windows names ignore case");
        std::fs::write(dir.path().join("portable.txt"), "portable").unwrap();
        assert_eq!(kind_of(&exe, "pixeldigital-editor.exe"), Some(Kind::Portable));
        // a cargo build runs filmcraft.exe: no release replaces it
        assert_eq!(kind_of(&dir.path().join("filmcraft.exe"), "pixeldigital-editor.exe"), None);
    }

    #[test]
    fn only_the_releases_own_download_links_are_accepted() {
        let r = release();
        let msi = pick_asset(&r, Kind::Msi, "pixeldigital-editor").unwrap().clone();
        assert_eq!(checked_links(REPO, &r, &msi).map(|s| s.name.clone()), Ok("SHA256SUMS.txt".into()));
        let foreign = [
            "https://github.com/someone-else/NTMapp/releases/download/editor-pixel-v0.30.0/pixeldigital-editor-0.30.0-windows-x64.msi",
            "https://github.com/hylecuoicung/NTMapp/releases/download/editor-pixel-v0.29.0/pixeldigital-editor-0.30.0-windows-x64.msi",
            "https://example.com/hylecuoicung/NTMapp/releases/download/editor-pixel-v0.30.0/pixeldigital-editor-0.30.0-windows-x64.msi",
            "https://github.com/hylecuoicung/NTMapp/releases/download/editor-pixel-v0.30.0/../x/pixeldigital-editor-0.30.0-windows-x64.msi",
            "http://github.com/hylecuoicung/NTMapp/releases/download/editor-pixel-v0.30.0/pixeldigital-editor-0.30.0-windows-x64.msi",
        ];
        for url in foreign {
            let bad = Asset { url: url.into(), ..msi.clone() };
            assert!(checked_links(REPO, &r, &bad).is_err(), "{url}");
        }
        // the checksum list's link is held to the same rule
        let mut r2 = release();
        if let Some(sums) = r2.assets.iter_mut().find(|a| a.name == "SHA256SUMS.txt") {
            sums.url = "https://evil.example/SHA256SUMS.txt".into();
        }
        assert!(checked_links(REPO, &r2, &msi).is_err());
        // no checksum list at all: nothing to verify against
        let mut r3 = release();
        r3.assets.retain(|a| a.name != "SHA256SUMS.txt");
        assert!(checked_links(REPO, &r3, &msi).is_err());
    }

    #[test]
    fn a_file_that_fails_its_checksum_is_refused_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pixeldigital-editor-0.30.0-windows-x64.msi");
        std::fs::write(&file, b"installer").unwrap();
        let good = craft::update::http::sha256_file(&file).unwrap();
        let sums = format!("{good}  pixeldigital-editor-0.30.0-windows-x64.msi\n{}  other.zip\n", "0".repeat(64));
        assert_eq!(expected_sha(&sums, "pixeldigital-editor-0.30.0-windows-x64.msi"), Ok(good.clone()));
        assert!(expected_sha(&sums, "pixeldigital-editor-0.30.0-windows-x64-portable.zip").is_err(), "a missing line refuses");
        assert_eq!(verify_file(&file, &good), Ok(()));
        assert!(file.exists());
        assert!(verify_file(&file, &"0".repeat(64)).is_err());
        assert!(!file.exists(), "the unverified file is deleted");
    }

    #[test]
    fn the_msi_keeps_the_copys_own_context() {
        let log = Path::new(r"C:\Users\Quang Huy Trần\Temp\msiexec.log");
        let msi = Path::new(r"C:\Users\Quang Huy Trần\Temp\pixeldigital-editor-0.30.0-windows-x64.msi");
        let user = msiexec_arguments(msi, MsiScope::PerUser, log);
        assert_eq!(
            user,
            r#"/i "C:\Users\Quang Huy Trần\Temp\pixeldigital-editor-0.30.0-windows-x64.msi" /passive /norestart ALLUSERS=2 MSIINSTALLPERUSER=1 /l*v "C:\Users\Quang Huy Trần\Temp\msiexec.log""#
        );
        let machine = msiexec_arguments(msi, MsiScope::PerMachine, log);
        assert!(machine.contains(" ALLUSERS=1 ") && !machine.contains("MSIINSTALLPERUSER"), "{machine}");
    }

    #[test]
    fn the_context_is_never_guessed() {
        const CODE: &str = "{12345678-1234-1234-1234-123456789ABC}";
        let exe = Path::new(r"C:\Program Files\PixelDigital\Pixel Digital Editor\pixeldigital-editor.exe");
        let machine = |_: &str| Ok(MsiScope::PerMachine);
        let registered = [(MsiScope::PerMachine, PathBuf::from(r"c:\program files\pixeldigital\pixel digital editor\PIXELDIGITAL-EDITOR.EXE"))];
        let products = [(MsiScope::PerMachine, CODE.to_owned())];
        assert_eq!(resolve_scope(exe, &registered, &products, machine), Ok(MsiScope::PerMachine));
        // the exe named under both hives, or under none
        let both = [registered[0].clone(), (MsiScope::PerUser, exe.to_path_buf())];
        assert!(resolve_scope(exe, &both, &products, machine).is_err());
        assert!(resolve_scope(exe, &[], &products, machine).is_err());
        // two products, or none
        let two = [products[0].clone(), (MsiScope::PerUser, "{87654321-1234-1234-1234-123456789ABC}".to_owned())];
        assert!(resolve_scope(exe, &registered, &two, machine).is_err());
        assert!(resolve_scope(exe, &registered, &[], machine).is_err());
        // Windows Installer gives another context, or no answer
        assert!(resolve_scope(exe, &registered, &products, |_| Ok(MsiScope::PerUser)).is_err());
        assert!(resolve_scope(exe, &registered, &products, |_| Err(ProbeError::Unknown)).is_err());
        // a lookup that can't run falls back to the records, which agree here
        assert_eq!(resolve_scope(exe, &registered, &products, |_| Err(ProbeError::Unavailable("denied".into()))), Ok(MsiScope::PerMachine));
    }

    #[test]
    fn the_helper_keeps_paths_with_spaces_and_vietnamese_letters_whole() {
        for kind in [Kind::Msi, Kind::Portable] {
            let job = job(kind);
            let script = helper_script(&job, "pixeldigital-editor.exe").unwrap();
            // Files in the work folder are joined with this system's separator: `\` where the helper runs.
            let sep = std::path::MAIN_SEPARATOR;
            // every path is one PowerShell literal, an apostrophe written twice
            assert!(
                script.contains(&format!(r"$result = 'C:\Users\Quang Huy Trần\AppData\Local\Temp\pixeldigital-editor-update{sep}result.json'")),
                "{script}"
            );
            assert!(script.contains("-Id 4242 "), "{script}");
            if kind == Kind::Portable {
                assert!(script.contains(r"$dest = 'D:\Công việc\O''Neil''s apps\Pixel Digital Editor'"), "{script}");
                assert!(script.contains(r"Expand-Archive -LiteralPath 'C:\Users\Quang Huy Trần\AppData\Local\Temp\pixeldigital-editor-update\pixeldigital-editor-0.30.0-windows-x64-portable.zip'"));
                assert!(script.contains("'data'"), "the data folder is left alone: {script}");
                assert!(!script.contains("msiexec"));
            } else {
                // the msiexec command line is one literal, its paths in double quotes inside it
                assert!(
                    script.contains(&format!(r#"-ArgumentList '/i "C:\Users\Quang Huy Trần\AppData\Local\Temp\pixeldigital-editor-update\pixeldigital-editor-0.30.0-windows-x64.msi" /passive /norestart ALLUSERS=2 MSIINSTALLPERUSER=1 /l*v "C:\Users\Quang Huy Trần\AppData\Local\Temp\pixeldigital-editor-update{sep}msiexec.log"'"#)),
                    "{script}"
                );
                assert!(!script.contains("Expand-Archive"));
            }
            assert!(script.contains(r"Start-Process -FilePath '"), "the app opens again: {script}");
            // the command line carries the script unchanged, as base64 of UTF-16LE with no quoting to get wrong
            let args = powershell_arguments(&script);
            assert_eq!(&args[..7], ["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-EncodedCommand"]);
            assert!(args[7].bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)));
            assert_eq!(decoded(&args[7]), script);
        }
        assert!(helper_script(&HelperJob { scope: None, ..job(Kind::Msi) }, "pixeldigital-editor.exe").is_err(), "no context, no msiexec");
    }

    /// NTMapp: Explorer opens the app in the folder of the double-clicked file, and `Start-Process` reads a `[` in
    /// its working folder as a wildcard: started there, the helper installed nothing.
    #[test]
    fn a_folder_with_brackets_does_not_stop_the_helper() {
        let cmd = powershell(&[]);
        let folder = cmd.get_current_dir().expect("a folder of its own, not the one the app was opened in");
        assert!(Path::new(cmd.get_program()).starts_with(folder), "the Windows folder: {}", folder.display());

        let dir = r"D:\[KH ABC] TVC Tết\Pixel Digital Editor";
        let job = HelperJob { install_dir: dir.into(), exe: PathBuf::from(format!(r"{dir}\pixeldigital-editor.exe")), ..job(Kind::Portable) };
        let script = helper_script(&job, "pixeldigital-editor.exe").unwrap();
        assert!(script.contains(&format!("$dest = '{dir}'")), "the files go into the folder as it is named: {script}");
        assert!(!script.contains(&format!("-WorkingDirectory '{dir}'")), "the app would not open again: {script}");
        assert!(script.contains(&format!("Escape('{dir}')")), "{script}");
    }

    /// NTMapp: what only the helper can say, since the app is gone or the file belongs to a running program.
    #[test]
    fn the_helper_tells_where_the_package_is_and_what_still_runs() {
        for kind in [Kind::Msi, Kind::Portable] {
            let job = job(kind);
            let script = helper_script(&job, "pixeldigital-editor.exe").unwrap();
            let (_, gone) = script.rsplit_once("} else {").expect("a branch for an app that is gone");
            assert!(gone.contains("MessageBox") && gone.contains(job.package.to_str().unwrap()), "the way back is named: {gone}");
            if kind == Kind::Portable {
                assert!(script.contains("{programs}") && script.contains(ntm_brand::editor::PRODUCT), "{script}");
                assert!(script.contains(&ps_quote(REPLACED_FOLDER)), "busy files go where a later start removes them: {script}");
            }
        }
    }

    /// NTMapp: security software may end the helper as soon as it starts, before it can say anything.
    #[test]
    fn a_helper_that_was_stopped_is_told_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("update");
        std::fs::create_dir(&work).unwrap();
        let job = HelperJob { work: work.clone(), ..job(Kind::Portable) };
        let started = 1_800_000_000;
        assert_eq!(take_last_update(&work, "0.29.0"), None, "no update ran");

        note_started(&job, 4242, started);
        assert!(helper_works(&work, started + 60, |pid| pid == 4242), "it still works: nothing is told yet");
        assert!(!helper_works(&work, started + 60, |_| false));
        assert!(!helper_works(&work, started + 24 * 60 * 60, |_| true), "another program has its number by now");
        let (outcome, link) = take_last_update(&work, "0.29.0").expect("the update that never came");
        assert_eq!(outcome, Outcome::Stopped { version: "0.30.0".into() });
        assert!(link.contains(crate::UPDATE_APP.repo) && link.ends_with("-0.30.0-windows-x64-portable.zip"), "{link}");
        assert_eq!(take_last_update(&work, "0.29.0"), None, "told once");

        // a result says more than the note of the start, and both are done with
        note_started(&job, 4242, started);
        record_failure(&job, "disk full");
        assert!(!helper_works(&work, started + 60, |_| true), "it wrote its result");
        assert!(matches!(take_last_update(&work, "0.29.0"), Some((Outcome::Failed { error, .. }, _)) if error == "disk full"));
        assert_eq!(take_last_update(&work, "0.29.0"), None);

        // installed by hand since: nothing to tell, and nothing is left behind
        note_started(&job, 4242, started);
        assert_eq!(take_last_update(&work, "0.30.0"), None);
        assert!(!work.exists());
    }

    #[test]
    fn a_link_is_only_built_from_a_version() {
        let msi = package_link("msi", "0.30.0");
        let expected = format!("/{}v0.30.0/{}-0.30.0{MSI_SUFFIX}", crate::release_feed::TAG_PREFIX, ntm_brand::editor::EXE);
        assert!(msi.ends_with(&expected), "{msi}");
        for odd in ["", "../../../someone/else", "0.30.0?x=1"] {
            assert!(package_link("msi", odd).ends_with("/releases"), "{odd}");
        }
    }

    /// NTMapp: the old files a running program kept busy are renamed by the update and removed by a later start.
    #[test]
    fn files_moved_aside_by_an_update_go_at_a_later_start() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pixeldigital-editor.exe");
        std::fs::write(&exe, "new").unwrap();
        remove_replaced(dir.path());
        let folder = dir.path().join(REPLACED_FOLDER);
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("20261224101500-0-pixeldigital-editor-cli.exe"), "old").unwrap();
        remove_replaced(dir.path());
        assert!(!folder.exists());
        assert!(exe.exists(), "only that folder is emptied");
    }

    #[test]
    fn base64_matches_the_standard_alphabet_and_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
    }

    #[test]
    fn the_result_file_says_how_the_update_went() {
        let msi = |code: i64| format!(r#"{{"kind":"msi","code":{code},"version":"0.30.0","log":"C:\\Temp\\msiexec.log"}}"#);
        assert_eq!(read_result(&msi(0), "0.30.0"), Some(Outcome::Updated { version: "0.30.0".into(), restart: false }));
        for code in [1641, 3010] {
            assert_eq!(read_result(&msi(code), "0.29.0"), Some(Outcome::Updated { version: "0.30.0".into(), restart: true }), "{code}");
        }
        assert_eq!(read_result(&msi(1603), "0.29.0"), Some(Outcome::InstallerFailed { code: 1603, log: r"C:\Temp\msiexec.log".into() }));
        assert_eq!(read_result(&msi(1602), "0.29.0"), Some(Outcome::InstallerFailed { code: 1602, log: r"C:\Temp\msiexec.log".into() }));
        // success that didn't take is no success
        assert!(matches!(read_result(&msi(0), "0.29.0"), Some(Outcome::StillOld { .. })));
        // PowerShell may write a byte order mark
        let portable = "\u{feff}{\"kind\":\"portable\",\"ok\":true,\"version\":\"0.30.0\",\"log\":\"x\"}";
        assert_eq!(read_result(portable, "0.30.0"), Some(Outcome::Updated { version: "0.30.0".into(), restart: false }));
        let failed = r#"{"kind":"portable","ok":false,"error":"Access to the path is denied.","version":"0.30.0","log":"L"}"#;
        assert_eq!(read_result(failed, "0.29.0"), Some(Outcome::Failed { error: "Access to the path is denied.".into(), log: "L".into() }));
        let msi_threw = r#"{"kind":"msi","ok":false,"error":"Start-Process failed","version":"0.30.0","log":"L"}"#;
        assert!(matches!(read_result(msi_threw, "0.29.0"), Some(Outcome::Failed { .. })));
        let not_closed = r#"{"kind":"msi","ok":false,"closed":false,"version":"0.30.0","log":"L"}"#;
        assert_eq!(read_result(not_closed, "0.29.0"), Some(Outcome::NotClosed));
        assert_eq!(read_result("not json", "0.29.0"), None);
        assert_eq!(read_result(r#"{"kind":"other","ok":true}"#, "0.29.0"), None);
    }

    #[test]
    fn the_first_window_after_an_install_waits_for_the_new_shortcut() {
        let msi = |code: i64| format!(r#"{{"kind":"msi","code":{code},"version":"0.30.0","log":"L"}}"#);
        let at = Duration::from_millis;
        for code in [0, 1641, 3010] {
            assert_eq!(settle_time(&msi(code), at(800)), SETTLE - at(800), "{code}");
        }
        assert_eq!(settle_time(&format!("\u{feff}{}", msi(0)), at(0)), SETTLE, "as Windows PowerShell writes it");
        assert_eq!(settle_time(&msi(0), SETTLE), Duration::ZERO, "the time is over");
        assert_eq!(settle_time(&msi(0), at(86_400_000)), Duration::ZERO, "a result nobody read");
        assert_eq!(settle_time(&msi(1603), at(0)), Duration::ZERO, "the old version's shortcut is known");
        let not_closed = r#"{"kind":"msi","ok":false,"closed":false,"version":"0.30.0","log":"L"}"#;
        assert_eq!(settle_time(not_closed, at(0)), Duration::ZERO, "nothing was installed");
        let portable = r#"{"kind":"portable","ok":true,"version":"0.30.0","log":"L"}"#;
        assert_eq!(settle_time(portable, at(0)), Duration::ZERO, "a portable copy has none");
        assert_eq!(settle_time("not json", at(0)), Duration::ZERO);
    }

    /// NTMapp: the helper run for real, by the Windows PowerShell of the computer the tests run on.
    #[cfg(windows)]
    mod on_windows {
        use std::os::windows::fs::OpenOptionsExt as _;
        use std::process::{Child, Stdio};
        use std::time::{Duration, Instant};

        use super::*;

        const EXE: &str = "pixeldigital-editor.exe";
        const DATA: &str = DATA_FOLDER;

        fn job(copy: &Portable) -> HelperJob {
            HelperJob {
                pid: ended(),
                kind: Kind::Portable,
                package: copy.zip.clone(),
                install_dir: copy.dest.clone(),
                exe: copy.dest.join(EXE),
                scope: None,
                work: copy.work.clone(),
                version: "0.30.0".into(),
            }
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
            assert_eq!(read_result(&read(&result_file(&copy.work)), "0.30.0"), Some(Outcome::Updated { version: "0.30.0".into(), restart: false }));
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
            let Some(Outcome::Failed { error: why, .. }) = read_result(&read(&result_file(&copy.work)), "0.29.0") else {
                panic!("a failure: {}", read(&result_file(&copy.work)))
            };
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
            assert!(run(&HelperJob {
                pid: ended(),
                kind: Kind::Msi,
                package,
                install_dir: root.path().into(),
                exe,
                scope: Some(MsiScope::PerUser),
                work: work.clone(),
                version: "0.30.0".into()
            }));
            // 1619: the package can't be opened. msiexec did run, and said so.
            assert!(
                matches!(read_result(&read(&result_file(&work)), "0.29.0"), Some(Outcome::InstallerFailed { code: 1619, .. })),
                "{}",
                read(&result_file(&work))
            );
        }

        /// Runs the helper for `job`; whether it ended without an error.
        fn run(job: &HelperJob) -> bool {
            finish(
                powershell(&powershell_arguments(&helper_script(job, EXE).unwrap()))
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap(),
            )
        }
    }
}
