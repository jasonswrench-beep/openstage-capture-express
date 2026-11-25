# SPDX-License-Identifier: Apache-2.0
# Says whether this is a commit a release may be signed from, and stops (with an error that says why) if it is not:
#   * everything is committed (git status --porcelain shows nothing), and
#   * the commit is tagged v<release label>, the label being the first line of installer\release.txt.
# So a signed release is always built from the exact commit its tag names (docs\installer.md, Making a release).
#
# tools\make-installer.ps1 -Sign and tools\pack.ps1 -Sign call it before anything is built or signed, so every route that signs
# (MAKE SIGNED EXPRESS INSTALLER.bat, MAKE EXPRESS INSTALLER.bat sign, PACK EXPRESS.bat sign) is held to it. It signs nothing and
# changes nothing; it only reads git, so it is safe to run by hand:  powershell -File tools\check-release-commit.ps1
#
# -Root is the repository (the folder above tools\ by default); it exists so the check can be tried on a scratch repository.
param([string]$Root = (Split-Path -Parent $PSScriptRoot))
$ErrorActionPreference = 'Stop'

$git = Get-Command git -ErrorAction SilentlyContinue
if (-not $git) { throw 'Git was not found, so there is no telling which commit this would be built from. Nothing was built or signed.' }

$labelFile = Join-Path $Root 'installer\release.txt'
if (-not (Test-Path -LiteralPath $labelFile)) { throw "installer\release.txt is missing, so there is no release label. Nothing was built or signed." }
$label = ((Get-Content -LiteralPath $labelFile -TotalCount 1) -as [string]).Trim()
if (-not $label) { throw 'installer\release.txt has no release label. Nothing was built or signed.' }
$tag = "v$label"

# (A folder that is not a repository makes git write to stderr, which Windows PowerShell 5.1 turns into an error here.)
$inside = $null
try { $inside = & $git.Source -C $Root rev-parse --is-inside-work-tree 2>&1 } catch { $inside = $null }
if ("$inside".Trim() -ne 'true') { throw "$Root is not a git repository, so there is no telling which commit this would be built from. Nothing was built or signed." }

$changes = @(& $git.Source -C $Root status --porcelain)
if ($LASTEXITCODE -ne 0) { throw 'git status failed. Nothing was built or signed.' }
if ($changes.Count -gt 0) {
    throw "Not signing: some changes are not committed ($($changes.Count) paths, for example $($changes[0].Trim())). Commit everything (git status must show nothing), tag that commit $tag, then try again."
}

$tags = @(& $git.Source -C $Root tag --points-at HEAD)
if ($LASTEXITCODE -ne 0) { throw 'git tag failed. Nothing was built or signed.' }
$commit = (& $git.Source -C $Root rev-parse --short HEAD).Trim()
# -cnotcontains: git tags are case sensitive, and plain -notcontains is not (it would accept V0.1.0 for v0.1.0).
if ($tags -cnotcontains $tag) {
    $have = if ($tags.Count -gt 0) { 'it is tagged ' + ($tags -join ', ') } else { 'it has no tag' }
    throw "Not signing: commit $commit is not tagged $tag ($have). Tag the commit you are on (git tag $tag), or check out the tagged commit, then try again."
}

Write-Host "Release check: commit $commit is tagged $tag and nothing is uncommitted."
