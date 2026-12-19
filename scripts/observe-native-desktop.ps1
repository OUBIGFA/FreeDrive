param([string]$Driver,[string]$Window,[string]$Output)
$ErrorActionPreference='Stop'
function Read-Tree([string]$Name,[string]$Wait='') {
    $arguments=@('snapshot','--app','freedrive','--window-id',$Window,'--include-bounds','--timeout-ms','10000')
    if ($Wait) { $arguments+=@('--wait-for',$Wait,'--wait-timeout','10000') }
    $result = (& $Driver @arguments) | ConvertFrom-Json
    $result | ConvertTo-Json -Depth 50 | Set-Content -LiteralPath (Join-Path $Output "$Name.json") -Encoding utf8NoBOM
    if (!$result.ok) { throw ($result.error | ConvertTo-Json -Depth 10 -Compress) }
    return $result
}
function Find-Node($Node,[string]$Role,[string]$Name) {
    if ($Node.role -eq $Role -and $Node.name -eq $Name -and $Node.ref_id) { return $Node }
    foreach ($child in $Node.children) { $found=Find-Node $child $Role $Name; if ($found) { return $found } }
    return $null
}
function Invoke-Control($Tree,[string]$Role,[string]$Name) {
    $node=Find-Node $Tree.data.tree $Role $Name
    if (!$node) { throw "Control not found: $Role $Name" }
    $result=(& $Driver click $node.ref_id) | ConvertFrom-Json
    if (!$result.ok) { throw ($result.error | ConvertTo-Json -Depth 10 -Compress) }
}
try {
    $tree=Read-Tree 'storage' 'button:添加存储'
    Invoke-Control $tree 'button' '添加存储'
    $tree=Read-Tree 'storage-presets' 'button:OneDrive'
    if (!(Find-Node $tree.data.tree 'button' '百度网盘')) { throw 'Preset picker is missing Baidu Netdisk preset' }
    if (!(Find-Node $tree.data.tree 'button' '本地存储')) { throw 'Preset picker is missing Local Storage preset' }
    Invoke-Control $tree 'button' '本地存储'
    $tree=Read-Tree 'storage-preset-selected' 'button:下一步'
    Invoke-Control $tree 'button' '下一步'
    $tree=Read-Tree 'storage-editor' 'button:保存存储'
    $field=Find-Node $tree.data.tree 'textfield' '存储名称'
    if (!$field) { throw 'Storage form has no accessible name field' }
    $result=(& $Driver set-value $field.ref_id '隔离测试存储') | ConvertFrom-Json
    if (!$result.ok) { throw ($result.error | ConvertTo-Json -Depth 10 -Compress) }
    $tree=Read-Tree 'storage-edited'
    Invoke-Control $tree 'button' '保存存储'
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do {
        $tree=Read-Tree 'storage-created'
        $text=$tree | ConvertTo-Json -Depth 50 -Compress
        if ($text.Contains('隔离测试存储') -and !$text.Contains('保存存储')) { break }
        Start-Sleep -Milliseconds 150
    } while ($timer.Elapsed.TotalSeconds -lt 15)
    if (!$text.Contains('隔离测试存储') -or $text.Contains('保存存储')) { throw 'Native storage save did not complete' }
    Invoke-Control $tree 'link' '挂载'
    $tree=Read-Tree 'mounts' 'button:添加挂载'
    Invoke-Control $tree 'button' '添加挂载'
    $tree=Read-Tree 'mount-editor' 'button:保存并挂载'
    if (!(Find-Node $tree.data.tree 'button' '均衡推荐')) { throw 'Mount form is missing cache preset buttons' }
    Invoke-Control $tree 'button' '取消'
    $tree=Read-Tree 'mounts-returned'
    Invoke-Control $tree 'link' '任务'
    $tree=Read-Tree 'tasks' 'button:添加任务'
    Invoke-Control $tree 'button' '添加任务'
    $tree=Read-Tree 'task-editor' 'button:保存任务'
    Invoke-Control $tree 'button' '取消'
    $tree=Read-Tree 'tasks-returned'
    Invoke-Control $tree 'link' '设置'
    $tree=Read-Tree 'settings' 'button:保存设置'
    Invoke-Control $tree 'link' '关于'
    $tree=Read-Tree 'about' 'button:项目主页'
    @{ok=$true;checks=@('native window','accessibility','create storage','mount form','task form','settings','attribution')} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'result.json') -Encoding utf8NoBOM
} catch {
    @{ok=$false;error=$_.Exception.Message} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'result.json') -Encoding utf8NoBOM
    exit 1
}
