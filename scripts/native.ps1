param(
    [ValidateSet('check','test','build','run','fmt','clippy','snapshot','metadata')]
    [string]$Action = 'check',
    [switch]$Release,
    [switch]$UpdateLock,
    [Parameter(ValueFromRemainingArguments=$true)][string[]]$Extra
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root
# Optional local paths are never published or written into the user's environment.
$local = Join-Path $root '.local/build-config.json'
if (Test-Path -LiteralPath $local) {
    $config = Get-Content -LiteralPath $local -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($config.rustBin) { $env:PATH = $config.rustBin + ';' + $env:PATH }
    if ($config.cargoHome) { $env:CARGO_HOME = $config.cargoHome }
    if ($config.vcTools) {
        $env:PATH = (Join-Path $config.vcTools 'bin/Hostx64/x64') + ';' + $env:PATH
        $env:LIB = (Join-Path $config.vcTools 'lib/x64')
        $env:INCLUDE = (Join-Path $config.vcTools 'include')
    }
    if ($config.windowsSdk) {
        $sdk = $config.windowsSdk
        $ver = $config.sdkVersion
        $env:PATH = (Join-Path $sdk "bin/$ver/x64") + ';' + $env:PATH
        $env:LIB += ';' + (Join-Path $sdk "Lib/$ver/ucrt/x64") + ';' + (Join-Path $sdk "Lib/$ver/um/x64")
        $env:INCLUDE += ';' + (Join-Path $sdk "Include/$ver/ucrt") + ';' + (Join-Path $sdk "Include/$ver/shared") + ';' + (Join-Path $sdk "Include/$ver/um")
    }
}
$env:CARGO_TARGET_DIR = Join-Path $root 'output/target'
$arguments = @($Action, '--workspace')
if ($Action -eq 'fmt') { $arguments = @('fmt','--all') }
elseif ($Action -eq 'snapshot') { $arguments = @('run', '-p', 'freedrive', '--bin', 'freedrive', '--', '--snapshot', (Join-Path $root 'output/screenshots')) }
elseif ($Action -eq 'run') { $arguments = @('run', '-p', 'freedrive') }
elseif ($Action -eq 'metadata') { $arguments = @('metadata','--format-version','1','--filter-platform','x86_64-pc-windows-msvc') }
if ($Release -and $Action -notin @('fmt','snapshot')) { $arguments += '--release' }
if ((Test-Path -LiteralPath 'Cargo.lock') -and !$UpdateLock) { if ($Action -notin @('fmt','snapshot')) { $arguments += '--locked' } }
if ($Extra) { $arguments += $Extra }
& cargo @arguments
if ($LASTEXITCODE -ne 0) { throw "Native $Action failed ($LASTEXITCODE)" }
