param([string]$Destination='output/target/debug/components',[string]$SourceDirectory,[string]$Downloader)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$Destination=[IO.Path]::GetFullPath($Destination,$root)
New-Item -ItemType Directory -Path $Destination -Force | Out-Null
$manifest=Get-Content -LiteralPath (Join-Path $root 'assets/components/integrity.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$target=$manifest.targets.'x86_64-pc-windows-msvc'
$download=Join-Path $root '.local/downloads'
$cacheRoot=Join-Path $root '.local/components'
New-Item -ItemType Directory -Path $download -Force | Out-Null
if (!$Downloader) {
    $command=Get-Command aria2-next -ErrorAction SilentlyContinue
    if ($command) { $Downloader=$command.Source }
    else {
        $config=Join-Path $root '.local/build-config.json'
        if (Test-Path -LiteralPath $config) { $Downloader=(Get-Content -LiteralPath $config -Raw -Encoding UTF8 | ConvertFrom-Json).downloader }
    }
}
foreach($name in @('rclone','openlist')) {
    $output=Join-Path $Destination "$name.exe"
    if ((Test-Path -LiteralPath $output) -and ((Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash.ToLowerInvariant() -eq $target.$name.binary)) { continue }
    $source=$null
    $searchDirs=@()
    if($SourceDirectory -and (Test-Path -LiteralPath $SourceDirectory)){$searchDirs+=$SourceDirectory}
    $cachedDir=Join-Path $cacheRoot $name
    if(Test-Path -LiteralPath $cachedDir){$searchDirs+=$cachedDir}
    if(Test-Path -LiteralPath $cacheRoot){$searchDirs+=$cacheRoot}
    foreach($dir in $searchDirs){
        $source=Get-ChildItem -LiteralPath $dir -File -Filter "$name*.exe" | Where-Object { (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -eq $target.$name.binary } | Select-Object -First 1
        if($source){break}
    }
    if($source){
        Copy-Item -LiteralPath $source.FullName -Destination $output
        $cachedBinary=Join-Path $cachedDir "$name.exe"
        if($source.FullName -ne $cachedBinary){
            New-Item -ItemType Directory -Path $cachedDir -Force | Out-Null
            Copy-Item -LiteralPath $source.FullName -Destination $cachedBinary -Force
        }
    }
    else {
        if($name -eq 'rclone'){$filename="rclone-$($manifest.rcloneVersion)-windows-amd64.zip";$url="https://downloads.rclone.org/$($manifest.rcloneVersion)/$filename"}
        else{$filename="openlist-$($manifest.openlistVersion)-windows-amd64.zip";$url="https://github.com/OpenListTeam/OpenList/releases/download/$($manifest.openlistVersion)/openlist-windows-amd64.zip"}
        $archive=Join-Path $download $filename
        if(!(Test-Path -LiteralPath $archive) -or (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $target.$name.archive){
            if(!$Downloader -or !(Test-Path -LiteralPath $Downloader)){throw 'Set -Downloader to aria2-next or supply verified files with -SourceDirectory'}
            & $Downloader -d $download -o $filename --auto-file-renaming=false --allow-overwrite=true $url
            if($LASTEXITCODE -ne 0){throw "Failed to download $name"}
        }
        if((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $target.$name.archive){throw "$name archive SHA-256 mismatch"}
        $extract=Join-Path $cachedDir ([IO.Path]::GetFileNameWithoutExtension($filename))
        New-Item -ItemType Directory -Path $extract -Force | Out-Null
        Expand-Archive -LiteralPath $archive -DestinationPath $extract -Force
        $binary=Get-ChildItem -LiteralPath $extract -Recurse -File -Filter "$name.exe" | Select-Object -First 1
        if(!$binary){throw "$name executable is missing from the archive"}
        Copy-Item -LiteralPath $binary.FullName -Destination $output
    }
    if((Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash.ToLowerInvariant() -ne $target.$name.binary){throw "$name executable SHA-256 mismatch"}
}
'PASS: Rclone and OpenList match pinned SHA-256 values'
