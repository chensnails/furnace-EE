param([string]$ServerUrl = $env:FURNACE_SERVER_URL)
$ErrorActionPreference = 'Stop'
$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw '请在管理员 PowerShell 中运行此脚本。' }
$architecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($architecture -notin @('AMD64', 'x86_64')) { throw "目前仅支持 Windows x64 探针，检测到：$architecture。" }
if (-not $ServerUrl) { $ServerUrl = Read-Host '服务器地址（例如 http://10.100.20.51:8787）' }
if (-not $env:FURNACE_PROBE_TOKEN) {
    $secret = Read-Host '上传令牌' -AsSecureString
    $ptr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secret)
    try { $env:FURNACE_PROBE_TOKEN = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr) }
    finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr) }
    $clearToken = $true
}
if (-not $ServerUrl -or -not $env:FURNACE_PROBE_TOKEN) { throw '服务器地址和令牌不能为空。' }
$tmp = Join-Path ([IO.Path]::GetTempPath()) ('furnace-probe-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $release = Invoke-RestMethod -Uri 'https://api.github.com/repos/chensnails/furnace-EE/releases/latest' -Headers @{ 'User-Agent' = 'Furnace-EE-Probe-Installer' }
    if ($release.tag_name -notmatch '^v(\d+\.\d+\.\d+)$') { throw '无法识别 GitHub 最新发布版本。' }
    $tag = $release.tag_name; $version = $Matches[1]
    $asset = "furnace-probe_${version}_x86_64-pc-windows-msvc.exe"
    $base = "https://github.com/chensnails/furnace-EE/releases/download/$tag"
    Write-Host "检测到 Windows x64，下载版本 $version…"
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset" -OutFile (Join-Path $tmp $asset)
    Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS.txt" -OutFile (Join-Path $tmp 'SHA256SUMS.txt')
    $line = @(Get-Content (Join-Path $tmp 'SHA256SUMS.txt') | Where-Object { $_ -match ('^([a-fA-F0-9]{64})  ' + [regex]::Escape($asset) + '$') })
    if ($line.Count -ne 1) { throw '发布文件缺少唯一的 SHA-256 校验值。' }
    $expected = $line[0].Substring(0, 64).ToLowerInvariant()
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $tmp $asset)).Hash.ToLowerInvariant() -ne $expected) { throw '探针校验失败，已停止安装。' }
    & (Join-Path $tmp $asset) install --server-url $ServerUrl
    if ($LASTEXITCODE -ne 0) { throw "探针安装失败（退出码 $LASTEXITCODE）。" }
} finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    if ($clearToken) { Remove-Item Env:FURNACE_PROBE_TOKEN -ErrorAction SilentlyContinue }
}
