# Furnace 服务端 Web 前端升级优化方案

适用范围：`crates/server/web`（React 19 + Ant Design 6 + Vite 7），构建产物输出到 `crates/server/static/ant`，由 `crates/server/src/api.rs` 内嵌并提供服务。

现状基线：`src/main.jsx` 875 行单文件、`antd-adapter.jsx` 95 行兼容层、`style.css` 196 行；产物 `app.js` 1,137,557 字节（gzip 约 362 KB）、`app.css` 15 KB（gzip 约 4 KB）。

---

## 一、现状问题诊断（按维度）

### 1. 界面视觉与交互体验

| # | 问题 | 证据 |
|---|---|---|
| 1.1 | 连接状态标签写死为绿色“服务已连接”，轮询失败时仍显示已连接 | `main.jsx:233`，失败在 `main.jsx:114-116` 被静默吞掉 |
| 1.2 | 主题配置多处重复且不一致：四套色板硬编码在 JS，CSS 又写死 `#141820`，`index.html` 固定 `theme-mode="dark"` / `color-scheme: dark` / `theme-color: #15181e`，默认主题却是 `glass`，首屏会闪一下深色再切到玻璃 | `main.jsx:53,199-203`、`style.css:1-5,153-155`、`index.html` |
| 1.3 | 分组/标签徽章用内联 `background` + 固定深色文字 `#10151b`，在浅色主题或用户自选深色上对比度不可控 | `main.jsx:283` |
| 1.4 | 每 30 秒静默轮询也会把 `loading` 置 true，顶部“刷新”按钮周期性闪烁转圈 | `main.jsx:89-91,136` |
| 1.5 | 设备详情无加载骨架：`details` 为空时抽屉正文为空白，`Spin` 只包裹标签内容区，首屏体感“卡住” | `main.jsx:146-153,320,418` |
| 1.6 | 图表能力弱：SVG 固定 800×212，无悬停/点击 tooltip，点数 >48 时不渲染数据点，只支持三处时间刻度，多序列仅靠颜色区分 | `main.jsx:805-845` |
| 1.7 | 设备列表 6 个筛选器 + 搜索堆在一行工具条，窄屏下纵向堆叠成很高一列，缺少“已选筛选条件”汇总与一键清空 | `main.jsx:301-309`、`style.css:172-174` |
| 1.8 | 破坏性确认框给 antd 传了 Semi 风格的 `okButtonProps: { type: 'danger', theme: 'solid' }`，其中 `theme` 对 antd 无效，语义靠适配层兜底 | `main.jsx:37-39` |
| 1.9 | 设置项“数字输入”靠 `document.getElementById(...).value` 读取，不受控且依赖 DOM 顺序 | `main.jsx:613` |

### 2. 页面结构与导航逻辑

| # | 问题 | 证据 |
|---|---|---|
| 2.1 | 手写 hash 路由：`pushState` + `hashchange` 混用；未知 hash（如 `#foo`）不匹配任何页面，内容区直接空白，没有兜底 | `main.jsx:56,139-144,165-166` |
| 2.2 | 打开设备用 `replaceState('#devices')`，设备编号不进入 URL，无法分享/刷新保留/浏览器后退关闭抽屉；详情内 9 个标签页也不在 URL | `main.jsx:166,326` |
| 2.3 | 全部 5 个页面 + 十余个子组件挤在 `main.jsx` 一个文件；`OperationsPage` 单函数约 60 行超长 JSX 压缩在少数几行内，可读性与可维护性差 | `main.jsx:593-652` |
| 2.4 | 运维页挂载即并发请求 10 个接口（摘要、分组、标签、任务、软件、基线、基线结果、保留策略、告警规则、审计），与当前激活标签无关 | `main.jsx:598` |
| 2.5 | 全局 30 秒轮询无论停留在哪个页面，都固定拉取 5 个接口；搜索历史快照的 effect 在非设备页也会触发 | `main.jsx:89-118,122-133` |
| 2.6 | 告警确认逻辑在 `MonitoringPage` 与 `RecordsPage` 中重复实现；`RecordsPage` 为疑似遗留组件 | `main.jsx:687,864` |
| 2.7 | 旧路由别名 `events` 只在初始化/`hashchange` 中映射为 `alerts`，`navigate` 永远写 `alerts`，历史书签可读性不一致 | `main.jsx:56,141` |

### 3. 响应式与移动端适配

| # | 问题 | 证据 |
|---|---|---|
| 3.1 | **≤640px 时顶栏隐藏第 2 个以后的所有控件，包括主题切换、刷新、退出登录**，手机端无法退出或手动刷新 | `style.css:187` |
| 3.2 | ≤640px 侧栏压缩成 56px 图标栏，但只是 CSS 隐藏菜单文字，未启用 antd 的 `collapsed` 模式，没有 tooltip，图标含义靠猜 | `style.css:181-186` |
| 3.3 | 设备表格只在 ≤1180px 用 `nth-child(2)/(5)` 隐藏“系统”“最近上报”两列，依赖列顺序，改列即失效；固定表格布局下窄屏单元格被挤压换行，没有“移动端卡片列表”形态 | `style.css:61-64,157-159` |
| 3.4 | 表格行点击打开详情，触屏上缺少明确的可点击暗示，且易与横向滚动冲突 | `main.jsx:311` |
| 3.5 | 未处理安全区（`env(safe-area-inset-*)`），小号按钮（24px 高）触控目标偏小 | `style.css` 全篇 |
| 3.6 | 图表高度在窄屏仅从 230px 降到 190px，横轴刻度与文字在 320px 宽度下可读性不足 | `style.css:145,179` |

### 4. 性能与加载速度

| # | 问题 | 证据 |
|---|---|---|
| 4.1 | 单包 1.14 MB 未分包，所有页面、全部图标静态导入；无路由级懒加载 | `static/ant/app.js`、`main.jsx:3-12` |
| 4.2 | 服务端 `include_str!` 内嵌静态资源并返回 `Cache-Control: no-cache`，无 ETag/Last-Modified、无 Content-Encoding（无 gzip/brotli）；每次打开都要重新传 1.14 MB 原文 | `api.rs:2050-2090`、`Cargo.toml` 无 `tower-http` 压缩特性 |
| 4.3 | 文件名无内容哈希（固定 `app.js`/`app.css`），无法做长期不可变缓存 | `vite.config.js` |
| 4.4 | 轮询无 `document.hidden` 暂停、无失败退避、无 `AbortController`；请求全部 `cache: 'no-store'` | `main.jsx:73-87,134-138` |
| 4.5 | 搜索每次按键 250ms 防抖后请求 `/api/search`，请求本身不取消（仅忽略结果）；大列表全量渲染，未启用虚拟滚动 | `main.jsx:122-133,311` |
| 4.6 | `DevicesPage` 每次渲染重复计算系统选项、过滤、排序；App 级 16 个 `useState` 导致任意状态变化整棵树重渲染 | `main.jsx:57-71,271-278` |
| 4.7 | 遥测一次最多拉 2000 条样本，SVG 每序列最多 280 点重绘；详情页各标签切换会重复拉快照与变更 | `main.jsx:380,804` |
| 4.8 | 前端开发缺少 Vite 代理配置，本地调试必须重新构建并由 Rust 内嵌，反馈循环长 | `vite.config.js` |

### 5. 可访问性

| # | 问题 | 证据 |
|---|---|---|
| 5.1 | 875 行 JSX 中仅 4 个 `aria-label`、1 个 `aria-hidden`；无 h1、无 `main`/`nav` 地标、无跳转正文链接 | 全文件统计 |
| 5.2 | 标题层级跳跃：页面 h2 直接跳到卡片 h5，登录页从 h3 开始 | `main.jsx:293,300` 等 |
| 5.3 | 详情页标签用 antd `Tabs` 但 CSS 隐藏 `.ant-tabs-content-holder` 并手动渲染内容，ARIA 上是有 tab 无 tabpanel，读屏语义不完整 | `style.css:81`、`main.jsx:417-419` |
| 5.4 | 图表只有 `role="img"` 与 `aria-label={title}`，无数据表/文本摘要；多序列仅颜色区分 | `main.jsx:834` |
| 5.5 | 表格行点击打开设备仅鼠标可用，行无 `tabIndex`/键盘处理；`selected-row` 无 `aria-current` | `main.jsx:311` |
| 5.6 | 表单错误仅以红色文字呈现，缺 `aria-invalid`/`aria-describedby`；登录错误无 `role="alert"` | `main.jsx:259-261` |
| 5.7 | 轮询刷新、告警数量变化等动态信息无 `aria-live` 区域；字体 11px 的 overline/说明文字在玻璃渐变背景上对比度不足 | `style.css:18-19,30` |
| 5.8 | 做得好的部分：`prefers-reduced-motion` 已处理、`lang="zh-CN"`、收藏按钮有 `aria-label`、主题选择有 `aria-label` | `style.css:196`、`main.jsx:284` |

### 6. 组件复用与代码组织

| # | 问题 | 证据 |
|---|---|---|
| 6.1 | `antd-adapter.jsx` 把 antd 包成旧 Semi 风格 API（`visible`、`optionList`、`theme="solid"`、`type="tertiary"`、`Descriptions data`、`Tabs tabList`），两层抽象导致 prop 泄漏与行为不透明（如 `Collapse.Panel` 在 antd 6 已废弃） | `antd-adapter.jsx:14-94` |
| 6.2 | 适配层 `Table` 自带内部页码 state，筛选后数据变少但页码不回到第 1 页，可能落在空白页；`pagination.onChange` 与外部分页状态职责重叠 | `antd-adapter.jsx:58-89` |
| 6.3 | 无 API 模块与通用 hooks：`fetch`、鉴权头、JSON 解析、错误处理散落；`useCallback` 手写轮询/请求取消模式重复 6 次 | `main.jsx:73-153` |
| 6.4 | 仅一个根级 ErrorBoundary，单页渲染异常会整站白屏；无页面级降级 | `main.jsx:41-49` |
| 6.5 | 无 TypeScript、无 ESLint/Prettier、无单测/E2E，`package.json` 仅有 `build` 脚本 | `web/package.json` |
| 6.6 | 构建产物 `static/ant/*` 提交进仓库并 `include_str!` 编入二进制，前端每次发版都要重编 Rust | `api.rs:2063-2088` |

---

## 二、改进目标

| 维度 | 目标（可验收） |
|---|---|
| 视觉与交互 | 单一主题令牌源；首屏无主题闪烁；连接状态真实反映接口可用性；所有异步视图有骨架/空态/错误态三态；图表支持悬停查看与响应式；筛选条件可汇总、可清空 |
| 页面与导航 | URL 可直达任意页面、设备、详情标签；未知路由有 404 兜底；按页面懒加载；运维页按标签加载数据 |
| 响应式 | 320px–1920px 可用；≤768px 顶栏操作收敛到抽屉菜单且**退出/刷新/主题不丢失**；设备列表在窄屏切换为卡片形态；触控目标 ≥ 40px |
| 性能 | 首屏 JS（gzip）≤ 200 KB；重复访问静态资源 0 字节（immutable + hash 文件名）；轮询在隐藏标签页暂停；失败指数退避；列表 >200 行启用虚拟滚动 |
| 可访问性 | 达到 WCAG 2.1 AA 基线：单一 h1、完整地标与跳转链接、键盘可完成全部核心流程、图表有表格替代、对比度 ≥ 4.5:1、动态区域有 `aria-live` |
| 组件与组织 | 单文件 ≤ 300 行；页面/组件/hooks/api/主题分层；直接使用 antd API 并移除兼容层；TS + ESLint + 冒烟测试纳入 CI；前端可独立热更新 |

---

## 三、分阶段实施建议

### P0 —— 正确性与信任度修复（约 1–2 周，改动小、收益立竿见影）

1. **移动端顶栏可达性**：≤768px 将主题、刷新、退出收进 `Dropdown`/`Drawer` 的“更多”菜单，保留连接状态指示；侧栏改用 antd `Sider collapsible` + `Menu` 自带折叠提示，移除依赖 `nth-child` 的隐藏规则。
2. **真实连接状态**：`refresh` 记录 `lastError` 与 `lastSuccessAt`，顶栏标签在“已连接 / 连接异常（重试中）/ 未连接”间切换，失败时给出可点击重试；静默轮询不触发按钮 loading（拆分 `loading` 与 `refreshing`）。
3. **主题无闪烁**：把主题解析（含 `prefers-color-scheme` 默认值）提前到 `index.html` 的内联脚本（CSP 改为 `script-src 'self' 'sha256-...'` 或由服务端注入 `data-theme` 属性），同步更新 `meta[name=color-scheme]` 与 `theme-color`。
4. **路由兜底与深链**：`#/devices/:id?tab=hardware` 形式落地，打开设备 `pushState`，浏览器后退可关闭抽屉；未知路由重定向到设备页并提示；`events → alerts` 统一重定向。
5. **列表分页修正**：筛选/搜索条件变化时重置页码到 1；把分页状态收回页面组件，去掉适配层内部页码。
6. **静态资源传输优化（服务端配合）**：Vite 输出带内容哈希文件名（`app.[hash].js`）；`api.rs` 对 `/ant/*` 返回 `Cache-Control: public, max-age=31536000, immutable`，`index.html` 保持 `no-cache`；启用 `tower-http` 的 `CompressionLayer`（gzip/br 优先，预压缩 `.gz`/`.br` 文件随 `include_bytes!` 内嵌），并补 `ETag`。
7. **清理伪 prop**：移除传给 antd 的 `theme: 'solid'` 等 Semi 残留；`confirmDanger` 统一用 `okButtonProps: { danger: true }`；数字设置改为受控 state。

**预期效果**：手机端恢复完整操作能力；不再出现“显示已连接实际已断”的误导；首屏传输从 1.14 MB 降到约 360 KB（gzip），二次访问静态资源 0 字节；刷新页面不丢当前设备与标签。

### P1 —— 结构拆分与性能（约 2–4 周）

1. **目录分层**：`src/main.jsx`（入口）→ `src/app/App.jsx`、`src/app/routes.jsx`、`src/pages/{Devices,DeviceDetail,Monitoring,Operations,Agents,Identity}/`、`src/components/`（Stat、RecordsTable、LineChart、FilterBar、PageHeader、EmptyState、ErrorState）、`src/hooks/`（`useApi`、`usePolling`、`useAsync`）、`src/lib/api.js`（统一鉴权、超时、Abort、错误归一化）、`src/theme/`。
2. **路由与懒加载**：引入 `react-router-dom`（HashRouter 以兼容静态内嵌），页面级 `React.lazy` + `Suspense` 骨架；vendor 分包（react / antd / icons 分开），图标按需导入。
3. **数据请求策略**：
   - 按页面订阅数据：设备页只轮询 `clients`，告警页只轮询 `alerts/events`，运维页按激活标签懒加载（任务/分组/软件/设置/审计分开）；
   - `usePolling` 支持 `document.visibilitychange` 暂停、请求去重、`AbortController` 取消、失败指数退避（30s→60s→120s 上限）；
   - 列表接口加 `If-None-Match`/ETag 条件请求（服务端配合），无变化返回 304；
   - 搜索使用 `AbortController` 取消上一次请求，结果分页展示而非整表过滤。
4. **渲染优化**：`DevicesPage` 的系统选项、排序过滤全部 `useMemo`；长列表开启 antd `virtual` 与 `scroll.y`；`LineChart` 用 `React.memo` 包裹并在父级稳定 series 引用；把 `App` 的大状态按域拆成 Context 或下沉到页面。
5. **健壮性**：每个路由包一层页面级 ErrorBoundary（带“重试本页/返回设备”），根级保留；为抽屉详情增加 `Skeleton` 占位。
6. **工程化**：`vite.config.js` 增加 `server.proxy` 指向本地 `http://127.0.0.1:8787`；`package.json` 增加 `lint`、`typecheck`、`test`、`build:check`；产物哈希文件名与 P0 的服务端缓存策略配合。

**预期效果**：首屏 JS（gzip）降到 150–200 KB；非当前页面零请求；切换页面秒开；大设备量（1000+）下列表滚动流畅；前端可脱离 Rust 独立调试。

### P2 —— 视觉与交互打磨（约 3–4 周，可与 P1 后半并行）

1. **设计令牌单一来源**：`theme/tokens.ts` 定义 4 套主题（深色/暖灰/玻璃/浅色）及间距、圆角、字号、层级，同时生成 antd `ConfigProvider` token 与 CSS 自定义属性，删除 JS/CSS 两处重复色板；支持“跟随系统”主题。
2. **组件视觉统一**：分组/标签色改为“色板 + 自动前景色”算法（根据亮度选深/浅文字），满足对比度；统一卡片头部（标题 + 描述 + 操作区）为 `PageHeader`/`SectionCard` 组件；清理 `overline` 11px 与说明文字的字号/对比度。
3. **设备中心重做筛选区**：顶部主筛选（搜索 + 状态 + 排序）+ “更多筛选”抽屉（分组、标签、系统、部件变更），已选条件以可移除 Chip 展示并提供“清空筛选”；筛选条件写入 URL query 可分享。
4. **移动端列表形态**：≤768px 设备表切换为卡片列表（名称、在线状态、系统、CPU/内存、最近上报），保留收藏与进入详情；隐藏列的 `nth-child` 规则全部移除，改用响应式列配置或卡片渲染。
5. **图表升级**：优先评估接入 `echarts`/`recharts`（或自研补全）以支持悬停 tooltip、图例开关、十字准星、双轴（延迟/连通率）、断点与时间范围缩放；保留 SVG 轻量实现时至少补 hover 提示与触摸支持；多序列同时用颜色 + 虚线样式 + 点形状区分。
6. **详情页交互**：9 个标签分组为“实时 / 资产 / 历史”三段或侧边锚点导航；设备备注/资产信息合并为“编辑”弹层减少常驻输入框；操作反馈统一（保存成功、失败原因、乐观更新）。
7. **全局反馈体系**：统一的 `Skeleton`、`EmptyState`（含引导操作）、`ErrorState`（含重试）、离线横幅；告警确认、任务创建等长操作展示进行中状态与结果回执。

**预期效果**：视觉一致性与专业度明显提升；窄屏可用性达到可日常巡检水平；用户理解“当前筛选/当前数据/数据是否最新”的成本显著下降。

### P3 —— 可访问性与工程质量（约 2–3 周）

1. **语义与键盘**：每页唯一 `h1`，标题层级连续；`header/nav/main` 地标 + 跳转正文链接；表格行支持 `tabIndex=0` + Enter/Space 打开详情，选中行 `aria-current`；抽屉关闭后焦点归还触发元素；为轮询状态、告警数变化加 `aria-live="polite"`；表单错误加 `aria-invalid`/`aria-describedby` 与 `role="alert"`。
2. **图表可访问**：`LineChart` 下方提供可展开的数据表（时间、各序列值）与文字摘要；系列除颜色外增加纹理/形状区分。
3. **对比度与动效**：全主题跑 axe/对比度检查，修正 tertiary 文字、玻璃背景上的弱对比；保留 `prefers-reduced-motion` 并覆盖抽屉/图表动画。
4. **TypeScript 渐进迁移**：先 `lib/`、`hooks/`、`theme/`，再组件与页面；`strict` 逐步收紧。
5. **测试与 CI**：Vitest 覆盖 `lib/` 纯函数与 hooks；Playwright 冒烟用例覆盖登录、设备筛选、打开详情、告警确认、创建任务、主题切换、移动端视口；CI 增加 `lint + typecheck + test + build`，并设 bundle 体积预算（如 `app.js` gzip > 250 KB 失败）。
6. **移除兼容层**：页面直接使用 antd 组件与 `items` API，删除 `antd-adapter.jsx`；`Collapse.Panel` 等废弃用法清理。

**预期效果**：通过 axe 自动扫描 0 critical/serious 问题；核心流程键盘与读屏可用；后续迭代有回归保护。

---

## 四、优先级汇总与预期收益

| 优先级 | 主题 | 工作量 | 关键收益 |
|---|---|---|---|
| P0 | 正确性、移动端可达、缓存压缩、路由兜底 | 1–2 周 | 首屏流量 −68%（gzip），二次访问 0 字节；消除误导状态与移动端功能缺失 |
| P1 | 拆分模块、路由懒加载、轮询与渲染优化 | 2–4 周 | 首屏 JS ≤ 200 KB gzip；无效请求大幅减少；代码可维护性提升 |
| P2 | 设计令牌、筛选体验、移动卡片、图表交互 | 3–4 周 | 体验一致性与可读性提升，窄屏可完成日常巡检 |
| P3 | 可访问性、TS、测试与 CI | 2–3 周 | 无障碍达标，具备持续回归保障 |

## 五、关键风险与注意事项

- 静态资源当前经 `include_str!` 编译进二进制，启用哈希文件名后需要同步调整 `api.rs` 路由与 `include_str!`/`include_bytes!` 路径（或改为构建期生成路由表），发布流程需一并更新。
- 前端 CSP 目前为 `script-src 'self'`，若用内联脚本消除主题闪烁，需改用 `sha256-` 哈希白名单或由服务端渲染 `data-theme`，不可放宽为 `unsafe-inline`。
- 引入路由库和图表库会增加依赖体积，需配合按需导入与分包，纳入体积预算检查。
- 轮询策略调整需与后端接口能力对齐（如 ETag 支持、按页面的聚合接口），建议 P1 与后端同学共同评估 `/api/clients` 等大响应是否拆分分页或增量字段。
- 现有 `static/ant` 产物提交在仓库中，切换为构建产物管理后需明确 `.gitignore` 与发布脚本，避免旧产物误用。

## 六、实施进度（2026-12-16）

P0–P3 已全部落地并通过验证：

- **P0**：`build.rs` 扫描 `static/ant` 生成内嵌资源表（ETag/内容类型）；`/ant/{*path}` 按哈希文件返回 `immutable` 长缓存、其余 `no-cache`，支持 ETag 304 与 gzip/br 压缩；`public/theme-init.js` 在 `<head>` 同步恢复主题；手写路由对未知路径兜底重定向并提示。
- **P1**：拆分 `app/ pages/ components/ hooks/ lib/ theme/`；页面 `React.lazy` + `Suspense`；按页面 `DATA_NEEDS` 轮询并支持可见性暂停、失败退避；请求支持 `AbortController`；vendor 分包（react / antd 含图标 / 其他）；`LineChart` `React.memo`。
- **P2**：主题令牌集中在 `src/theme/tokens.ts` 并写入 CSS 变量（后续按需求收敛为暗黑/浅色两套主题，旧 glass/warm/system 偏好回退暗黑）；筛选状态同步 URL 且提供 Chip 与高级筛选 Drawer；窄屏设备卡片列表；图表悬停十字线与触摸提示；详情信息条只读 + 编辑弹层；antd 原生组件替换适配层，`Toast` 绑定 `App.useApp().message`。
- **P3**：跳过链接、`h1`/`h2` 层级、表格行键盘可达与 `aria-current`、轮询/告警/连接状态 `aria-live`、表单 `aria-invalid`/`role=alert`；`LineChart` 增加虚线/形状区分、可展开数据表与读屏摘要；主题补充 `textSecondary` 提高辅助文字对比度；`prefers-reduced-motion` 覆盖抽屉/弹层/图表动画；`tsconfig.json` 启用 `strict` 并覆盖 `lib/hooks/theme`；新增 `eslint.config.js`、`scripts/check-bundle.mjs` 与 `pnpm lint/typecheck/test/build:check/verify` 脚本；CI 增加服务端前端 `pnpm verify`（lint + typecheck + vitest + 构建与体积预算）。

验证结果：`pnpm verify` 全部通过（ESLint 0 问题、`tsc --noEmit` 0 错误、Vitest 7 文件 29 用例通过、入口 `app.*.js` 9.43 KB gzip、全部 JS 373.18 KB gzip、CSS 4.68 KB gzip）；`cargo fmt --all --check` 通过；`cargo test -p furnace-server` 64 passed（1 ignored）。

### 补充完成项（2026-12-16 第二轮）
- **路由**：接入 `react-router-dom` 的 `HashRouter`，`useHashRoute` 复用原 `lib/router` 解析逻辑，保持深链与历史书签兼容。
- **数据层**：`useServerData` / `useThemePreference` / `useHashRoute` 抽出，`App.jsx` 降到约 240 行；`/api/clients`、`/api/alerts`、`/api/events`、`/api/admin/groups`、`/api/admin/tags` 支持 ETag，前端 `api` 客户端带 `If-None-Match` 并在 304 时复用缓存。
- **长列表**：`DataTable`/`RecordsTable` 支持 `virtual` 虚拟滚动，软件清单超过 200 行时启用。
- **图表与详情**：`LineChart` 图例可点击隐藏/显示序列；设备详情 9 个标签按“实时 / 资产 / 历史”三段分组（`Segmented`）。
- **可访问性与主题**：修复登录页未包裹 `ConfigProvider` 导致的默认主题问题；暗黑主题主按钮改深色文字、`overline` 与选中菜单提升对比度；`Tag color="grey"` 改为 antd 原生 `default`；触控设备控件最小高度 40px；修复设备行按钮可访问名称。
- **测试与 CI**：新增 `playwright.config.js` 与 `tests/e2e/smoke.spec.js`（登录、筛选、详情、告警确认、创建任务、主题切换、移动端视口、axe 扫描），CI 增加 `pnpm test:e2e`；Vitest 仅收集 `src/**/*.test.*`。

### 第三轮收口（2026-12-16）
- **TypeScript**：`components/`、`pages/`、`app/` 全部迁移为 `.tsx`，`tsc --noEmit` 覆盖整个前端；迁移过程中修正了 antd 无效/弃用属性（`Button type="danger"/"secondary"`、`Tag size`、`Text size`、`Tabs type="button"`、`Descriptions align` 等），对这些真实缺陷做了代码级修复。当前 `strict` 保持开启，`noImplicitAny` 暂设为 false 作为渐进收紧的中间态。
- **图表**：`LineChart` 支持 `secondary` 右轴序列（右轴刻度按独立量纲计算）与“全部 / 近 60 / 近 20”时间缩放；网络统计页将连通率与延迟合并为双轴图。
- **布局**：设备详情的“实时 / 资产 / 历史”分段控件改为独立一行，修复与标签页挤在同一行造成的错位。
- 验证：`pnpm verify`（TS 0 错误、Vitest 33 用例、bundle 预算）、`pnpm test:e2e`（6 通过，axe 0 critical/serious）均通过；线上再次部署后无头浏览器确认详情布局正常、控制台 0 报错。

仍保留的差距：首屏含 vendor 的 JS 合计 gzip 约 389 KB（入口业务约 9.5 KB），未达到原方案“首屏 JS ≤200 KB”的口径；`noImplicitAny` 尚未重新开启。
