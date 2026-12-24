# 无界面agnet

agnet以独立服务运行，不打开窗口，也不依赖桌面客户端。安装时提供收集端地址和上传令牌；令牌只写入受系统权限保护的本地配置，服务命令行不包含令牌。请在受信任网络中使用 HTTP，或为收集端配置 HTTPS。

Windows 发布文件使用 `furnace-agnet_版本_平台` 名称。Linux 和 macOS 版本暂停开发及发布，历史发布不受影响。旧 Windows 服务需使用服务端生成的安装命令迁移，新服务名称为 `FurnaceEEAgnet`。

## 服务端生成部署脚本

登录收集端点击“agnet管理”，输入agnet可访问的服务器地址，选择单台或通用密钥及是否自动更新，然后复制生成的安装命令。Windows 安装和新版自动更新优先从服务端读取已验证的 agnet 缓存；缓存不可用时使用 GitHub 或配置的加速站。服务端从 GitHub 获取发布版本和 SHA-256，校验通过后将文件保存在数据卷的 `/data/agnet-cache`，有请求时最多每五分钟检查一次更新。客户端也会重新校验下载文件。旧版 agnet 需要先更新一次才能支持缓存优先。

缓存的有效版本以 `/data/agnet-cache/manifest.json` 的 `version` 与 `sha256` 为准，并通过 `GET /api/probe/asset/metadata` 对外提供；目录中的其他历史 `furnace-agnet_*.exe` 不参与分发。缓存刷新时会自动删除非当前版本的安装包与残留 `.tmp` 文件，因此 `/data/agnet-cache` 只应保留 `manifest.json` 和当前版本安装包；排查版本时应以 manifest 或 metadata 接口为准，而不是目录中某个旧文件名。

Windows 使用管理员 PowerShell 执行生成的命令。命令和脚本包含明文密钥，应仅交给受信任的管理员。点击已创建的密钥可再次查看命令；密钥以服务端令牌派生的密钥加密保存在数据库中，请同时备份服务端配置和数据库。历史密钥只有摘要时，已连接agnet下次上报会自动恢复；也可输入原密钥恢复，无法凭摘要找回遗失的密钥。命令中的 `auto_update` 表示创建时选择的设置，实际更新策略以服务端当前设置为准。

若设备直连 GitHub 下载失败，可在 agnet 管理中勾选 GitHub 加速站并保存 HTTPS 地址。该设置对所有密钥生效；服务端必须能够直接访问 GitHub，以获取最新版本和官方 SHA-256 校验值，Windows agnet 通过加速站下载程序并校验。已有 1.0.3 及更早版本不认识该设置，需先重新运行管理界面生成的安装命令升级一次。加速站由第三方运营，请选择可信站点。

创建密钥时可以勾选“自动更新”，设置适用于该密钥关联的所有agnet，默认关闭。如需更改，请撤销原密钥并创建新密钥，再在设备上更新agnet配置。Windows agnet启动约 30 秒后检查策略，之后每五分钟检查一次；启用时从 GitHub 下载较新版本，验证发布文件的 SHA-256，并重启服务。旧版可能以六小时为间隔，需要先手动升级才能使用新的检查周期。

再次执行相同的 Windows 安装命令可更新已有服务；程序会验证服务器地址和密钥是否一致，保留设备编号和配置，替换失败时尝试恢复旧版本。服务启动失败时，安装命令会显示服务状态和近期服务控制管理器事件，供排查具体原因。管理界面还提供卸载命令，卸载保留配置、编号和日志。

从 Release 选择对应系统和架构的 `furnace-probe` 文件。下面的 `服务器地址` 和 `上传令牌` 只是占位符；在服务端的agnet管理中生成令牌。在命令行直接传入令牌可能被 shell 历史记录，请根据环境改用 `FURNACE_PROBE_TOKEN` 环境变量。

## Windows x64

在管理员 PowerShell 中运行：

```powershell
.\furnace-agnet_1.0.4_x86_64-pc-windows-msvc.exe install --server-url http://服务器地址:8787 --token 上传令牌
sc.exe query FurnaceEEAgnet
```

服务设置为系统启动时自动运行，配置、程序、编号与日志存放在 `C:\Program Files (x86)\FurnaceEE Agnet`，权限限制为系统和管理员。停止并移除服务：

```powershell
.\furnace-agnet_1.0.4_x86_64-pc-windows-msvc.exe uninstall
```

## Linux x64 / ARM64（历史版本，暂停更新）

```bash
chmod +x ./furnace-agnet_1.0.1_x86_64-unknown-linux-gnu
sudo ./furnace-agnet_1.0.1_x86_64-unknown-linux-gnu install --server-url http://服务器地址:8787 --token 上传令牌
sudo systemctl status furnace-probe.service
```

服务设置为开机自动启动；程序、配置、编号和日志位于 `/var/lib/furnace-probe`，目录仅 root 可访问。移除服务：

ARM64 Linux 请将命令中的 `x86_64-unknown-linux-gnu` 替换为 `aarch64-unknown-linux-gnu`。

```bash
sudo ./furnace-agnet_1.0.1_x86_64-unknown-linux-gnu uninstall
```

## macOS（历史版本，暂停更新）

Apple Silicon 使用 `aarch64-apple-darwin`，Intel 使用 `x86_64-apple-darwin` 附件。以下以 Apple Silicon 为例：

```bash
chmod +x ./furnace-agnet_1.0.1_aarch64-apple-darwin
sudo ./furnace-agnet_1.0.1_aarch64-apple-darwin install --server-url http://服务器地址:8787 --token 上传令牌
sudo launchctl print system/dev.furnace.ee.probe
```

服务设置为系统启动时自动运行；程序、配置、编号和日志位于 `/Library/Application Support/FurnaceEE/probe`，目录仅 root 可访问。移除服务：

```bash
sudo ./furnace-agnet_1.0.1_aarch64-apple-darwin uninstall
```

卸载服务保留本机配置、二进制、编号及日志，以免意外丢失设备身份；使用相同版本和配置可重新安装。配置变更或升级agnet时，先卸载服务、备份配置与编号，再由管理员更新受保护目录内的 `probe.json` 和程序文件。需要彻底清除数据时，由管理员自行删除相应目录。

Windows agnet使用现有 Windows 硬件与序列号采集；Linux 和 macOS agnet目前支持 CPU、内存、磁盘空间、系统、网络地址以及部分整机标识，未实现或读不到的字段留空，并在采集异常中标明范围。Linux 额外读取可用的 DMI 和物理磁盘信息，macOS 使用系统硬件资料读取整机型号和序列号；不会把动态 CPU 当前频率当作基础或最大频率。

agnet数据在服务端按设备记录；Windows 离线便携客户端不与服务端通信。

### 软件清单采集口径与漏采排查

- **采集来源**：已安装软件读取卸载注册表——`HKLM` 64 位 `Uninstall`、`HKLM` 32 位 `WOW6432Node\...\Uninstall`、当前用户 `HKCU` 及其 `WOW6432Node` 卸载项，并遍历 `HKEY_USERS` 下所有已加载用户配置单元的 64 位与 32 位卸载项。`SystemComponent=1` 的系统内部组件与无 `DisplayName` 的项按设计不展示；结果按名称、版本、发行商去重。
- **应用商店应用（AppX/MSIX）来源**：2.2.4 起单独枚举 `Get-AppxPackage -AllUsers` 中的非框架、非系统签名包，每项标记 `source="appx"` 并保留包名、版本与发布者（`CN` 段），作为独立来源展示，不参与软件基线匹配；注册表来源项仍不输出 `source` 字段（或为 `registry`），保持原口径不变。旧版 agnet 快照没有 AppX 项。
- **为什么某软件扫描不到**：① 软件为**绿色/便携版**，未写卸载注册表，任何注册表口径都无法识别；② 软件是**刚安装/刚升级**，清单只在 agent 启动和每 6 小时全量上报一次（性能遥测不含软件清单），可在设备详情「软件」页点击「立即刷新软件清单」下发 `collect` 任务，通常 30 秒内采集端轮询到并重新上报；③ 部分卸载项 `SystemComponent=1` 被有意隐藏；④ 微软商店应用在「商店应用（AppX）」独立区块中查看，不混入注册表程序列表。
- **更新检查状态**：2.2.4 起 agnet 在下一次策略请求中上报上一次更新检查结果，服务端在「节点管理」的「更新检查」列展示正常/更新异常与最近检查时间；旧版仅能看到策略检查时间。
- **2.2.3 修复**：2.2.2 及更早版本对 32 位卸载子键枚举后按 64 位短路径读值，会漏掉一批常见 32 位软件（如部分输入法、浏览器与运行库），升级到 2.2.3 及以上后重启 agent 上报即可补齐。
