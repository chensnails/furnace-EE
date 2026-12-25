# 炉大师 Furnace EE

从 1.0.0 开始，项目分为三个独立部分：Windows 离线便携客户端、后台agnet和 Docker 部署的服务端。当前聚焦 Windows agnet，Linux 和 macOS 版本暂停开发及发布。

服务端管理界面按四大子系统组织：桌面运维系统、资产系统、IP 管理系统与网络管理系统，均内置在同一 Rust 服务与 SQLite 数据库中，共享管理端登录鉴权与只读 API 令牌。桌面运维、资产与 IP 三个子系统通过服务端联动层打通：设备-资产关联、设备-IP 绑定与联动异常统一对账，设备详情、资产查询与 IP 台账互相展示关联视图，顶栏支持跨系统全局搜索；联动异常提供全局处置页，虚拟/隧道网卡地址不参与 IP 冲突判定。网络管理系统对接已有 LibreNMS 采集与告警引擎，同步设备、端口、LLDP 链路、FDB 地址表与告警只读快照，并提供资产/IPAM 关联、终端接入端口定位与统一中文门户。

项目文档：[API 说明](docs/api-reference.md) · [程序说明](docs/program-guide.md) · [子系统关系与联动产品文档](docs/subsystem-relations.md) · [agnet 文档](docs/probe.md) · [Docker 部署说明](docs/docker-deploy.md)

## Windows 离线便携客户端

从 [GitHub Releases](https://github.com/chensnails/furnace-EE/releases) 下载 `furnace-clinet_1.0.4_portable_x64.exe`，可复制到 U 盘后在 Windows x64 上直接运行。程序查看硬件配置、序列号并提供跑分，不需要安装或配置文件，不上报数据、不检查更新，也不设置开机自启或驻留托盘；关闭窗口即退出。

启动时会请求管理员权限，用于读取部分受限硬件信息；拒绝后仍可运行，个别指标可能无法读取。界面依赖系统中的 WebView2 Runtime。跑分历史优先写入程序旁的 `furnace-data/history`，目录不可写时回退到用户的应用数据目录；导出文件由用户主动生成。

## Windows agnet

agnet是独立的 Windows x64 无界面后台服务，负责采集并向服务端同步；安装命令、密钥和可选自动更新策略由服务端管理界面生成。未实现或无法读取的字段留空。详见[agnet文档](docs/probe.md)。 实时显卡使用率来自 Windows GPU Engine 计数器；CPU/GPU 温度需可用的 OpenHardwareMonitor WMI 温度传感器，电池功率依赖系统与驱动支持，读取不到时显示未知。 1.0.5 及更旧版本的自动更新程序存在服务重启故障，需先通过服务端生成的安装命令手动升级到 1.0.6；之后可按密钥策略自动更新。

## Docker Compose 服务端

在已安装 Git、Docker 和 Docker Compose 的服务器执行：

```bash
git clone https://github.com/chensnails/furnace-EE.git
cd furnace-EE
docker compose -f docker/compose.yaml up -d --build
docker compose -f docker/compose.yaml logs furnace-server
```

首次启动会生成服务端配置和管理员密码，并写入持久化数据卷；日志显示初始管理凭据。打开 `http://服务器地址:8787/` 登录，进入“agnet管理”创建单台密钥或通用密钥，复制对应系统的安装命令。安装命令含有密钥，请谨慎分发。agnet数据由服务端保存和展示，包括设备搜索、快照、遥测和零部件更换记录。已识别为 USB 且容量不超过 128 GiB 的磁盘不计入零部件更换。

服务端优先使用已记录的 agnet 编号。新编号上报时，整机序列号、主板序列号或系统 UUID 需要与名称恰为“以太网 / Ethernet / WLAN / Wi-Fi”的有效网卡 MAC 共同匹配，得分达到阈值且没有标识冲突或多个候选，才会自动关联既有设备。带编号的网卡（如“以太网 2”“WLAN 2”）不参与设备识别，主机名与型号只作辅助。自动关联保留历史快照，并记录编号映射与评分。证据不足时保留独立设备。

设备详情中的“网络统计”按最近一天、七天、三十天展示上报在线率、上传下载流量估算和服务器 Ping 成功率。在线率以服务器实际运行的监测时段为分母、最近两分钟内收到上报为在线；统计从此功能启用后开始，服务器停机及更早时间为未知，不推断旧数据。流量根据采样速率和有效间隔估算，缺失样本不按零计。Ping 每轮使用最近 24 小时内上报的私有 IPv4 地址，最多 512 台，设备禁用 ICMP、网络隔离或 IP 变化都可能影响结果；本地 Ping 工具错误不会计为失败。

管理员可在“疑似重复”中对照最新快照的相同及冲突标识，选择保留的设备并确认合并，也可在“已确认的合并”撤销；判定为不同设备后该组合不会重复提示，可随时撤销该判定。合并期间的快照和遥测按来源记录，撤销时拆回；原有 agnet 密钥绑定保持不变。已参与尚未撤销的人工合并的设备需要先撤销，再进行下一次合并。候选检查最多比较最近 1000 台设备并显示最多 200 组，达到上限时界面会提示。

服务端内置网络管理（NMS）LibreNMS 集成模式：在“网络管理 → 接入设置”填写 LibreNMS 根地址与只读 API 令牌，服务端按周期同步设备、端口、LLDP 链路、FDB 地址表与活动告警快照，自动关联资产序列号与 IPAM 备注并支持人工关联；实时端口速率/利用率/错包按需从 LibreNMS 读取，历史 RRD 趋势与告警规则仍在 LibreNMS 维护，可一键深链跳转。在“接入定位”中按终端 IP、MAC、主机名或使用人即可查询其接入的交换机端口、具体使用人及证据链（多端口时默认仅显示最佳接入端口），设备详情也可反查端口下学习到的终端。在「告警与对账」中合并查看网络与终端告警、降噪后的 Down 端口清单与资产台账差异，并按需读取上联口实时利用率 TopN。API 令牌使用数据卷内的 `nms.key` 加密保存且接口不回传明文，备份数据库时请一并备份 `nms.key`。

更新已部署的服务端：

```bash
git pull --ff-only
docker compose -f docker/compose.yaml up -d --build
docker compose -f docker/compose.yaml ps
```

数据卷不会因重建容器而删除。备份、配置和排查方法见 [Docker 部署文档](docs/docker-deploy.md)。

## 开发与构建

安装 Rust（版本见 `rust-toolchain.toml`）、Node.js、pnpm 和 Windows 构建工具，然后执行：

```powershell
pnpm --dir app install --frozen-lockfile
pnpm --dir app build
cargo build --release -p furnace-app
cargo test --workspace --locked
```

客户端产物为 `target/release/furnace-clinet.exe`。服务端通过 Docker Compose 构建；agnet构建方法见[agnet文档](docs/probe.md)。

项目基于 [eternity4719/furnace](https://github.com/eternity4719/furnace) 开发，采用 MIT 许可证。
