# Builds windows\build\Fwoop, which holds the whole app, and a zip of it. Needs Rust, Python and the .NET SDK.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
function Run { $c, $rest = $args; & $c @rest; if ($LASTEXITCODE) { throw "$c failed" } }
# The one version number for every platform.
$V = (Select-String -Path ..\core\Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
New-Item -ItemType Directory -Force build | Out-Null
# Keeps this computer's folder names out of the program. In a file, because RUSTFLAGS would turn off what
# core\.cargo\config.toml turns on.
$from = $env:USERPROFILE.Replace("\", "\\")
Set-Content build\cargo.toml "[target.'cfg(all())']`nrustflags = [`"--remap-path-prefix=$from=~`"]" -Encoding ascii
Push-Location ..\core
Run cargo build --release --quiet --config ..\windows\build\cargo.toml
Pop-Location
Run dotnet build Fwoop.csproj -c Release -o build\app "-p:Version=$V" --nologo -v quiet
if (Test-Path build\Fwoop) { Remove-Item -Recurse build\Fwoop }
New-Item -ItemType Directory build\Fwoop\cli | Out-Null
Copy-Item build\app\Fwoop.exe build\Fwoop
Copy-Item ..\core\target\release\fwoop.exe build\Fwoop\cli
$env:PYTHONUTF8 = "1"
python ..\core\licenses.py | Set-Content build\Fwoop\Licenses.txt -Encoding utf8
if ($LASTEXITCODE) { throw "licenses.py failed" }
if ((& build\Fwoop\cli\fwoop.exe --version) -ne "fwoop $V") { throw "The app and the core have different versions" }
# Nothing in a public download should say whose computer built it.
foreach ($f in Get-ChildItem -Recurse -File build\Fwoop) {
    $b = [IO.File]::ReadAllBytes($f.FullName)
    foreach ($e in [Text.Encoding]::GetEncoding(28591), [Text.Encoding]::Unicode) { if ($e.GetString($b).Contains($env:USERPROFILE)) { throw "$f contains $env:USERPROFILE" } }
}
$zip = "build\Fwoop-$V-windows-x64.zip"
Compress-Archive -Force build\Fwoop $zip
Write-Output "Built $PSScriptRoot\build\Fwoop and $zip"
