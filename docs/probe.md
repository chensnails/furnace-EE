# 无界面探针

探针以独立服务运行，不打开窗口，也不依赖桌面客户端。安装时提供收集端地址和上传令牌；令牌只写入受系统权限保护的本地配置，服务命令行不包含令牌。请在受信任网络中使用 HTTP，或为收集端配置 HTTPS。

## 自动识别系统的一键安装

脚本从 GitHub 最新 Release 下载对应架构的探针，校验 SHA-256，然后安装并启动系统服务。需要能访问 GitHub 和已更新的收集端；脚本会提示输入服务器地址和上传令牌。

也可登录收集端点击“探针管理”，输入探针可访问的服务器地址，创建单台或通用密钥，然后下载已经包含地址和密钥的部署脚本。Windows 使用管理员 PowerShell 执行 `powershell -ExecutionPolicy Bypass -File .\install-furnace-probe.ps1`；Linux 和 macOS 执行 `bash install-furnace-probe.sh`，需要时会请求 sudo。脚本包含明文密钥，应仅交给受信任的管理员，使用后及时删除；创建时密钥仅显示一次，可在管理界面撤销。

Windows x64：在**管理员 PowerShell** 中运行：

```powershell
Invoke-WebRequest -UseBasicParsing https://github.com/chensnails/furnace-EE/releases/latest/download/furnace-probe-install.ps1 -OutFile furnace-probe-install.ps1
powershell -ExecutionPolicy Bypass -File .\furnace-probe-install.ps1 -ServerUrl http://10.100.20.51:8787
```

Linux x64/ARM64 或 macOS Intel/Apple Silicon：

```bash
curl -fL https://github.com/chensnails/furnace-EE/releases/latest/download/furnace-probe-install.sh -o furnace-probe-install.sh
sudo bash furnace-probe-install.sh http://10.100.20.51:8787
```

也可以在管理员环境设置 `FURNACE_PROBE_TOKEN`，避免交互输入；脚本不会将令牌加入服务命令行。已有探针服务时先按下文卸载；如需升级，请先备份配置和设备编号。

从 Release 选择对应系统和架构的 `furnace-probe` 文件。下面的 `服务器地址` 和 `上传令牌` 只是占位符；令牌来自服务端的 `furnace-server.json`。在命令行直接传入令牌可能被 shell 历史记录，请根据环境改用 `FURNACE_PROBE_TOKEN` 环境变量。

## Windows x64

在管理员 PowerShell 中运行：

```powershell
.\furnace-probe_0.1.23_x86_64-pc-windows-msvc.exe install --server-url http://服务器地址:8787 --token 上传令牌
sc.exe query FurnaceEEProbe
```

服务设置为系统启动时自动运行，配置、程序、编号与日志存放在 `C:\Program Files (x86)\FurnaceEE Probe`，权限限制为系统和管理员。停止并移除服务：

```powershell
.\furnace-probe_0.1.23_x86_64-pc-windows-msvc.exe uninstall
```

## Linux x64 / ARM64（systemd）

```bash
chmod +x ./furnace-probe_0.1.23_x86_64-unknown-linux-gnu
sudo ./furnace-probe_0.1.23_x86_64-unknown-linux-gnu install --server-url http://服务器地址:8787 --token 上传令牌
sudo systemctl status furnace-probe.service
```

服务设置为开机自动启动；程序、配置、编号和日志位于 `/var/lib/furnace-probe`，目录仅 root 可访问。移除服务：

ARM64 Linux 请将命令中的 `x86_64-unknown-linux-gnu` 替换为 `aarch64-unknown-linux-gnu`。

```bash
sudo ./furnace-probe_0.1.23_x86_64-unknown-linux-gnu uninstall
```

## macOS（launchd）

Apple Silicon 使用 `aarch64-apple-darwin`，Intel 使用 `x86_64-apple-darwin` 附件。以下以 Apple Silicon 为例：

```bash
chmod +x ./furnace-probe_0.1.23_aarch64-apple-darwin
sudo ./furnace-probe_0.1.23_aarch64-apple-darwin install --server-url http://服务器地址:8787 --token 上传令牌
sudo launchctl print system/dev.furnace.ee.probe
```

服务设置为系统启动时自动运行；程序、配置、编号和日志位于 `/Library/Application Support/FurnaceEE/probe`，目录仅 root 可访问。移除服务：

```bash
sudo ./furnace-probe_0.1.23_aarch64-apple-darwin uninstall
```

卸载服务保留本机配置、二进制、编号及日志，以免意外丢失设备身份；使用相同版本和配置可重新安装。配置变更或升级探针时，先卸载服务、备份配置与编号，再由管理员更新受保护目录内的 `probe.json` 和程序文件。需要彻底清除数据时，由管理员自行删除相应目录。

Windows 探针使用现有 Windows 硬件与序列号采集；Linux 和 macOS 探针目前支持 CPU、内存、磁盘空间、系统、网络地址以及部分整机标识，未实现或读不到的字段留空，并在采集异常中标明范围。Linux 额外读取可用的 DMI 和物理磁盘信息，macOS 使用系统硬件资料读取整机型号和序列号；不会把动态 CPU 当前频率当作基础或最大频率。

探针与桌面客户端会在收集端显示为不同记录，避免后台服务缺失的桌面会话数据被误判为零部件更换。服务端必须更新到支持 `client_kind` 的版本后，再部署探针。
