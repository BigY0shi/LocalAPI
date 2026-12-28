# Builds LocalAPI's release files into release-assets\ (or -Out <folder>):
#   LocalAPI-Setup-v<version>.exe        installer (per user, no administrator rights)
#   LocalAPI-v<version>-windows-x64.zip  portable: unzip and run localapi.exe
#   SHA256SUMS.txt
# Run from the repository folder:  pwsh scripts/package.ps1
param([string]$Out = "release-assets", [switch]$NoBuild)
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$tag = "v$version"
if (-not $NoBuild) {
    cargo build --release --bin localapi --bin localapi-setup
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}
New-Item -ItemType Directory -Force $Out | Out-Null

# Portable zip.
$name = "LocalAPI-$tag-windows-x64"
$stage = Join-Path $Out $name
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target/release/localapi.exe, README.md $stage -Force
$zip = Join-Path $Out "$name.zip"
Compress-Archive -Path $stage -DestinationPath $zip -Force

# Installer: the setup program with the app packed inside it.
$setup = Join-Path $Out "LocalAPI-Setup-$tag.exe"
$p = Start-Process -FilePath target/release/localapi-setup.exe -ArgumentList "--pack", "target/release/localapi.exe", "`"$((Resolve-Path $Out).Path)\LocalAPI-Setup-$tag.exe`"" -Wait -PassThru -NoNewWindow
if ($p.ExitCode -ne 0 -or -not (Test-Path $setup)) { throw "packing the installer failed ($($p.ExitCode))" }

$sums = foreach ($f in $setup, $zip) { "{0}  {1}" -f (Get-FileHash $f -Algorithm SHA256).Hash.ToLower(), (Split-Path $f -Leaf) }
$sums | Out-File -Encoding ascii (Join-Path $Out "SHA256SUMS.txt")
Write-Host "LocalAPI $tag release files in $Out :"
Get-Item $setup, $zip, (Join-Path $Out "SHA256SUMS.txt") | ForEach-Object { Write-Host ("  {0}  ({1:N1} MB)" -f $_.Name, ($_.Length / 1MB)) }
