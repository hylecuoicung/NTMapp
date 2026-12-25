<#
.SYNOPSIS
  Print the version the next release gets when none is given.
.DESCRIPTION
  The first two numbers are the workspace version in Cargo.toml, which follows upstream. The last one is
  one more than the highest release of that major.minor already published in the repository, so the
  numbering continues whatever the release workflow is called and however often it ran.
  The repository holds more than one app and more than one brand of each: -App editor counts the
  releases of every brand (editor-v0.20.2, editor-pixel-v0.20.2), so the brands move together and
  releasing both gives them the same version. -TagPrefix editor- counts one prefix only.
  NTMapp: a release can be deleted, but the copies people have keep its number and are only offered a
  higher one. So -App also counts last-published-<brand>.txt beside this script, the highest version ever
  published for each brand: write the new one in it after each release. The result is never lower.
  -Check 0.21.11 (with -App, and -Brand for one brand) prints that version when it is higher than
  everything published, and stops with an error when it is not.
  Needs gh with a token (GH_TOKEN) and the repository (GITHUB_REPOSITORY, or -Repository owner/name).
#>
param([string] $Repository = $env:GITHUB_REPOSITORY, [string[]] $TagPrefix = @(), [string] $App = '', [string] $Brand = '', [string] $Check = '')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $Repository) { throw 'Give -Repository owner/name, or set GITHUB_REPOSITORY.' }
$published = @()
if ($App) {
  . (Join-Path $PSScriptRoot '../../../brand/brand.ps1')
  $ids = @(if ($Brand) { $Brand } else { Get-BrandIds })
  $TagPrefix = @($ids | ForEach-Object { (Get-Brand $_)["$($App.ToUpper())_TAG_PREFIX"] })
  foreach ($id in $ids) {
    $file = Join-Path $PSScriptRoot "last-published-$id.txt"
    $text = "$(Get-Content -Raw -LiteralPath $file)".Trim()
    if ($text -notmatch '^\d+\.\d+\.\d{1,5}$') { throw "${file}: expected a version such as 0.21.10, got '$text'." }
    $published += [version] $text
  }
}
if (-not $TagPrefix) { throw 'Give -App editor (every brand) or -TagPrefix editor-.' }
$manifest = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../../Cargo.toml')
if ($manifest -notmatch '(?ms)^\[workspace\.package\].*?^version\s*=\s*"(\d+)\.(\d+)\.') {
  throw "Can't read the workspace version in Cargo.toml."
}
$major = [int] $Matches[1]
$minor = [int] $Matches[2]
# The repository holds more than one app: each app's tags start with its own prefix (editor-v1.2.3),
# and a brand adds its own to it (editor-pixel-v1.2.3).
$prefixes = @($TagPrefix | ForEach-Object { "${_}v" })
$tags = @(gh release list --repo $Repository --limit 1000 --json tagName --jq '.[].tagName')
if ($LASTEXITCODE -ne 0) { throw "gh release list failed for $Repository." }
foreach ($tag in $tags) {
  $name = "$tag".Trim()
  foreach ($prefix in $prefixes) {
    if (-not $name.StartsWith($prefix)) { continue }
    $rest = $name.Substring($prefix.Length)
    # Windows Installer's third version number stops at 65535.
    if ($rest -match '^\d{1,5}\.\d{1,5}\.\d{1,5}$') { $published += [version] $rest }
  }
}
$highest = $published | Sort-Object | Select-Object -Last 1
if ($Check) {
  if ($highest -and [version] $Check -le $highest) {
    throw "$Check is not higher than $highest, which was already published: the copies people have would not be offered it."
  }
  return $Check
}
$last = 0
foreach ($one in $published) {
  if ($one.Major -eq $major -and $one.Minor -eq $minor) { $last = [Math]::Max($last, $one.Build) }
}
$next = "${major}.${minor}.$($last + 1)"
if ($highest -and [version] $next -lt $highest) { throw "Cargo.toml says ${major}.${minor}, but $highest was already published." }
$next
