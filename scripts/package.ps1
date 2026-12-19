param([string]$ComponentSource,[string]$Downloader,[string]$InnoCompiler,[switch]$SkipBuild)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

function Get-FileSha256([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-SourceTreeSha256([string]$RepoRoot) {
    $script = @'
import hashlib, os, subprocess, sys
from pathlib import Path
root = Path(sys.argv[1])
paths = subprocess.check_output(['git', 'ls-files', '-z', '--cached', '--others', '--exclude-standard'], cwd=root)
tree = hashlib.sha256()
for name in sorted(set(paths.split(b'\0')) - {b''}):
    path = root / os.fsdecode(name)
    if path.is_file():
        with path.open('rb') as source:
            digest = hashlib.file_digest(source, 'sha256').digest()
        tree.update(name + b'\0' + digest)
print(tree.hexdigest())
'@
    $result = & python -X utf8 -c $script $RepoRoot
    if ($LASTEXITCODE -ne 0) { throw 'Failed to compute source tree digest' }
    return ($result | Select-Object -Last 1).Trim()
}

function Move-ReplaceFile([string]$Source, [string]$Destination) {
    [IO.File]::Move($Source, $Destination, $true)
}

function Resolve-InnoCompiler([string]$ExplicitPath, $LocalConfig) {
    $candidates = @()
    if ($ExplicitPath) { $candidates += $ExplicitPath }
    if ($LocalConfig -and $LocalConfig.innoSetupCompiler) { $candidates += [string]$LocalConfig.innoSetupCompiler }
    $command = Get-Command iscc -CommandType Application -ErrorAction SilentlyContinue
    if ($command) { $candidates += $command.Source }
    if ($env:LOCALAPPDATA) { $candidates += (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe') }
    if (${env:ProgramFiles(x86)}) { $candidates += (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe') }
    if ($env:ProgramFiles) { $candidates += (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe') }
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath $candidate)) {
            return (Resolve-Path -LiteralPath $candidate).Path
        }
    }
    throw 'Inno Setup 6 compiler (ISCC.exe) not found. Install Inno Setup 6 or set innoSetupCompiler in .local/build-config.json.'
}

function Get-InnoVersion([string]$CompilerPath) {
    $compilerDir = Split-Path -Parent $CompilerPath
    foreach ($probe in @('ISCmplr.dll', 'Compil32.exe', 'ISCC.exe')) {
        $candidate = Join-Path $compilerDir $probe
        if (Test-Path -LiteralPath $candidate) {
            $info = (Get-Item -LiteralPath $candidate).VersionInfo
            $ver = if ($info.ProductVersion) { $info.ProductVersion.Trim() } else { '' }
            if ($ver -and $ver -ne '0.0.0.0') { return $ver }
        }
    }
    return 'Inno Setup 6'
}

function Get-FourPartVersion([string]$Version) {
    $core = ($Version -split '[-+]')[0]
    $parts = @($core.Split('.') | Where-Object { $_ -match '^\d+$' })
    while ($parts.Count -lt 4) { $parts += '0' }
    return ($parts[0..3] -join '.')
}

$stagingRoot = Join-Path $root 'dist/test-package'
$releaseDir = Join-Path $root 'output/release'
New-Item -ItemType Directory -Path $stagingRoot -Force | Out-Null

$lockPath = Join-Path $stagingRoot 'build.lock'
$lockStream = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
try {
    $baseCommit = (& git rev-parse HEAD).Trim()
    if ($LASTEXITCODE -ne 0) { throw 'Failed to read git HEAD' }
    $sourceBefore = Get-SourceTreeSha256 $root

    if (!$SkipBuild) { & (Join-Path $PSScriptRoot 'native.ps1') -Action build -Release }

    $versionMatch = Get-Content -LiteralPath 'native/Cargo.toml' -Encoding UTF8 | Select-String '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (!$versionMatch) { throw 'native/Cargo.toml is missing package version' }
    $version = $versionMatch.Matches[0].Groups[1].Value

    $cpuiMatch = $null
    if (Test-Path -LiteralPath 'third_party/cpui/Cargo.toml') {
        $cpuiMatch = Get-Content -LiteralPath 'third_party/cpui/Cargo.toml' -Encoding UTF8 | Select-String '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    }
    if (!$cpuiMatch) {
        $cpuiMatch = Get-Content -LiteralPath 'native/Cargo.toml' -Encoding UTF8 | Select-String '^cpui\s*=\s*"=?([^"]+)"' | Select-Object -First 1
    }
    $cpuiVersion = if ($cpuiMatch) { $cpuiMatch.Matches[0].Groups[1].Value } else { 'unknown' }

    $localConfigPath = Join-Path $root '.local/build-config.json'
    $localConfig = $null
    $rustcCmd = 'rustc'
    if (Test-Path -LiteralPath $localConfigPath) {
        $localConfig = Get-Content -LiteralPath $localConfigPath -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($localConfig.rustBin) {
            $candidate = Join-Path $localConfig.rustBin 'rustc.exe'
            if (Test-Path -LiteralPath $candidate) { $rustcCmd = $candidate }
        }
    }
    $rustcVersion = (& $rustcCmd --version).Trim()
    $innoCompilerPath = Resolve-InnoCompiler $InnoCompiler $localConfig
    $innoVersion = Get-InnoVersion $innoCompilerPath

    $exePath = Join-Path $root 'output/target/release/freedrive.exe'
    if (!(Test-Path -LiteralPath $exePath)) { throw "Release binary not found: $exePath" }

    $bundleName = "FreeDrive-$version-windows-x64"
    $bundle = Join-Path $stagingRoot $bundleName
    if (Test-Path -LiteralPath $bundle) { Remove-Item -LiteralPath $bundle -Recurse -Force }
    New-Item -ItemType Directory -Path $bundle -Force | Out-Null

    Copy-Item -LiteralPath $exePath -Destination (Join-Path $bundle 'FreeDrive.exe')
    & (Join-Path $PSScriptRoot 'prepare-components.ps1') -Destination (Join-Path $bundle 'components') -SourceDirectory $ComponentSource -Downloader $Downloader

    New-Item -ItemType Directory -Path (Join-Path $bundle 'licenses') -Force | Out-Null
    Copy-Item -LiteralPath 'LICENSE' -Destination (Join-Path $bundle 'licenses/FreeDrive-AGPL-3.0.txt')
    Get-ChildItem -LiteralPath 'third_party/licenses' -File | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $bundle 'licenses') }
    if (Test-Path -LiteralPath 'third_party/manifests/native-dependencies.json') {
        Copy-Item -LiteralPath 'third_party/manifests/native-dependencies.json' -Destination (Join-Path $bundle 'licenses')
    }
    $licenseBundle = Join-Path $root '.local/dependency-licenses'
    if (!(Test-Path -LiteralPath $licenseBundle)) {
        throw 'Collect dependency license files before packaging with scripts/record-native-dependencies.py'
    }
    $licenseDestination = Join-Path $bundle 'licenses/dependencies'
    New-Item -ItemType Directory -Path $licenseDestination -Force | Out-Null
    Get-ChildItem -LiteralPath $licenseBundle -Directory | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination $licenseDestination -Recurse -Force
    }

    Copy-Item -LiteralPath 'assets/brand/app.ico' -Destination (Join-Path $bundle 'FreeDrive.ico')
    Copy-Item -LiteralPath 'references/user-guide.md' -Destination (Join-Path $bundle '使用说明.md')

    $dirty = [bool](& git status --porcelain)
    $manifest = @{
        product = 'FreeDrive'
        version = $version
        cpui = $cpuiVersion
        sourceCommit = $baseCommit
        sourceTreeSha256 = $sourceBefore
        sourceDirty = $dirty
        files = @()
    }
    foreach ($file in Get-ChildItem -LiteralPath $bundle -File -Recurse) {
        if ($file.Name -eq 'manifest.json') { continue }
        $manifest.files += @{
            path = [IO.Path]::GetRelativePath($bundle, $file.FullName).Replace('\', '/')
            bytes = $file.Length
            sha256 = Get-FileSha256 $file.FullName
        }
    }
    $manifest | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $bundle 'manifest.json') -Encoding utf8NoBOM

    foreach ($file in Get-ChildItem -LiteralPath $bundle -File -Recurse) {
        if ($file.LastWriteTime.Year -lt 1980) { $file.LastWriteTime = Get-Date '1980-01-01' }
    }

    $zipName = "$bundleName.zip"
    $stagedZip = Join-Path $stagingRoot $zipName
    if (Test-Path -LiteralPath $stagedZip) { Remove-Item -LiteralPath $stagedZip -Force }
    Compress-Archive -LiteralPath $bundle -DestinationPath $stagedZip -Force

    $installerScript = Join-Path $PSScriptRoot 'installer/FreeDrive.iss'
    if (!(Test-Path -LiteralPath $installerScript)) { throw "Installer script not found: $installerScript" }
    $installerBaseName = "FreeDrive-$version-Setup"
    $installerName = "$installerBaseName.exe"
    $stagedInstaller = Join-Path $stagingRoot $installerName
    if (Test-Path -LiteralPath $stagedInstaller) { Remove-Item -LiteralPath $stagedInstaller -Force }
    $versionQuad = Get-FourPartVersion $version
    & $innoCompilerPath '/Qp' `
        "/DAppVersion=$version" `
        "/DAppVersionQuad=$versionQuad" `
        "/DSourceDir=$bundle" `
        "/DRepoRoot=$root" `
        "/DOutputDir=$stagingRoot" `
        "/DOutputBaseFilename=$installerBaseName" `
        $installerScript
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $stagedInstaller)) {
        throw 'Inno Setup failed to compile the Windows installer.'
    }

    $headAfter = (& git rev-parse HEAD).Trim()
    $sourceAfter = Get-SourceTreeSha256 $root
    if ($headAfter -ne $baseCommit -or $sourceAfter -ne $sourceBefore) {
        throw 'Source changed during packaging. Run the build again.'
    }

    $zipSha = Get-FileSha256 $stagedZip
    $appSha = Get-FileSha256 (Join-Path $bundle 'FreeDrive.exe')
    $zipBytes = (Get-Item -LiteralPath $stagedZip).Length
    $checksumName = "$zipName.sha256"
    $stagedChecksum = Join-Path $stagingRoot $checksumName
    "$zipSha  $zipName" | Set-Content -LiteralPath $stagedChecksum -Encoding ascii

    $installerSha = Get-FileSha256 $stagedInstaller
    $installerBytes = (Get-Item -LiteralPath $stagedInstaller).Length
    $installerChecksumName = "$installerName.sha256"
    $stagedInstallerChecksum = Join-Path $stagingRoot $installerChecksumName
    "$installerSha  $installerName" | Set-Content -LiteralPath $stagedInstallerChecksum -Encoding ascii

    $buildInfo = [ordered]@{
        product = 'FreeDrive'
        version = $version
        buildNumber = (Get-Date).ToUniversalTime().ToString('yyyyMMddHHmmssffffff')
        platform = 'windows/x64'
        baseCommit = $baseCommit
        sourceTreeSha256 = $sourceBefore
        workingTreeDirty = $dirty
        rustc = $rustcVersion
        cpui = $cpuiVersion
        package = $zipName
        sha256 = $zipSha
        bytes = $zipBytes
        appSha256 = $appSha
        installer = [ordered]@{
            file = $installerName
            sha256 = $installerSha
            bytes = $installerBytes
            compiler = $innoVersion
            languages = @('english', 'chinesesimplified', 'chinesetraditional')
            languageDetection = 'uilanguage'
        }
    }
    $stagedRecord = Join-Path $stagingRoot 'build-info.json'
    ($buildInfo | ConvertTo-Json -Depth 4) | Set-Content -LiteralPath $stagedRecord -Encoding utf8NoBOM

    New-Item -ItemType Directory -Path $releaseDir -Force | Out-Null
    $finalZip = Join-Path $releaseDir $zipName
    $finalChecksum = Join-Path $releaseDir $checksumName
    $finalInstaller = Join-Path $releaseDir $installerName
    $finalInstallerChecksum = Join-Path $releaseDir $installerChecksumName
    $finalRecord = Join-Path $releaseDir 'build-info.json'
    Move-ReplaceFile $stagedZip $finalZip
    if ((Get-FileSha256 $finalZip) -ne $zipSha) {
        throw 'Published package failed checksum verification.'
    }
    Move-ReplaceFile $stagedInstaller $finalInstaller
    if ((Get-FileSha256 $finalInstaller) -ne $installerSha) {
        throw 'Published installer failed checksum verification.'
    }
    Move-ReplaceFile $stagedChecksum $finalChecksum
    Move-ReplaceFile $stagedInstallerChecksum $finalInstallerChecksum
    Move-ReplaceFile $stagedRecord $finalRecord
    foreach ($stale in Get-ChildItem -LiteralPath $releaseDir -Filter 'FreeDrive-*-Setup.exe*' -File) {
        if ($stale.Name -notin @($installerName, $installerChecksumName)) {
            Remove-Item -LiteralPath $stale.FullName -Force
        }
    }
    foreach ($stale in Get-ChildItem -LiteralPath $releaseDir -Filter 'FreeDrive-*-windows-x64.zip*' -File) {
        if ($stale.Name -notin @($zipName, $checksumName)) {
            Remove-Item -LiteralPath $stale.FullName -Force
        }
    }
    foreach ($staleDir in Get-ChildItem -LiteralPath $releaseDir -Filter 'FreeDrive-*-windows-x64' -Directory) {
        Remove-Item -LiteralPath $staleDir.FullName -Recurse -Force
    }

    Write-Output $finalInstaller
    Write-Output $installerSha
    Write-Output $finalZip
    Write-Output $zipSha
} finally {
    $lockStream.Dispose()
}
