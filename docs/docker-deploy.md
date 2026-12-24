# Docker Compose 部署

服务端用于接收后台agnet的数据；Windows 离线便携客户端不连接服务端。

## 首次部署

服务器需要 Git、Docker 和 Docker Compose。执行：

```bash
git clone https://github.com/chensnails/furnace-EE.git
cd furnace-EE
docker compose -f docker/compose.yaml up -d --build
docker compose -f docker/compose.yaml ps
docker compose -f docker/compose.yaml logs furnace-server
```

服务默认监听 8787 端口，首次启动时在容器数据卷生成 `furnace-server.json`、管理员密码、SQLite 数据库与 NMS 主密钥 `nms.key`（权限 0600，用于加密 LibreNMS API 令牌）。查看初始管理账号与密码：

```bash
docker compose -f docker/compose.yaml logs furnace-server
docker compose -f docker/compose.yaml exec furnace-server cat /data/furnace-server.json
```

打开 `http://服务器地址:8787/` 登录，点击“agnet管理”，填写agnet实际可访问的服务器地址，创建单台或通用密钥，选择是否自动更新，然后复制安装命令。命令包含密钥，撤销密钥后对应命令和agnet上报将失效。详情见[agnet文档](probe.md)。

可参考 `docker/.env.example` 配置 `FURNACE_SERVER_TOKEN`、`FURNACE_ADMIN_USER`、`FURNACE_ADMIN_PASSWORD` 环境变量。请妥善保管环境变量、配置文件和数据库；跨不可信网络访问时配置 HTTPS 反向代理。

## 更新与备份

```bash
git pull --ff-only
docker compose -f docker/compose.yaml up -d --build
docker compose -f docker/compose.yaml ps
```

Compose 使用持久化数据卷，重建容器不会删除该卷。备份运行中的 SQLite 数据库：

```bash
docker compose -f docker/compose.yaml exec furnace-server sqlite3 /data/furnace-server.db '.backup /data/furnace-backup.db'
docker compose -f docker/compose.yaml cp furnace-server:/data/furnace-backup.db ./furnace-backup.db
```

如使用网络管理功能，请同时备份数据卷内的 `nms.key`；丢失该文件后已保存的 LibreNMS API 令牌无法解密，需要重新录入。

停止服务但保留数据卷：

```bash
docker compose -f docker/compose.yaml down
```

## 常见问题

- 无法访问管理界面：检查容器状态、端口映射、防火墙和服务端日志。
- agnet无法上报：检查目标机器访问服务端的地址、密钥是否被撤销，以及后台服务日志。
- GitHub 访问受限：agnet安装与启用的自动更新需要访问 GitHub Releases，可按[agnet文档](probe.md)手动部署。
