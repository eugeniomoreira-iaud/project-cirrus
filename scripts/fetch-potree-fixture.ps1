#requires -Version 5.1
<#
    Downloads the Potree compatibility fixture and converts it with
    PotreeConverter 2.1.3 into tests/fixtures/external/lion.octree.
    Everything it writes is gitignored. Re-running skips work already done.
#>
$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$external = Join-Path $repoRoot "tests\fixtures\external"
New-Item -ItemType Directory -Force -Path $external | Out-Null

$lazUrl = "https://raw.githubusercontent.com/potree/potree/develop/pointclouds/lion_takanawa.copc.laz"
$laz = Join-Path $external "lion_takanawa.copc.laz"
if (Test-Path $laz) {
    Write-Host "point cloud already downloaded"
} else {
    Write-Host "downloading lion_takanawa.copc.laz"
    Invoke-WebRequest -Uri $lazUrl -OutFile $laz
}

$zipUrl = "https://github.com/potree/PotreeConverter/releases/download/2.1.3/PotreeConverter_2.1.3_x64_windows.zip"
$zip = Join-Path $external "PotreeConverter_2.1.3_x64_windows.zip"
if (Test-Path $zip) {
    Write-Host "PotreeConverter archive already downloaded"
} else {
    Write-Host "downloading PotreeConverter 2.1.3"
    Invoke-WebRequest -Uri $zipUrl -OutFile $zip
}

$toolDir = Join-Path $external "PotreeConverter_2.1.3_x64_windows"
if (-not (Test-Path $toolDir)) {
    Write-Host "unpacking PotreeConverter"
    Expand-Archive -Path $zip -DestinationPath $toolDir -Force
}

$exe = Get-ChildItem -Path $toolDir -Filter "PotreeConverter.exe" -Recurse | Select-Object -First 1
if (-not $exe) {
    throw "PotreeConverter.exe not found under $toolDir"
}

$out = Join-Path $external "lion.octree"
if (Test-Path (Join-Path $out "metadata.json")) {
    Write-Host "fixture already converted: $out"
    exit 0
}
Write-Host "converting fixture with $($exe.FullName)"
& $exe.FullName $laz -o $out
if ($LASTEXITCODE -ne 0) {
    throw "PotreeConverter failed with exit code $LASTEXITCODE"
}
Write-Host "fixture ready: $out"
Write-Host "run: cargo test -p cirrus-core --test potree_compat -- --ignored"
