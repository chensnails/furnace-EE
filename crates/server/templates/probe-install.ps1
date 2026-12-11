param([string]$ServerUrl = $env:FURNACE_SERVER_URL, [string]$ProxyUrl = '', [string]$PinnedVersion = '', [string]$PinnedHash = '')
$ErrorActionPreference = 'Stop'
$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw '请在管理员 PowerShell 中运行此脚本。' }
$architecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($architecture -notin @('AMD64', 'x86_64')) { throw "目前仅支持 Windows x64 agnet，检测到：$architecture。" }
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
    $localReady = $false
    try {
        $headers = @{ Authorization = "Bearer $env:FURNACE_PROBE_TOKEN" }
        $local = Invoke-RestMethod -Uri ($ServerUrl.TrimEnd('/') + '/api/probe/asset/metadata') -Headers $headers -TimeoutSec 15
        if ($local.version -notmatch '^\d+\.\d+\.\d+$' -or $local.sha256 -notmatch '^[a-fA-F0-9]{64}$') { throw '本地版本信息无效。' }
        $version = $local.version
        $asset = "furnace-agnet_${version}_x86_64-pc-windows-msvc.exe"
        Invoke-WebRequest -UseBasicParsing -Uri ($ServerUrl.TrimEnd('/') + '/api/probe/asset') -Headers $headers -OutFile (Join-Path $tmp $asset) -TimeoutSec 60
        if ((Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $tmp $asset)).Hash -ine $local.sha256 -or (Get-Item -LiteralPath (Join-Path $tmp $asset)).Length -lt 4096) { throw '本地 agnet 校验失败。' }
        Write-Host "使用服务器缓存的 Windows agnet $version。"
        $localReady = $true
    } catch { Write-Host '服务器尚无可用的 agnet 缓存，尝试 GitHub 下载。' }
    if (-not $localReady) {
    if ($ProxyUrl) {
        if ($PinnedVersion -notmatch '^\d+\.\d+\.\d+$' -or $PinnedHash -notmatch '^[a-f0-9]{64}$') { throw '服务端版本或校验值无效。' }
        $version = $PinnedVersion; $tag = "v$version"
    } else {
    $release = Invoke-WebRequest -UseBasicParsing -Method Head -Uri 'https://github.com/chensnails/furnace-EE/releases/latest' -Headers @{ 'User-Agent' = 'Furnace-EE-Probe-Installer' }
    $releaseUri = if ($release.BaseResponse.ResponseUri) { $release.BaseResponse.ResponseUri } else { $release.BaseResponse.RequestMessage.RequestUri }
    if ($releaseUri.Scheme -ne 'https' -or $releaseUri.Host -ne 'github.com' -or $releaseUri.Query -or $releaseUri.Fragment -or $releaseUri.AbsolutePath -cnotmatch '^/chensnails/furnace-EE/releases/tag/v(\d+\.\d+\.\d+)$') { throw '无法识别 GitHub 最新发布版本。' }
    $version = $Matches[1]; $tag = "v$version"
    }
    $asset = "furnace-agnet_${version}_x86_64-pc-windows-msvc.exe"
    $base = "https://github.com/chensnails/furnace-EE/releases/download/$tag"
    Write-Host "检测到 Windows x64，下载版本 $version…"
    $downloadUrl = if ($ProxyUrl) { $ProxyUrl.TrimEnd('/') + '/' + "$base/$asset" } else { "$base/$asset" }
    Invoke-WebRequest -UseBasicParsing -Uri $downloadUrl -OutFile (Join-Path $tmp $asset)
    if ($ProxyUrl) { $expected = $PinnedHash } else {
    Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS.txt" -OutFile (Join-Path $tmp 'SHA256SUMS.txt')
    $line = @(Get-Content (Join-Path $tmp 'SHA256SUMS.txt') | Where-Object { $_ -match ('^([a-fA-F0-9]{64})  ' + [regex]::Escape($asset) + '$') })
    if ($line.Count -ne 1) { throw '发布文件缺少唯一的 SHA-256 校验值。' }
    $expected = $line[0].Substring(0, 64).ToLowerInvariant()
    }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $tmp $asset)).Hash.ToLowerInvariant() -ne $expected) { throw 'agnet校验失败，已停止安装。' }
    }
    $downloaded = Join-Path $tmp $asset
    $directory = Join-Path ${env:ProgramFiles(x86)} 'FurnaceEE Agnet'
    $target = Join-Path $directory 'furnace-agnet.exe'
    $configPath = Join-Path $directory 'probe.json'
    $legacyDirectory = Join-Path ${env:ProgramFiles(x86)} 'FurnaceEE Probe'
    $legacyTarget = Join-Path $legacyDirectory 'furnace-probe.exe'
    $legacyService = Get-Service -Name 'FurnaceEEProbe' -ErrorAction SilentlyContinue
    if ($legacyService) {
        if (Get-Service -Name 'FurnaceEEAgnet' -ErrorAction SilentlyContinue) { throw '新旧服务同时存在，请先检查服务状态。' }
        if ((Test-Path -LiteralPath $directory) -or -not (Test-Path -LiteralPath $legacyTarget) -or -not (Test-Path -LiteralPath (Join-Path $legacyDirectory 'probe.json'))) { throw '旧服务文件不完整或新目录已存在，请先检查。' }
        $legacyImage = (Get-ItemProperty -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Services\FurnaceEEProbe' -Name ImagePath).ImagePath
        if ($legacyImage.Trim() -ine ('"' + $legacyTarget + '" --service')) { throw '旧服务路径不符合预期，已停止迁移。' }
        $legacyConfig = Get-Content -LiteralPath (Join-Path $legacyDirectory 'probe.json') -Raw | ConvertFrom-Json
        if ($legacyConfig.token -cne $env:FURNACE_PROBE_TOKEN -or $legacyConfig.server_url.TrimEnd('/') -ine $ServerUrl.TrimEnd('/')) { throw '旧服务使用不同的服务器或密钥，请先核对。' }
        $wasRunning = $legacyService.Status -ne 'Stopped'
        try {
            if ($wasRunning) { Stop-Service -Name 'FurnaceEEProbe'; (Get-Service -Name 'FurnaceEEProbe').WaitForStatus('Stopped', [TimeSpan]::FromSeconds(60)) }
            New-Item -ItemType Directory -Path $directory | Out-Null
            & icacls.exe $directory /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
            if ($LASTEXITCODE -ne 0) { throw '无法保护新数据目录。' }
            foreach ($name in @('probe.json', 'client-id.txt', 'probe.log', 'probe.log.1')) {
                $source = Join-Path $legacyDirectory $name
                if (Test-Path -LiteralPath $source) { Copy-Item -LiteralPath $source -Destination (Join-Path $directory $name) }
            }
            & $downloaded install --server-url $ServerUrl
            if ($LASTEXITCODE -ne 0) { throw "新服务安装失败（退出码 $LASTEXITCODE）。" }
            $newService = Get-Service -Name 'FurnaceEEAgnet' -ErrorAction Stop
            $newService.WaitForStatus('Running', [TimeSpan]::FromSeconds(60))
            & sc.exe delete FurnaceEEProbe | Out-Null
            if ($LASTEXITCODE -ne 0) { throw "移除旧服务失败（退出码 $LASTEXITCODE）。" }
            Write-Host '已迁移至 FurnaceEEAgnet 服务，设备编号和配置已保留。'
        } catch {
            $newService = Get-Service -Name 'FurnaceEEAgnet' -ErrorAction SilentlyContinue
            $newStopped = $true
            if ($newService) {
                Stop-Service -Name 'FurnaceEEAgnet' -ErrorAction SilentlyContinue
                try { $newService.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(60)) } catch { $newStopped = $false; Write-Warning '无法确认新服务已停止，请手动检查。' }
                if ($newStopped) { & sc.exe delete FurnaceEEAgnet | Out-Null }
            }
            if ($wasRunning -and $newStopped) { Start-Service -Name 'FurnaceEEProbe' -ErrorAction SilentlyContinue }
            Write-Warning '迁移未完成，已尝试恢复旧服务；请检查新旧服务及数据目录。'
            throw
        }
        return
    }
    $service = Get-Service -Name 'FurnaceEEAgnet' -ErrorAction SilentlyContinue
    if ($service -or (Test-Path -LiteralPath $target)) {
        if (-not (Test-Path -LiteralPath $target) -or -not (Test-Path -LiteralPath $configPath)) { throw '现有agnet程序或配置缺失，请检查安装目录。' }
        $existing = Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json
        if ($existing.token -cne $env:FURNACE_PROBE_TOKEN -or $existing.server_url.TrimEnd('/') -ine $ServerUrl.TrimEnd('/')) { throw '现有agnet使用不同的服务器或密钥，请先备份配置并核对。' }
        if ($service) {
            $image = (Get-ItemProperty -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Services\FurnaceEEAgnet' -Name ImagePath).ImagePath
            $expectedImage = '"' + $target + '" --service'
            if ($image.Trim() -ine $expectedImage) { throw '现有服务程序路径不符合预期，已停止更新。' }
        }
        $staged = Join-Path $directory ('update-' + [guid]::NewGuid().ToString('N') + '.exe')
        $backup = Join-Path $directory ('backup-' + [guid]::NewGuid().ToString('N') + '.exe')
        $replaced = $false
        $wasRunning = $service -and $service.Status -ne 'Stopped'
        Copy-Item -LiteralPath $downloaded -Destination $staged
        try {
            if ($service -and $service.Status -ne 'Stopped') {
                Stop-Service -Name 'FurnaceEEAgnet'
                (Get-Service -Name 'FurnaceEEAgnet').WaitForStatus('Stopped', [TimeSpan]::FromSeconds(60))
            }
            [IO.File]::Replace($staged, $target, $backup)
            $replaced = $true
            if ($service) {
                Start-Service -Name 'FurnaceEEAgnet'
                (Get-Service -Name 'FurnaceEEAgnet').WaitForStatus('Running', [TimeSpan]::FromSeconds(60))
            } else {
                & $downloaded install --server-url $ServerUrl
                if ($LASTEXITCODE -ne 0) { throw "agnet安装失败（退出码 $LASTEXITCODE）。" }
            }
            Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
            Write-Host "agnet已更新至 $version，设备编号和配置已保留。"
        } catch {
            $safeToStart = -not $replaced
            if ($replaced -and (Test-Path -LiteralPath $backup)) {
                try {
                    $currentService = Get-Service -Name 'FurnaceEEAgnet' -ErrorAction SilentlyContinue
                    if ($currentService -and $currentService.Status -ne 'Stopped') { Stop-Service -Name 'FurnaceEEAgnet' -ErrorAction Stop; $currentService.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(60)) }
                    $failedBinary = Join-Path $directory ('failed-' + [guid]::NewGuid().ToString('N') + '.exe')
                    [IO.File]::Replace($backup, $target, $failedBinary)
                    Remove-Item -LiteralPath $failedBinary -Force -ErrorAction SilentlyContinue
                    $safeToStart = $true
                } catch { Write-Warning '恢复旧程序失败，请检查agnet安装目录中的备份文件。' }
            }
            if ($wasRunning -and $safeToStart) { Start-Service -Name 'FurnaceEEAgnet' -ErrorAction SilentlyContinue }
            throw
        } finally { Remove-Item -LiteralPath $staged -Force -ErrorAction SilentlyContinue }
    } else {
        & $downloaded install --server-url $ServerUrl
        if ($LASTEXITCODE -ne 0) { throw "agnet安装失败（退出码 $LASTEXITCODE）。" }
    }
} catch {
    if (Get-Service -Name 'FurnaceEEAgnet' -ErrorAction SilentlyContinue) {
        Write-Warning 'agnet安装或启动未完成，下面是服务状态和近期系统事件编号：'
        & sc.exe queryex FurnaceEEAgnet
        try {
            Get-WinEvent -FilterHashtable @{ LogName='System'; ProviderName='Service Control Manager'; StartTime=(Get-Date).AddMinutes(-10) } -ErrorAction Stop |
                Where-Object { $_.Message -match 'FurnaceEEAgnet|Furnace EE Agnet' } |
                Select-Object -First 5 TimeCreated, Id, Message | Format-List | Out-Host
        } catch { Write-Warning '无法读取服务控制管理器事件。' }
    }
    throw
} finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    if ($clearToken) { Remove-Item Env:FURNACE_PROBE_TOKEN -ErrorAction SilentlyContinue }
}
