<p align="center">
  <img src="app/src-tauri/icons/128x128@2x.png" width="112" alt="炉大师">
</p>

<h1 align="center">炉大师</h1>

<p align="center">
  <b>开源 · 企业级 IT 电脑资产管理 · 内网自托管 · 绿色单文件</b>
</p>

<p align="center">
  一台服务端统一管理全网 Windows 设备：硬件资产、序列号、实时状态、软件清单集中采集。<br>
  绿色单文件客户端即开即用，数据保存在你自己的服务器。
</p>

<p align="center">
  <b>二次开发版</b> · 当前仓库 <a href="https://github.com/chensnails/furnace-EE">chensnails/furnace-EE</a><br>
  基于 <a href="https://github.com/eternity4719/furnace">eternity4719/furnace</a> 开发，保留 MIT 许可证
</p>

<p align="center">
  <img alt="Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%2F%2011-0f0d0c?style=flat-square&labelColor=ff6a1a">
  <img alt="MIT" src="https://img.shields.io/badge/license-MIT-0f0d0c?style=flat-square&labelColor=ff6a1a">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2024-0f0d0c?style=flat-square&labelColor=ff6a1a&logo=rust&logoColor=white">
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-0f0d0c?style=flat-square&labelColor=ff6a1a&logo=tauri&logoColor=white">
  <img alt="内网收集" src="https://img.shields.io/badge/%E5%86%85%E7%BD%91%E6%94%B6%E9%9B%86-%E5%8F%AF%E9%80%89-0f0d0c?style=flat-square&labelColor=ff6a1a">
</p>

<p align="center">
  <a href="#关于此版本">企业 IT 管理</a> ·
  <a href="#下载">下载</a> ·
  <a href="#能做什么">能做什么</a> ·
  <a href="#收集端与历史差异">收集端</a> ·
  <a href="#为什么没有总分">为什么没有总分</a> ·
  <a href="docs/benchmarks.md">测试方法</a> ·
  <a href="#从源码构建">从源码构建</a>
</p>

<p align="center">
  <img src="docs/screenshots/overview.png" width="49%" alt="配置总览">
  <img src="docs/screenshots/result.png" width="49%" alt="跑分结果">
</p>

---

## 关于此版本

本项目是 [eternity4719/furnace](https://github.com/eternity4719/furnace) 的二次开发版本，当前代码与发布地址为 [chensnails/furnace-EE](https://github.com/chensnails/furnace-EE)。原作由 eternity4719 创建，本仓库沿用其 MIT 许可证。

**定位：轻量、自托管的企业级 IT 电脑资产与状态管理工具。** 一台内网收集端 + 绿色单文件客户端，就能把分散在各部门的 Windows 电脑纳入统一管理：硬件资产自动盘点、序列号变更追踪、运行状态集中采集，全部数据留在自己的服务器。既是 IT 管理员的资产台账与巡检工具，也是普通用户自查电脑的 util。

在保留配置查看、硬件跑分和本地历史记录的基础上，本版本面向统一管理新增：

- **硬件序列号**：默认开启，采集整机、主板、BIOS、硬盘、内存和显示器序列号；独立页面查看、复制和导出 JSON。
- **网络信息**：网卡连接状态、速率、IP、MAC，以及当前 Wi‑Fi 的 SSID、信道、频率、信号和收发速率；禁用的实体网卡也会采集 MAC。
- **系统清单**：主机名、已安装程序和 Windows 更新补丁记录。
- **收集端**：可选的 Rust + SQLite 内网服务，接收客户端配置与序列号，按序列号版本化并直观呈现零部件更换。
- **便携版与安装版**：便携版双击运行，不设置开机自启；安装版支持静默安装和可选的登录启动。两版关闭窗口后都收进托盘，右键托盘图标选择「退出」才结束程序。
- **配置后上传**：读取 exe 同目录 `furnace-upload.json` 中的收集端地址和上传令牌；打开程序立即上传一次，之后按间隔上报。
- **实时遥测与自适应采样**：每次采样同时读取 CPU、内存、显卡使用率、CPU/GPU/硬盘温度、磁盘、网卡速率和电池充放电功率；默认以 30 秒为基准，按负载与变化幅度在 10～120 秒之间自动调节（活跃时更密、空闲时更疏），实际间隔随数据一起上报。桌面端侧栏提供「刷新」按钮，手动重采硬件配置与序列号一次。
- **无界面探针**：提供 Windows 服务、Linux systemd、macOS launchd 版本，可传入收集端地址和令牌并设置系统启动时运行；支持范围和命令见 [探针部署说明](docs/probe.md)。
- **硬盘健康**：展示分区已用空间；NVMe 读取温度、剩余寿命、通电时间/次数、累计读写、异常断电、数据错误和严重警告，SATA SSD 与机械盘读取 SMART 的通电时间/次数、剩余寿命（SSD）、重映射/待映射/无法校正扇区、异常断电和温度。SATA 直通需要管理员权限，休眠盘保持静默跳过；只展示真正读到的字段，桌面端与服务端展示口径一致。
- **电池功率**：读取当前充电/放电状态与功率（W），桌面端与服务端同口径展示；读不到时显示"—"。
- **一键更新**：两版客户端均可在关于页检查 GitHub Releases；点击一键更新后下载并校验对应版本，退出旧进程、替换并启动新版。收集端在管理端顶栏检查版本，升级在服务器用 Docker Compose 从源码重建镜像。
- **按需提权**：启动时自动检测管理员权限，没有就用 UAC 重新启动自己（参数带 `--elevated`，不会反复弹窗）；用户在弹窗中选择「否」也能继续以普通权限运行，只是 SATA SMART 等受限指标读不到，界面会显示当前权限状态。

## 为什么做这个

对个人来说，想知道一台电脑是什么配置、性能怎么样，本来是几秒钟的事；对企业 IT 来说，要把几十上百台电脑的资产、状态和变更摸清楚，往往得靠表格、微信群和一堆截图。常见的做法要么装一个会弹广告、会顺手装别的软件的全家桶，要么在 CPU-Z、GPU-Z、AIDA64、CrystalDiskMark 之间来回切，要么上一套又贵又重、还要常驻 agent 的商业资产系统。

炉大师走中间路线：把"看得见的配置"和"管得住的资产"做成同一套工具：

- **看配置（个人）**：处理器、主板、内存、显卡、硬盘、显示器、网络、系统、电池、已安装程序和更新补丁，一屏看全，一键复制成文字发群里、发闲鱼。
- **设备标识（资产）**：默认采集整机、主板、BIOS、硬盘、内存和显示器的标识信息，在独立页面查看、复制或导出 JSON；服务端按标识版本化，零部件一换就留下记录。
- **跑分（个人）**：处理器、内存、硬盘、显卡四项，三到五分钟跑完，每项给实测值。
- **统一管理（IT）**：配置内网收集端后自动上报设备清单与实时状态，服务端按设备归档、搜索、筛选、排序、备注、对比版本差异，千台设备也只渲染视口附近卡片。
- **实用工具**：显卡驱动一键直达厂商官网下载页，配置随时复制、导出 JSON、生成分享图。

## 能做什么

### 配置检测

| 类别 | 看得到什么 |
|---|---|
| 处理器 | 型号、核心 / 线程、基础 / 最大频率、L1 / L2 / L3 缓存、指令集（AVX2、AVX-512、SHA…）、插槽 |
| 主板 | 厂商、型号、BIOS 版本和日期 |
| 内存 | 总容量、通道（推测）、每条的容量 / 类型（DDR4 / DDR5）/ 标称速率 / **实际运行速率** / 厂商 / 型号 |
| 显卡 | 型号、显存（按 DXGI 读，超过 4 GB 也准）、驱动版本和日期；NVIDIA / AMD / Intel 一键打开官方驱动下载页 |
| 硬盘 | 型号、容量、SSD / HDD、接口（NVMe / SATA / USB）、健康状态、盘符 |
| 显示器 | 型号（从 EDID 解析）、分辨率、刷新率、尺寸 |
| 网卡 | 连接状态、速率、IP、MAC；Wi-Fi 另显示 SSID、信道、频率、信号和收发速率 |
| 系统 | 版本、功能更新、内部版本号、位数、主机名、安装日期 |
| 已安装程序 | 名称、版本、厂商、安装日期 |
| 系统更新 | 补丁编号、说明、安装日期 |
| 电池 | 名称、设计容量、满充容量、损耗、当前状态、充电功率、放电功率 |

常规配置读不到的显示"未知"，硬盘健康字段只展示真正读到的项。处理器基础频率取 CPUID 0x16，无法可靠读取时留空；最大频率优先取 CPUID 返回值，其次按型号查内置对照表补齐（覆盖常见 Core Ultra / 12–13 代酷睿 / 锐龙 3000–7000），两者都没有就留空。Windows 更新补丁的安装日期优先取标准 CIM 时间，兼容多种区域化写法。电池充放电功率优先按电压×电流计算，读不到时回退系统上报速率。设备标识在独立“标识”页面查看与导出，默认开启采集。配置收集端后，普通配置与设备标识会在启动采集完成后自动同步到指定服务器；未配置时仅在本机显示。上传失败（如开机网络未就绪）不会等一整个刷新周期，按 15 秒 / 60 秒 / 5 分钟退避重试，成功后恢复常规间隔。网卡地址、程序清单和补丁记录遵循同一同步设置。各项并行采集，单项卡住最多等 5 秒，已经返回的结果不会因为等待顺序被丢弃；网卡走系统原生接口采集，不依赖 WMI 属性，Wi‑Fi 补充信息单独限时不影响网卡主体；补丁查询按兼容性逐级降级并以注册表兜底；硬盘优先走存储命名空间，不可用时退回 `Win32_DiskDrive`，内存读不到明细时仍给出系统接口的总容量。

<p align="center">
  <img src="docs/screenshots/detail.png" width="80%" alt="配置详情">
</p>

### 跑分

| 大项 | 子项 | 单位 |
|---|---|---|
| 处理器 | 整数运算、浮点运算 × 单核 / 多核 | 次/秒 |
| 内存 | 读取、写入、拷贝 / 延迟 | GB/s / ns |
| 硬盘 | 顺序读写（1 MiB）、4K 随机读写（单线程 / 8 线程） | MB/s / IOPS |
| 显卡 | 通用计算（FP32 FMA）/ 3D 渲染（1080p 离屏） | GFLOPS / FPS |

- 每项预热后跑 3 轮取中位数，3 轮原始数据都留着
- 硬盘测试绕过系统缓存，测试文件**无论怎么结束都会被删掉**（包括进程被强行结束）
- 随时可以取消，1 秒内停下
- 结果存在本地，可以导出 JSON、保存分享图，历史记录里任选两次逐项对比

每一项具体怎么测，写在 [测试方法说明](docs/benchmarks.md) 里。

跑完一键保存分享图，发群里直接看：

<p align="center">
  <img src="docs/screenshots/share.png" width="80%" alt="分享图">
</p>

<sub>以上截图的数据来自 Ryzen 9 9950X + DDR5-6400 + RTX 4060 Ti + 990 PRO。</sub>

## 为什么没有总分

处理器是"次/秒"，内存是 GB/s，硬盘是 IOPS，显卡是 FPS。把它们各自折算成分数再按某个比例加起来，那个比例怎么定都是拍脑袋：游戏玩家觉得显卡该占一半，剪视频的觉得处理器更要紧，开发者在意硬盘。

所以炉大师**只给实测值**，每一项都标明越高越好还是越低越好。和别的电脑比、和自己上次比，都逐项看涨了多少、跌了多少。

## 收集端与历史差异

收集端是可选的内网服务，也是"统一管理"的中枢：客户端直连你指定的内网地址。它接收全网设备的配置与实时状态，按序列号判断零部件是否更换，并在 Dashboard 中集中呈现设备清单、在线状态、遥测趋势与更换记录——相当于一套自托管的轻量 IT 资产台账。

### 服务端启动

服务端通过 Docker Compose 从源码构建镜像部署（见下节）。首次启动会自动生成并打印全部凭据，无需手工配置：

- `furnace-server.json`：唯一配置来源（监听地址、数据库、客户端上传令牌、管理端用户名和密码），位于容器 `/data` 卷内
- `furnace-upload.json`：客户端上传配置，默认指向 `http://127.0.0.1:8787`
- SQLite 数据库（`furnace-server.db` 及 WAL 配套文件）

首次启动日志会打印客户端上传令牌、管理端用户名和密码；错过日志时可从 `furnace-server.json` 的 `token`、`admin_user`、`admin_password` 字段读取。随后在浏览器打开 `http://服务器地址:8787/`，用管理端用户名和密码登录 Dashboard。`FURNACE_SERVER_TOKEN`、`FURNACE_ADMIN_USER`、`FURNACE_ADMIN_PASSWORD` 环境变量只用于覆盖配置文件，留空即使用自动生成值。监听地址建议设为内网网卡地址，不要直接暴露到公网。

Dashboard 的设备详情会把最新快照中的完整配置分区展示：系统与整机、处理器与缓存/指令集、主板与 BIOS、内存条明细、显卡、磁盘、显示器、网卡与 Wi-Fi、音频、电池、已安装程序、Windows 更新和序列号，并列出采集异常；实时遥测同时显示 CPU、内存（含可用容量）、显卡、电池充放电功率、CPU/GPU/硬盘温度、运行时间、磁盘剩余空间与网络链路速率/累计流量，并标注本次实际采样间隔。“零部件更换”面板把序列号变化整理成更换卡片：零部件类型、名称、旧序列号 → 新序列号与检测时间，一眼看出整机是否换过硬盘、内存、主板等部件；序列号分区默认折叠并带敏感数据提示，完整 JSON 仍可在版本时间线中查看。同一台机器因升级等原因出现新旧两个客户端编号时，服务端按主机名与整机厂商/型号自动合并为一条记录，版本与遥测统一挂到最早创建的编号，避免新出现的临时记录吞并既有历史。管理端界面统一了导航、卡片、表单与表格的间距和配色，突出设备总数、在线数与快照版本等关键指标；设备列表支持搜索、按在线状态/操作系统/部件变更筛选，以及按最近上报、名称、在线状态、版本数、CPU / 内存使用率排序并切换升降序，筛选排序偏好保存在浏览器中；千台设备下只渲染视口附近的卡片，轮询刷新时保持浏览位置；实时状态增加 CPU / 内存仪表条，趋势图补充面积填充与网格线，便于快速判断设备负载。设备详情提供“备注命名”：可为每台设备设置备注名，列表与详情优先显示备注并保留原始主机名，搜索可同时命中备注；备注只保存在收集端，客户端上报与系统主机名保持独立。

### Docker Compose 部署（唯一方式）

在已安装 Git、Docker 和 Docker Compose 的服务器上，执行以下命令下载源码并启动服务。数据库、配置文件与 WAL 文件会持久化到命名卷。

```bash
git clone https://github.com/chensnails/furnace-EE.git
cd furnace-EE
docker compose -f docker/compose.yaml up -d --build
docker compose -f docker/compose.yaml logs furnace-server
```

以后升级时，在 `furnace-EE` 目录执行：

```bash
git pull --ff-only
docker compose -f docker/compose.yaml up -d --build
docker compose -f docker/compose.yaml ps
```

无需 `.env`：首次启动会在卷内自动生成客户端上传令牌和管理端账号密码，并打印到日志。查看完整配置可执行 `docker compose -f docker/compose.yaml exec furnace-server cat /data/furnace-server.json`。需要固定令牌或密码时，把 `docker/.env.example` 复制为仓库根目录的 `.env`（Compose 从执行目录读取），按注释取消对应行并填写即可覆盖自动生成值。

默认监听宿主机的 `8787` 端口，可通过 `.env` 中的 `FURNACE_PORT` 修改；只允许本机访问时把 `FURNACE_BIND` 改为 `127.0.0.1`，局域网访问时保持 `0.0.0.0` 并通过防火墙限制来源。

```powershell
docker compose -f docker/compose.yaml ps
docker compose -f docker/compose.yaml logs -f
docker compose -f docker/compose.yaml down
```

`down` 保留命名卷 `furnace-data`。需要备份时，可使用 SQLite 在线备份，或停服后复制卷中的 `furnace-server.db` 及尚未合并的 `-wal` 文件。

完整的分步教程见 [docs/docker-deploy.md](docs/docker-deploy.md)：环境要求、首次构建、读取凭据、客户端分发、可选环境变量、HTTPS 反向代理、备份恢复、升级与常见问题。

### 客户端配置

服务端首次启动时会在配置文件同目录生成 `furnace-upload.json`，默认收集端地址为 `http://127.0.0.1:8787`（端口跟随 `bind`），令牌与 `furnace-server.json` 中的上传令牌一致：

```json
{
  "server_url": "http://192.168.1.20:8787",
  "token": "与服务端配置相同的上传令牌"
}
```

把该文件放到 `furnace-clinet.exe` 同目录即可。局域网内其他电脑使用时，把 `server_url` 中的 `127.0.0.1` 改成服务端内网地址。配置文件只在缺失时生成，之后修改上传令牌需要重新分发或手动修改。程序也会在数据目录 `%LOCALAPPDATA%\FurnaceAgent` 下查找同名配置作为兜底。

地址和令牌都有效时上传自动开启：打开程序会立即上传一次完整清单，之后上报 CPU、内存、显卡、温度、磁盘、网络与电池遥测：以 `telemetry_interval_seconds`（默认 30 秒）为基准，自适应采样会在 `telemetry_min_interval_seconds`（默认 10 秒）到 `telemetry_max_interval_seconds`（默认 120 秒）之间按负载自动调节，设 `adaptive_sampling: false` 可退回固定间隔；每 6 小时重新上传一次完整硬件与设备标识清单（`inventory_interval_seconds` 调整）。客户端右上角显示当前同步状态，点开可看收集端、最近同步时间与客户端编号。

上传内容覆盖全量详细配置：完整 `HardwareInfo` 与 `SerialInfo`，包括硬件、网卡 IP / MAC、Wi‑Fi、主机名、已安装程序、更新补丁和全部已采集序列号。服务器使用客户端首次运行时生成的稳定编号关联设备。

### 客户端运行与托盘

便携版是单文件程序，不设置开机自启；安装版可选开启登录启动。两版都不安装后台服务；手动启动时会请求一次管理员权限，用于读取 SATA SMART 等受限项：

- 双击运行即打开界面，并在通知区域留下炉大师图标；启动时若当前不是管理员，会弹出 UAC 请求提权，确认后以管理员权限重启；
- 在 UAC 弹窗点「否」不会退出，程序以普通权限继续运行，界面「关于」页会标明当前权限，SATA 健康等指标留空；
- 已配置 `furnace-upload.json` 时，程序启动后立即上传一次清单，之后持续按间隔上报，直到从托盘退出；
- 安装版关于页可选开启登录 Windows 时启动：只为当前用户添加启动项，以普通权限静默驻留托盘；便携版不提供该选项；
- 最小化或点关闭按钮只会把窗口收进托盘，进程继续运行：双击托盘还原窗口，右键菜单只有“打开炉大师”和“退出”；
- 只有托盘菜单的“退出”才真正结束程序：先停上报、再关闭窗口并移除托盘图标；任务管理器结束进程属强制手段，可能丢失最后一次上报；
- 卸载安装版前请在关于页关闭登录启动，再从 Windows 应用列表卸载；便携版退出后删除 exe 即可。如需清理本机数据，可另行删除 `%LOCALAPPDATA%\FurnaceAgent` 和更新缓存 `%LOCALAPPDATA%\FurnaceEE\updates`。

Dashboard 属于服务端部署，请按服务端地址在浏览器中访问。若在 Windows PowerShell 5.1 中看命令行输出有乱码，执行 `chcp 65001` 或改用 Windows Terminal。常用命令：

```text
furnace-clinet            打开界面并在托盘运行
furnace-clinet --tray     只启动托盘（界面进程由托盘唤起）
furnace-clinet version    查看版本
```

“删除设备”会清空该设备的快照与遥测记录；绿色客户端下次打开并上报时会重新建立记录。

### 历史版本与差异

- 版本由零部件序列号驱动：序列号不变时刷新当前版本的硬件内容，序列号变化时生成新版本并记录差异。
- 容量不超过 128 GiB 且能可靠匹配到 USB 磁盘的序列号不参与零部件更换判断；磁盘和序列号仍保留在快照中。接口、容量或对应关系不明时保留比较。
- 自动忽略采集时间、采集耗时、采集错误和无序列号的占位项，并按稳定标识排序数组，保证采集顺序稳定。
- 同一台机器出现新旧两个客户端编号时自动合并：按主机名与整机厂商/型号匹配，把新编号的版本与遥测并入最早创建的编号；合并后同一序列号的重复版本会被折叠。
- Dashboard 的“零部件更换”面板按版本展示更换卡片，直观对比旧序列号与新序列号、部件名称和检测时间。
- Dashboard 任选两个版本进行对比，仅显示序列号相关的新增、移除和变更。
- 可展开任意版本查看完整 JSON，包括序列号，也可一键复制。
- 所有数据存入服务端自己的 SQLite 文件。

### 安全说明

系统只有两类凭据：客户端使用的上传令牌（写入 `furnace-upload.json`），以及 Dashboard 使用的管理端用户名和密码（保存在服务端配置）。登录凭据只用于管理端。请使用足够长的随机令牌和强密码，并限制配置文件访问权限。内网部署只允许可信设备访问；跨不可信网络时使用 HTTPS 反向代理。服务端面向单组织内网收集。

## 隐私

- 资产数据只上传到你指定的收集端，地址来自 `furnace-upload.json`；更新检查和下载连接 GitHub Releases
- 未配置收集端时，硬件、序列号、网卡、程序和补丁数据在本机展示，可主动复制或导出
- 配置收集端后，程序打开期间按自适应间隔上报 CPU、内存、显卡、温度、磁盘、网络、电池等遥测，并定期上传全量详细配置和序列号；关闭程序或从托盘退出后即停止
- 全量配置和序列号上传到该收集端，服务器由你自己部署；跑分历史与分享图只在本机生成
- 服务端历史数据保存在你指定的 SQLite 数据库中，请按设备敏感信息做好备份和访问控制
- 管理员权限仅在手动启动时用于读取 SATA SMART 等受限项；拒绝授权不影响其余功能。安装版的登录启动为可选项，开启后写入当前用户的 Windows 启动项

客户端在主动点击时打开项目主页、显卡官方驱动下载页或 WebView2 下载页。

## 下载

到 [chensnails/furnace-EE Releases](https://github.com/chensnails/furnace-EE/releases) 下载便携版 `furnace-clinet_x.y.z_portable_x64.exe` 或安装版 `furnace-EE_x.y.z_setup_x64.exe`。安装版支持在管理员命令行静默安装：

```powershell
.\furnace-EE_x.y.z_setup_x64.exe /S
```

静默安装目录为 `C:\Program Files (x86)\Furnace EE`。静默安装仍需管理员权限，应从已提权的命令行或部署工具执行。两版无配置文件时均离线运行；把服务端生成的 `furnace-upload.json` 放到程序同目录或 `%LOCALAPPDATA%\FurnaceAgent` 后即可同步。关闭窗口只会收进托盘，右键托盘图标选择“退出”才结束程序。

两版均可在“关于”页检查 GitHub Releases 并点击“一键更新”；程序校验下载文件后退出、替换并重启。请先完成跑分等任务再更新。安装版更新需要管理员权限；SHA-256 校验用于确认文件与同一 GitHub Release 的校验文件一致，不是独立的数字签名。

重复双击程序只会提示“已在运行，请从托盘打开”，不会开出第二个实例。收集端在管理端顶栏检查版本；发现新版本时按提示在服务器部署目录执行 `docker compose -f docker/compose.yaml up -d --build`，从源码重建镜像并重启容器，数据卷不受影响。

**系统要求**：Windows 10 / 11 64 位。界面靠系统的 Microsoft Edge WebView2 运行时显示：Windows 11 自带，大多数 Windows 10 也已经随 Edge 装好了；检测不到时会弹窗提示去微软官网下载。

**"Windows 已保护你的电脑"怎么办**：炉大师没有购买代码签名证书，第一次运行时 SmartScreen 会拦一下。点 **更多信息 → 仍要运行** 即可。不放心的话，先核对校验值：

```powershell
Get-FileHash .\furnace-clinet_x.y.z_x64.exe -Algorithm SHA256
```

输出的值和 Release 里 `SHA256SUMS.txt` 写的一致，就说明文件和这里发布的是同一个。

## 命令行

仓库里还有一个命令行版 `furnace-cli`，调试、批量测试用：

```
furnace-cli info [--json]                 查看硬件配置
furnace-cli bench [cpu memory disk gpu]   跑分(默认全部)
    --disk D:\       硬盘测试位置
    --size 1024      测试文件大小(MB)
    --gpu 0          指定显卡(序号见 --list)
    --quick          快速模式，仅调试用，分数不准
    --json           结果输出 JSON
    --list           列出可测试的硬盘和显卡
```

## 从源码构建

需要：Rust（stable，MSVC 工具链）、Node.js、pnpm、Visual Studio 生成工具（C++ 桌面开发）。

```powershell
cd app
pnpm install
pnpm tauri dev        # 开发模式启动
pnpm tauri build      # 出客户端:..\target\release\furnace-clinet.exe
```

如果不用 Tauri CLI、直接 `cargo build --release -p furnace-app`，默认已启用 `custom-protocol`，会加载打包后的前端资源；需要热更新时用 `pnpm tauri dev` 或加 `--no-default-features`。直接构建前仍需先执行 `pnpm build` 生成 `app\dist`。

服务端部署请按 [Docker 部署文档](docs/docker-deploy.md) 在服务器用 Compose 构建镜像。

构建产物默认写到仓库内的 `target\`（见 `.cargo/config.toml`），可用环境变量 `CARGO_TARGET_DIR` 覆盖。构建并发默认为 6，可用 `CARGO_BUILD_JOBS` 覆盖。

`crates/agent` 作为库由 `furnace-clinet` 统一编译。

提交前的检查（CI 也跑这几条）：

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd app; pnpm build
```

### 目录

| 目录 | 说明 |
|---|---|
| [`crates/hwinfo`](crates/hwinfo) | 读取硬件配置和独立序列号的纯库 |
| [`crates/bench`](crates/bench) | 跑分，纯库 |
| [`crates/protocol`](crates/protocol) | 客户端与服务端共享的上传协议、遥测、序列号指纹与差异计算 |
| [`crates/agent`](crates/agent) | 绿色客户端库：上传循环、配置读取、托盘（由 `furnace-clinet` 统一编译） |
| [`crates/server`](crates/server) | Rust + SQLite 收集端与内网 Dashboard |
| [`docker`](docker) | Dockerfile、Compose 配置与环境变量示例 |
| [`crates/cli`](crates/cli) | 命令行工具 `furnace-cli` |
| [`app/src-tauri`](app/src-tauri) | Tauri 后端，只做胶水 |
| [`app/src`](app/src) | 界面（React + TypeScript + Tailwind） |
| [`docs`](docs) | 测试方法说明 |

技术选型：Tauri 2 用系统自带的 WebView2 显示界面，整个程序只有十几 MB；跑分全部用 Rust 写，避免垃圾回收造成的抖动；显卡测试走 wgpu + DirectX 12。

## 许可证

[MIT](LICENSE)
