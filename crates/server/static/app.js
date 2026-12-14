"use strict";

(() => {
  const SESSION_KEY = "furnace-server.credentials";
  const DEVICE_VIEW_KEY = "furnace-server.device-view";
  const THEME_KEY = "furnace-server.theme";
  const DEVICE_VIEW_DEFAULTS = { status: "all", os: "all", change: "all", sort: "recent", dir: "desc" };
  const ONLINE_WINDOW_MS = 120000;
  // Device list virtualization. Keep in sync with --device-row in styles.css.
  let DEVICE_ROW = 138;
  let compactDevices = false;
  const DEVICE_OVERSCAN = 4;
  const byId = (id) => document.getElementById(id);
  const loginView = byId("login-view");
  const dashboardView = byId("dashboard-view");
  const loginForm = byId("login-form");
  const usernameInput = byId("username-input");
  const passwordInput = byId("password-input");
  const loginButton = byId("login-button");
  const loginError = byId("login-error");
  const deviceList = byId("device-list");
  const deviceSearch = byId("device-search");
  const statusFilter = byId("device-status-filter");
  const osFilter = byId("device-os-filter");
  const changeFilter = byId("device-change-filter");
  const sortSelect = byId("device-sort");
  const sortDirButton = byId("device-sort-dir");
  const filterResetButton = byId("device-filter-reset");
  const listMessage = byId("list-message");
  const emptyState = byId("empty-state");
  const deviceDetail = byId("device-detail");
  const snapshotList = byId("snapshot-list");
  const compareButton = byId("compare-button");
  const comparisonSection = byId("comparison-section");
  const changesList = byId("changes-list");
  const partsStatus = byId("parts-status");
  const partsSummary = byId("parts-summary");
  const partsList = byId("parts-list");
  const jsonDialog = byId("json-dialog");
  const jsonContent = byId("json-content");
  const copyStatus = byId("copy-status");
  const deleteDialog = byId("delete-dialog");
  const deleteButton = byId("delete-button");
  const noteDialog = byId("note-dialog");
  const noteButton = byId("note-button");
  const noteInput = byId("note-input");
  const noteError = byId("note-error");
  const toast = byId("toast");
  const serverUpdateButton = byId("server-update-button");
  const updateStatus = byId("update-status");
  const workspace = document.querySelector("main.workspace");
  const pageHost = byId("page-host");
  const pageDialogs = ["identity-dialog", "probe-dialog", "event-center-dialog", "operations-dialog"];
  for (const id of pageDialogs) { const page=byId(id); page.classList.add("workspace-page"); page.hidden=true; pageHost.append(page); }
  function showDashboardPage() {
    pageHost.hidden=true; workspace.hidden=false;
    for (const id of pageDialogs) byId(id).hidden=true;
    document.querySelectorAll(".side-nav-item").forEach(node=>node.classList.toggle("active", node.id === "dashboard-nav-button"));
    byId("nav-current").textContent = "资产总览";
    history.replaceState({page:"dashboard"}, "", "#devices");
  }
  function showPage(id, navId) {
    workspace.hidden=true; pageHost.hidden=false;
    for (const pageId of pageDialogs) byId(pageId).hidden=pageId!==id;
    document.querySelectorAll(".side-nav-item").forEach(node=>node.classList.toggle("active", node.id === navId));
    const labels={"identity-dialog":"身份","event-center-dialog":"告警","operations-dialog":"运维","probe-dialog":"节点"};
    byId("nav-current").textContent = labels[id] || "企业资产";
    history.replaceState({page:id}, "", `#${id.replace("-dialog", "")}`);
    pageHost.scrollIntoView({block:"start"});
  }

  let credentials = readCredentials();
  let deviceView = readDeviceView();
  let clients = [];
  let currentClientId = null;
  let currentClient = null;
  let snapshots = [];
  let selectedSnapshots = [];
  let currentJson = "";
  let toastTimer = null;
  let detailsRequest = 0;
  let telemetryRequest = 0;
  let hardwareRequest = 0;
  let deleteTarget = null;
  let noteTarget = null;
  let pollTimer = null;
  let filteredClients = [];
  let deviceWindow = null;
  let deviceScrollFrame = 0;
  let serverUpdateInfo = null;
  let searchTimer = null;
  let searchRequest = 0;
  let snapshotMatches = new Set();
  let latestSnapshotMatches = new Set();
  let detailTab = "live";
  const FAVORITES_KEY = "furnace-server.favorites";
  const RECENT_KEY = "furnace-server.recent";
  const savedIds = (key) => { try { return JSON.parse(localStorage.getItem(key) || "[]").filter(v => typeof v === "string"); } catch { return []; } };
  let favorites = new Set(savedIds(FAVORITES_KEY));
  let recents = savedIds(RECENT_KEY);
  let clientsRefreshRequest = 0;
  const saveIds = (key, values) => { try { localStorage.setItem(key, JSON.stringify(values)); } catch {} };
  function rememberClient(id) { recents=[id,...recents.filter(v=>v!==id)].slice(0,8); saveIds(RECENT_KEY,recents); }
  async function loadDashboardWorkbench() {
    const alerts=byId("dashboard-alerts"), events=byId("dashboard-events"); if(!alerts||!events)return;
    try { const [a,e]=await Promise.all([api("/api/alerts"),api("/api/events")]); clear(alerts);clear(events); for(const item of (a.alerts||[]).slice(0,4)) alerts.append(compactEventRow(item.kind,alertNames[item.kind]||item.kind,item.name,item.updated_at,item.client_id)); if(!(a.alerts||[]).length)alerts.append(element("p","muted small","当前没有待处理风险")); for(const item of (e.events||[]).slice(0,4))events.append(compactEventRow(item.kind,eventLabel(item.kind),item.name,item.occurred_at,item.client_id)); if(!(e.events||[]).length)events.append(element("p","muted small","暂无最近动态")); } catch { alerts.textContent="暂时无法读取风险信息"; }
  }

  const alertNames = { offline: "设备离线", disk_low: "磁盘空间不足", ping_server: "无法连接服务器", ping_gateway: "无法连接默认网关", ping_internet: "无法连接 news.qq.com" };
  function eventLabel(kind) { if (kind === "online") return "设备恢复在线"; if (kind === "offline") return "设备离线"; if (kind.startsWith("alert_")) { const cleared=kind.endsWith("_cleared"); const name=kind.slice(6, cleared ? -8 : undefined); return `${alertNames[name] || name}告警${cleared ? "恢复" : "触发"}`; } return alertNames[kind] || kind; }
  function eventType(kind) { if (kind === "online" || kind.endsWith("_cleared")) return ["恢复","recovered"]; if (kind === "offline" || kind === "alert_offline") return ["离线","offline"]; if (kind.includes("disk")) return ["磁盘","disk"]; if (kind.includes("ping")) return ["网络","network"]; return ["告警","alert"]; }
  function compactEventRow(kind, title, name, at, clientId) { const [type,tone]=eventType(kind); const row=element("button",`compact-event-row ${tone}`,""); row.type="button"; row.append(element("span",`event-type-tag ${tone}`,type),element("strong","compact-event-title",title),element("span","compact-event-device",name),element("time","compact-event-time",formatTime(at))); if(clientId) row.addEventListener("click",()=>{showDashboardPage();selectClient(clientId);}); return row; }
  async function loadEventCenter() {
    const alerts = byId("active-alerts"), events = byId("all-events"); clear(alerts); clear(events);
    alerts.append(element("p", "muted small", "正在读取…")); events.append(element("p", "muted small", "正在读取…"));
    try {
      const [alertData, eventData] = await Promise.all([api("/api/alerts"), api("/api/events")]);
      clear(alerts); clear(events);
      if (!alertData.alerts.length) alerts.append(element("p", "muted small", "当前没有告警"));
      for (const alert of alertData.alerts) alerts.append(compactEventRow(alert.kind,alertNames[alert.kind] || alert.kind,alert.name,alert.updated_at,alert.client_id));
      const filter=byId("event-center-filter").value;
      const list=eventData.events.filter((event) => filter === "all" || (filter === "alert" ? event.kind.startsWith("alert_") : event.kind === filter));
      if (!list.length) events.append(element("p", "muted small", "暂无符合条件的事件"));
      for (const event of list) events.append(compactEventRow(event.kind,eventLabel(event.kind),event.name,event.occurred_at,event.client_id));
    } catch (error) { clear(alerts); clear(events); alerts.append(element("p", "error-text", error.message)); }
  }

  function selectDetailTab(name, focus = false) {
    if (!["live", "hardware", "serials", "parts", "network", "events", "history"].includes(name)) return;
    detailTab = name;
    if (name === "network" && currentClientId) loadNetworkStats(currentClientId);
    if (name === "events" && currentClientId) void loadDeviceEvents(currentClientId);
    for (const tab of ["live", "hardware", "serials", "parts", "network", "events", "history"]) {
      const selected = tab === name;
      const button = byId(`detail-tab-${tab}`);
      button.setAttribute("aria-selected", String(selected));
      button.tabIndex = selected ? 0 : -1;
      byId(`detail-page-${tab}`).hidden = !selected;
      if (selected && focus) button.focus();
    }
  }

  async function loadDeviceEvents(id) {
    const container = byId("device-events-content");
    const errorsContainer = byId("agent-errors-content");
    clear(container);
    clear(errorsContainer);
    container.append(element("p", "muted small", "正在读取事件…"));
    try {
      const data = await api(`/api/clients/${encodeURIComponent(id)}/events`);
      if (id !== currentClientId || detailTab !== "events") return;
      clear(container);
      const filter = byId("device-event-filter").value;
      const events = (data.events || []).filter((event) => filter === "all" || event.kind === filter);
      if (!events.length) { container.append(element("p", "muted small", "暂无符合条件的事件")); return; }
      for (const event of events) {
        const row=element("div", "network-stat-chart");
        row.append(element("strong", "", eventLabel(event.kind)), element("p", "muted small", formatTime(event.occurred_at)));
        container.append(row);
      }
      const errors = await api(`/api/clients/${encodeURIComponent(id)}/agent-errors`);
      if (id !== currentClientId || detailTab !== "events") return;
      if (!errors.errors.length) errorsContainer.append(element("p", "muted small", "暂无 agnet 上报的错误"));
      for (const message of errors.errors) errorsContainer.append(element("p", "error-text small", message));
    } catch (error) { if (id === currentClientId && detailTab === "events") { clear(container); container.append(element("p", "error-text", error.message)); } }
  }

  byId("device-event-filter").addEventListener("change", () => {
    if (currentClientId && detailTab === "events") void loadDeviceEvents(currentClientId);
  });
  byId("event-center-button").addEventListener("click", () => { showPage("event-center-dialog", "event-center-button"); void loadEventCenter(); });
  byId("open-alerts-from-dashboard").addEventListener("click", () => { showPage("event-center-dialog", "event-center-button"); void loadEventCenter(); });
  byId("close-event-center").addEventListener("click", showDashboardPage);
  byId("event-center-filter").addEventListener("change", () => void loadEventCenter());

  class AuthError extends Error {}

  const themes = ["furnace", "github", "glass"];
  const themeNames = { furnace: "炉火暗色", github: "GitHub 暗色", glass: "玻璃效果" };
  function setTheme(theme) {
    const current = themes.includes(theme) ? theme : "glass";
    document.documentElement.dataset.theme = current;
    const button = byId("theme-button");
    button.textContent = `主题：${themeNames[current]}`;
    button.title = `当前${themeNames[current]}，点击切换主题`;
    button.setAttribute("aria-label", button.title);
    button.removeAttribute("aria-pressed");
    try { localStorage.setItem(THEME_KEY, current); } catch { /* retain current session theme */ }
  }
  let savedTheme = "glass";
  try { savedTheme = localStorage.getItem(THEME_KEY) || savedTheme; } catch { /* use default */ }
  setTheme(savedTheme);
  byId("theme-button").addEventListener("click", () => {
    const index = themes.indexOf(document.documentElement.dataset.theme);
    setTheme(themes[(index + 1) % themes.length]);
  });

  function readCredentials() {
    try { return sessionStorage.getItem(SESSION_KEY) || ""; } catch { return ""; }
  }

  function saveCredentials(value) {
    try {
      if (value) sessionStorage.setItem(SESSION_KEY, value);
      else sessionStorage.removeItem(SESSION_KEY);
    } catch { /* The in-memory credentials still work for this page. */ }
  }

  function readDeviceView() {
    const view = { ...DEVICE_VIEW_DEFAULTS };
    try {
      const saved = JSON.parse(localStorage.getItem(DEVICE_VIEW_KEY) || "{}");
      const allowed = {
        status: ["all", "online", "offline"],
        os: ["all", "Windows", "Linux", "macOS", "Android", "其他"],
        change: ["all", "changed", "unchanged"],
        sort: ["recent", "name", "online", "snapshots", "cpu", "memory"],
        dir: ["asc", "desc"],
      };
      for (const [key, values] of Object.entries(allowed)) {
        if (values.includes(saved[key])) view[key] = saved[key];
      }
    } catch { /* 本地偏好损坏时回退到默认值 */ }
    return view;
  }

  function saveDeviceView() {
    try { localStorage.setItem(DEVICE_VIEW_KEY, JSON.stringify(deviceView)); } catch { /* 隐私模式下忽略 */ }
  }

  function syncDeviceControls() {
    statusFilter.value = deviceView.status;
    osFilter.value = deviceView.os;
    changeFilter.value = deviceView.change;
    sortSelect.value = deviceView.sort;
    const asc = deviceView.dir === "asc";
    sortDirButton.textContent = asc ? "↑" : "↓";
    sortDirButton.title = asc ? "当前升序，点击切换降序" : "当前降序，点击切换升序";
    sortDirButton.setAttribute("aria-label", sortDirButton.title);
  }

  function encodeCredentials(username, password) {
    const bytes = new TextEncoder().encode(`${username}:${password}`);
    let binary = "";
    for (const byte of bytes) binary += String.fromCharCode(byte);
    return btoa(binary);
  }

  function element(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function clear(node) {
    node.replaceChildren();
  }

  async function api(path, options = {}) {
    if (!credentials) throw new AuthError("请先登录");
    const headers = new Headers(options.headers || {});
    headers.set("Authorization", `Basic ${credentials}`);
    let response;
    try {
      response = await fetch(path, { ...options, headers, cache: "no-store" });
    } catch {
      throw new Error("无法连接收集端，请检查网络或服务状态");
    }
    if (response.status === 401) {
      logout("登录已失效，请重新输入用户名和密码");
      throw new AuthError("登录已失效");
    }
    let data;
    try { data = await response.json(); } catch { throw new Error("服务端返回了无法解析的响应"); }
    if (!response.ok) throw new Error(data.error || `请求失败（HTTP ${response.status}）`);
    return data;
  }

  function showToast(message) {
    toast.textContent = message;
    toast.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toast.hidden = true; }, 4200);
  }

  function setConnection(online) {
    const status = byId("connection-status");
    status.classList.toggle("offline", !online);
    status.replaceChildren(element("i"), document.createTextNode(online ? "已连接" : "连接异常"));
  }

  async function checkServerUpdate({ silent = false } = {}) {
    if (!credentials) return;
    serverUpdateButton.disabled = true;
    if (!silent) updateStatus.textContent = "检查中…";
    try {
      const data = await api("/api/update/check");
      serverUpdateInfo = data;
      const composeMode = data.method === "docker-compose" || data.supported === false;
      updateStatus.textContent = data.update_available
        ? `可更新 v${data.latest_version}${composeMode ? " · Compose" : ""}`
        : `v${data.current_version}`;
      serverUpdateButton.textContent = data.update_available
        ? (composeMode ? `更新方式 v${data.latest_version}` : `一键更新 v${data.latest_version}`)
        : "已是最新";
      serverUpdateButton.title = composeMode ? "查看 Docker Compose 升级命令" : "从 GitHub Releases 更新收集端";
      serverUpdateButton.classList.toggle("update-available", Boolean(data.update_available));
      if (!silent) showToast(data.update_available ? `发现新版本 v${data.latest_version}` : "已是最新版本");
    } catch (error) {
      if (error instanceof AuthError) return;
      updateStatus.textContent = "更新检查失败";
      serverUpdateButton.textContent = "重新检查";
      serverUpdateButton.classList.remove("update-available");
      if (!silent) showToast(error.message);
    } finally {
      serverUpdateButton.disabled = false;
    }
  }

  async function waitForServer() {
    for (let attempt = 0; attempt < 30; attempt += 1) {
      await new Promise((resolve) => setTimeout(resolve, 1000));
      try {
        const response = await fetch("/api/health", { cache: "no-store" });
        if (response.ok) {
          showToast("收集端已恢复，页面即将刷新");
          setTimeout(() => window.location.reload(), 800);
          return;
        }
      } catch { /* 更新期间连接中断属于预期情况 */ }
    }
    updateStatus.textContent = "恢复超时";
    showToast("服务恢复超时，请手动刷新页面");
  }

  async function installServerUpdate() {
    serverUpdateButton.disabled = true;
    serverUpdateButton.textContent = "正在更新…";
    updateStatus.textContent = "正在更新…";
    try {
      await api("/api/admin/update/install", { method: "POST" });
      showToast("收集端更新已开始，正在等待服务恢复…");
    } catch (error) {
      if (error instanceof AuthError) return;
      // 替换二进制时旧连接会断开，这种错误是预期内的
      if (!error.message.includes("无法连接")) showToast(error.message);
    } finally {
      serverUpdateButton.disabled = false;
      await waitForServer();
    }
  }

  function onServerUpdateClick() {
    if (serverUpdateInfo?.update_available) {
      if (serverUpdateInfo.method === "docker-compose" || serverUpdateInfo.supported === false) {
        showToast(serverUpdateInfo.command || "在服务器源码目录执行：\ngit pull --ff-only\ndocker compose -f docker/compose.yaml up -d --build");
        return;
      }
      void installServerUpdate();
    } else void checkServerUpdate();
  }

  function showDashboard() {
    loginView.hidden = true;
    dashboardView.hidden = false;
    setConnection(true);
    void checkServerUpdate({ silent: true });
  }

  function showLogin(message = "") {
    stopPolling();
    clearTimeout(searchTimer);
    searchRequest += 1;
    snapshotMatches = new Set();
    latestSnapshotMatches = new Set();
    credentials = "";
    saveCredentials("");
    dashboardView.hidden = true;
    loginView.hidden = false;
    loginError.textContent = message;
    loginError.hidden = !message;
    loginButton.disabled = false;
    loginButton.textContent = "进入控制台";
    usernameInput.value = "";
    passwordInput.value = "";
    clients = [];
    currentClientId = null;
    currentClient = null;
    telemetryRequest += 1;
    detailsRequest += 1;
    hardwareRequest += 1;
    serverUpdateInfo = null;
    updateStatus.textContent = "版本 —";
    serverUpdateButton.textContent = "检查更新";
    serverUpdateButton.classList.remove("update-available");
    if (jsonDialog.open) jsonDialog.close();
    if (deleteDialog.open) deleteDialog.close();
    usernameInput.focus();
  }

  function logout(message = "") {
    showLogin(message);
    if (message) showToast(message);
  }

  function stopPolling() {
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  function startPolling() {
    stopPolling();
    pollTimer = setInterval(() => { void refreshLive(); }, 10000);
  }

  async function refreshLive() {
    if (document.hidden || dashboardView.hidden) return;
    await loadClients(currentClientId, { silent: true });
    if (currentClientId) await loadTelemetry(currentClientId);
  }

  async function loadClients(preferredId = currentClientId, { silent = false } = {}) {
    const requestId = ++clientsRefreshRequest;
    const previousOrder = filteredClients.map((client) => client.client_id);
    if (!silent) listMessage.textContent = "正在读取设备…";
    byId("refresh-button").disabled = !silent;
    try {
      const data = await api("/api/clients");
      if (requestId !== clientsRefreshRequest) return;
      clients = Array.isArray(data.clients) ? data.clients : [];
      void api("/api/admin/operations/summary").then(summary => {
        const copy=byId("overview-copy");
        if (copy) copy.textContent=`健康评分 ${summary.health_score}/100 · ${summary.endpoints.online}/${summary.endpoints.probes} 台 agnet 在线 · ${summary.alerts.active} 条活动告警`;
      }).catch(() => {});
      if (deviceSearch.value.trim()) scheduleSnapshotSearch();
      setConnection(true);
      renderClients({ preserveOrder: silent, previousOrder });
      void loadDashboardWorkbench();
      if (preferredId && clients.some((client) => client.client_id === preferredId)) {
        currentClientId = preferredId;
        if (silent && currentClient && currentClient.client_id === preferredId) {
          const refreshed = clients.find((client) => client.client_id === preferredId);
          if (refreshed) { currentClient = refreshed; renderDeviceSummary(refreshed); }
        }
        if (!silent) await loadDetails(preferredId);
      } else if (!clients.some((client) => client.client_id === currentClientId)) {
        currentClientId = null;
        currentClient = null;
        showEmptyDetail();
      }
    } catch (error) {
      if (error instanceof AuthError) return;
      if (!silent) {
        setConnection(false);
        listMessage.textContent = error.message;
        showToast(error.message);
      }
    } finally {
      byId("refresh-button").disabled = false;
    }
  }

  function osGroup(name) {
    const value = String(name || "").toLocaleLowerCase();
    if (!value) return "其他";
    if (value.includes("windows")) return "Windows";
    if (value.includes("android")) return "Android";
    if (value.includes("mac os") || value.includes("macos") || value.includes("darwin")) return "macOS";
    if (value.includes("linux")) return "Linux";
    return "其他";
  }

  function syncOsOptions() {
    const present = [...new Set(clients.map((client) => osGroup(client.os_name)))];
    const groups = ["Windows", "Linux", "macOS", "Android", "其他"].filter((group) => present.includes(group));
    const current = [...osFilter.options].map((option) => option.value).filter((value) => value !== "all");
    if (groups.length === current.length && groups.every((group, index) => group === current[index])) return;
    const allOption = element("option", "", "全部");
    allOption.value = "all";
    osFilter.replaceChildren(allOption);
    for (const group of groups) {
      const option = element("option", "", group);
      option.value = group;
      osFilter.append(option);
    }
    if (deviceView.os !== "all" && !groups.includes(deviceView.os)) {
      deviceView.os = "all";
      saveDeviceView();
    }
    osFilter.value = deviceView.os;
  }

  function displayName(client) {
    return client.note || client.hostname || "未知主机";
  }

  function timeValue(stamp) {
    const time = new Date(stamp).getTime();
    return Number.isNaN(time) ? 0 : time;
  }

  function compareClients(a, b) {
    const factor = deviceView.dir === "asc" ? 1 : -1;
    let diff = 0;
    switch (deviceView.sort) {
      case "name":
        diff = displayName(a).localeCompare(displayName(b), "zh-CN", { numeric: true, sensitivity: "base" });
        break;
      case "online":
        diff = Number(isOnline(a)) - Number(isOnline(b));
        if (diff === 0) diff = timeValue(a.last_seen) - timeValue(b.last_seen);
        break;
      case "snapshots":
        diff = (Number(a.snapshot_count) || 0) - (Number(b.snapshot_count) || 0);
        break;
      case "cpu":
      case "memory": {
        const metricKey = deviceView.sort === "cpu" ? "cpu_percent" : "memory_percent";
        // Number(null) === 0，必须先看原始值，否则未上报遥测会被当成 0%
        const firstValue = a[metricKey];
        const secondValue = b[metricKey];
        const firstValid = firstValue !== null && firstValue !== undefined && firstValue !== "" && Number.isFinite(Number(firstValue)) && Number(firstValue) >= 0;
        const secondValid = secondValue !== null && secondValue !== undefined && secondValue !== "" && Number.isFinite(Number(secondValue)) && Number(secondValue) >= 0;
        // 未上报遥测的设备始终排在末尾，不随升降序翻转
        if (firstValid !== secondValid) return firstValid ? -1 : 1;
        diff = firstValid ? Number(firstValue) - Number(secondValue) : 0;
        break;
      }
      default:
        diff = timeValue(a.last_seen) - timeValue(b.last_seen);
    }
    if (diff !== 0) return diff * factor;
    return String(a.client_id).localeCompare(String(b.client_id), "zh-CN");
  }

  function renderClients({ resetScroll = false, preserveOrder = false, previousOrder = [] } = {}) {
    syncOsOptions();
    const query = deviceSearch.value.trim().toLocaleLowerCase();
    const compactQuery = query.replace(/[\s:-]/g, "");
    const currentMatches = new Set();
    const filtered = clients.filter((client) => {
      const fields = [
        client.client_id,
        client.note,
        client.hostname,
        client.manufacturer,
        client.model,
        client.os_name,
        ...(client.ip_addresses || []),
        ...(client.mac_addresses || []),
      ]
        .filter(Boolean)
        .map((field) => String(field).toLocaleLowerCase());
      const currentMatch = fields.join(" ").includes(query)
        // MAC 常见 AA:BB:CC 与 aa-bb-cc 两种写法，去掉分隔符再比一次
        || (compactQuery !== "" && fields.join("").replace(/[\s:-]/g, "").includes(compactQuery));
      if (currentMatch) currentMatches.add(client.client_id);
      const matchesSearch = currentMatch || snapshotMatches.has(client.client_id);
      if (!matchesSearch) return false;
      if (deviceView.status === "online" && !isOnline(client)) return false;
      if (deviceView.status === "offline" && isOnline(client)) return false;
      if (deviceView.os !== "all" && osGroup(client.os_name) !== deviceView.os) return false;
      const changes = Number(client.part_change_versions) || 0;
      if (deviceView.change === "changed" && changes <= 0) return false;
      if (deviceView.change === "unchanged" && changes > 0) return false;
      return true;
    });
    const priorOrder = preserveOrder ? new Map(previousOrder.map((id, index) => [id, index])) : null;
    filtered.sort((a, b) => {
      if (preserveOrder) {
        const first = priorOrder.get(a.client_id) ?? Number.MAX_SAFE_INTEGER;
        const second = priorOrder.get(b.client_id) ?? Number.MAX_SAFE_INTEGER;
        if (first !== second) return first - second;
      }
      const favoriteOrder = Number(favorites.has(b.client_id)) - Number(favorites.has(a.client_id));
      if (!preserveOrder && !query && favoriteOrder) return favoriteOrder;
      if (query) {
        const rank = (client) => currentMatches.has(client.client_id) || latestSnapshotMatches.has(client.client_id) ? 0 : 1;
        const difference = rank(a) - rank(b);
        if (difference) return difference;
      }
      return compareClients(a, b);
    });
    const onlineCount = clients.filter(isOnline).length;
    byId("device-count").textContent = String(clients.length);
    byId("probe-count").textContent = String(clients.filter((client) => client.client_kind === "probe").length);
    byId("online-count").textContent = String(onlineCount);
    byId("snapshot-count").textContent = String(clients.reduce((total, client) => total + (Number(client.snapshot_count) || 0), 0));
    byId("attention-offline-count").textContent = String(clients.length - onlineCount);
    byId("attention-changed-count").textContent = String(clients.filter((client) => Number(client.part_change_versions) > 0).length);
    byId("overview-copy").textContent = clients.length
      ? `共 ${clients.length} 台设备 · 数据仅存储于内网收集端`
      : "尚无设备上报，请在 agnet 管理中生成安装命令。";
    const filteredActive = Boolean(query) || deviceView.status !== "all" || deviceView.os !== "all" || deviceView.change !== "all";
    listMessage.textContent = filteredActive
      ? `找到 ${filtered.length} / ${clients.length} 台设备`
      : `${clients.length} 台设备 · 在线 ${onlineCount} 台`;

    filteredClients = filtered;
    deviceWindow = null;
    clear(deviceList);
    if (resetScroll) deviceList.scrollTop = 0;
    if (!filtered.length) {
      if (clients.length) deviceList.append(element("p", "muted small", "没有符合条件的设备。"));
      return;
    }
    const spacer = element("div", "device-virtual-spacer");
    spacer.style.height = `${filtered.length * DEVICE_ROW}px`;
    deviceWindow = element("div", "device-virtual-window");
    deviceList.append(spacer, deviceWindow);
    renderDeviceWindow();
  }

  /** 只渲染可视区附近的设备卡片，设备数量增长时 DOM 节点数保持恒定。 */
  function renderDeviceWindow() {
    if (!deviceWindow) return;
    const scrollTop = deviceList.scrollTop;
    const viewport = Math.max(deviceList.clientHeight, 320);
    const start = Math.max(0, Math.floor(scrollTop / DEVICE_ROW) - DEVICE_OVERSCAN);
    const end = Math.min(filteredClients.length, Math.ceil((scrollTop + viewport) / DEVICE_ROW) + DEVICE_OVERSCAN);
    clear(deviceWindow);
    for (let index = start; index < end; index += 1) {
      deviceWindow.append(createDeviceCard(filteredClients[index]));
    }
    deviceWindow.style.transform = `translateY(${start * DEVICE_ROW}px)`;
  }

  function createDeviceCard(client) {
    const online = isOnline(client);
    const card = element("button", `device-card${client.client_id === currentClientId ? " active" : ""}${online ? " is-online" : ""}`);
    card.type = "button";
    card.dataset.clientId = client.client_id;
    card.setAttribute("aria-pressed", String(client.client_id === currentClientId));
    const top = element("div", "device-card-top");
    const badges = element("div", "device-card-badges");
    badges.append(element("span", "badge", `${client.snapshot_count || 0} 个版本`));
    if (Number(client.part_change_versions) > 0) {
      badges.append(element("span", "badge hw-change-badge", `${client.part_change_versions} 次部件更换`));
    }
    const nameLine = element("strong");
    nameLine.append(document.createTextNode(client.note || client.hostname || "未知主机"));
    if (client.note) nameLine.append(element("em", "note-flag", "备注"));
    top.append(nameLine, badges);
    const machineParts = [client.manufacturer, client.model].filter(Boolean);
    if (client.note) machineParts.unshift(`主机 ${client.hostname || "未知"}`);
    const machine = machineParts.join(" ") || "整机信息未知";
    const clientLabel = client.client_kind === "probe" ? "agnet" : "客户端";
    card.append(top, element("p", "", machine), element("p", "", `${client.os_name || "系统未知"} · ${clientLabel} ${client.app_version || "未知"} · ${formatTime(client.last_seen)}`));
    // IP 会随 DHCP 变，展示最近一次采样值，便于确认搜索命中的是哪台
    const rawIps = client.ip_addresses || [];
    const primaryIp = rawIps.find((ip) => ip.includes(".")) || rawIps[0];
    const primaryMac = (client.mac_addresses || [])[0];
    const addressLine = [primaryIp && `IP ${primaryIp}`, primaryMac && `MAC ${primaryMac}`].filter(Boolean).join(" · ");
    if (addressLine) card.append(element("p", "muted small", addressLine));
    const live = hasTelemetry(client)
      ? `CPU ${formatPercent(client.cpu_percent)} · 内存 ${formatPercent(client.memory_percent)} · ${relativeTime(client.telemetry_at)}`
      : "尚无实时遥测";
    card.append(element("p", "live-mini", live));
    card.addEventListener("click", () => selectClient(client.client_id));
    return card;
  }

  function hasTelemetry(client) {
    return Boolean(client && client.telemetry_at);
  }

  function isOnline(client) {
    const stamp = client && (client.telemetry_at || client.last_seen);
    if (!stamp) return false;
    const time = new Date(stamp).getTime();
    return !Number.isNaN(time) && Date.now() - time <= ONLINE_WINDOW_MS;
  }

  async function selectClient(id) {
    if (id === currentClientId) return;
    currentClientId = id;
    rememberClient(id);
    renderClients();
    await loadDetails(id);
  }

  async function loadDetails(id) {
    const requestId = ++detailsRequest;
    emptyState.hidden = true;
    deviceDetail.hidden = false;
    byId("detail-hostname").textContent = "正在读取…";
    byId("detail-machine").textContent = "";
    byId("detail-id").textContent = id;
    byId("nav-current").textContent = "正在读取…";
    byId("detail-count").textContent = "";
    deleteButton.hidden = true;
    noteButton.hidden = true;
    clear(byId("device-meta"));
    clear(snapshotList);
    clearDetail();
    clearTelemetry("正在读取遥测…");
    clearHardware("正在读取硬件快照…");
    try {
      const data = await api(`/api/clients/${encodeURIComponent(id)}`);
      if (requestId !== detailsRequest || currentClientId !== id) return;
      renderDetails(data);
      if (data.client.client_kind === "probe") void loadAgnetStatus(id);
      loadNetworkStats(id);
      await Promise.all([loadTelemetry(id), loadHardware(id)]);
    } catch (error) {
      if (error instanceof AuthError || requestId !== detailsRequest) return;
      byId("detail-hostname").textContent = "读取失败";
      byId("detail-machine").textContent = error.message;
      showToast(error.message);
    }
  }

  function renderDetails(data) {
    const client = data.client;
    currentClient = client;
    snapshots = Array.isArray(data.snapshots) ? data.snapshots : [];
    selectedSnapshots = [];
    const displayName = client.note || client.hostname || "未知主机";
    byId("detail-hostname").textContent = displayName;
    byId("nav-current").textContent = displayName;
    const machineParts = [client.manufacturer, client.model].filter(Boolean);
    if (client.note) machineParts.push(`原名 ${client.hostname || "未知主机"}`);
    byId("detail-machine").textContent = machineParts.join(" ") || "整机信息未知";
    byId("detail-count").textContent = `${snapshots.length} 个版本`;
    renderDeviceSummary(client);
    deleteButton.hidden = !currentClient;
    deleteButton.title = "删除设备及其全部历史记录";
    noteButton.hidden = !currentClient;
    noteButton.title = "为设备设置备注名，不改变原始主机名";
    const favoriteButton=byId("favorite-button"); favoriteButton.hidden=!currentClient; favoriteButton.textContent=favorites.has(client.client_id)?"已收藏":"收藏";
    selectDetailTab(detailTab);
    renderSnapshots();
  }

  async function loadAgnetStatus(id) {
    try {
      const result = await api(`/api/clients/${encodeURIComponent(id)}/agnet-status`);
      if (id !== currentClientId) return;
      const wrapper = element("div");
      wrapper.append(element("dt", "", "节点自诊断"), element("dd", "", `${result.service || "服务未知"} · 自动更新${result.auto_update == null ? "未知" : result.auto_update ? "已开启" : "已关闭"} · 最近错误 ${result.recent_error_count ?? "—"}`));
      byId("device-meta").append(wrapper);
    } catch (_) { /* The rest of the device detail remains usable. */ }
  }

  function renderDeviceSummary(client) {
    const online = isOnline(client);
    byId("device-health-summary").textContent = `${online ? "● 在线" : "● 离线"}  ·  ${client.client_kind === "probe" ? "agnet" : "客户端"} ${client.app_version || "版本未知"}  ·  ${client.telemetry_at ? `最后遥测 ${relativeTime(client.telemetry_at)}` : "暂无遥测"}  ·  ${Number(client.part_change_versions) ? "存在部件变更" : "未发现部件变更"}`;
    const status = byId("detail-status");
    status.textContent = online ? "● 在线" : "● 离线";
    status.classList.toggle("is-online", online);
    const meta = byId("device-meta");
    clear(meta);
    const ip = (client.ip_addresses || []).find((value) => value.includes(".")) || (client.ip_addresses || [])[0];
    const telemetryAge = client.telemetry_at ? Date.now() - Date.parse(client.telemetry_at) : NaN;
    const agnetState = !client.telemetry_at ? "尚无遥测上报" : !Number.isFinite(telemetryAge) ? "上报时间无效" : telemetryAge <= 120000 ? "上报正常" : "遥测已中断";
    const rows = [
      ["操作系统", client.os_name || "未知"],
      [client.client_kind === "probe" ? "agnet 版本" : "客户端版本", client.app_version || "未知"],
      ["IP 地址", ip || "未采集"],
      ["CPU / 内存", `${formatPercent(client.cpu_percent)} / ${formatPercent(client.memory_percent)}`],
      ["最后上报", client.last_seen ? relativeTime(client.last_seen) : "未上报"],
      ["遥测状态", client.telemetry_at ? relativeTime(client.telemetry_at) : "未上报"],
      ["部件更换", Number(client.part_change_versions) > 0 ? `${client.part_change_versions} 个版本有变更` : "未检测到"],
      ["设备标识", client.client_id],
    ];
    if (client.client_kind === "probe") rows.splice(2, 0, ["agnet 状态", agnetState]);
    for (const [label, value] of rows) {
      const wrapper = element("div");
      wrapper.append(element("dt", "", label), element("dd", "", value));
      meta.append(wrapper);
    }
  }

  function showEmptyDetail() {
    clearDetail();
    clearTelemetry("尚无遥测");
    clearHardware("尚无硬件快照");
    deleteButton.hidden = true;
    byId("nav-current").textContent = "全部设备";
    emptyState.hidden = false;
    deviceDetail.hidden = true;
  }

  function clearDetail() {
    clear(snapshotList);
    snapshots = [];
    selectedSnapshots = [];
    comparisonSection.hidden = true;
    clear(changesList);
    compareButton.disabled = true;
  }

  function clearTelemetry(message) {
    telemetryRequest += 1;
    byId("telemetry-age").textContent = "尚无遥测";
    const empty = byId("telemetry-empty");
    empty.textContent = message;
    empty.hidden = false;
    byId("telemetry-live").hidden = true;
    byId("live-disks").replaceChildren();
    byId("live-network").replaceChildren();
    byId("cpu-line").setAttribute("d", "");
    byId("memory-line").setAttribute("d", "");
    byId("cpu-area").setAttribute("d", "");
    byId("memory-area").setAttribute("d", "");
    clearMeter("cpu-meter");
    clearMeter("memory-meter");
    byId("legend-cpu").textContent = "—";
    byId("legend-memory").textContent = "—";
    for (const id of ["live-gpu", "live-gpu-extra", "live-battery", "live-battery-extra"]) {
      byId(id).textContent = "—";
    }
    for (const id of ["chart-time-start", "chart-time-mid", "chart-time-end"]) {
      byId(id).textContent = "—";
    }
  }

  async function loadTelemetry(id) {
    const requestId = ++telemetryRequest;
    try {
      const data = await api(`/api/clients/${encodeURIComponent(id)}/telemetry?limit=120`);
      if (requestId !== telemetryRequest || currentClientId !== id) return;
      renderTelemetry(data);
    } catch (error) {
      if (error instanceof AuthError || requestId !== telemetryRequest) return;
      byId("telemetry-age").textContent = "遥测读取失败";
      const empty = byId("telemetry-empty");
      empty.textContent = error.message;
      empty.hidden = false;
      byId("telemetry-live").hidden = true;
    }
  }

  function renderTelemetry(data) {
    const latest = data.latest;
    const samples = Array.isArray(data.samples) ? data.samples : [];
    if (!latest || !latest.payload) {
      clearTelemetry("该设备尚未上报遥测。在设备上打开炉大师客户端后会在此显示 CPU、内存、显卡、磁盘、网络、温度与电池状态。");
      return;
    }
    const payload = latest.payload;
    byId("telemetry-empty").hidden = true;
    byId("telemetry-live").hidden = false;
    const sampling = Number(payload.sampling_interval_seconds);
    byId("telemetry-age").textContent = `${relativeTime(latest.received_at)}采集${
      Number.isFinite(sampling) && sampling > 0 ? ` · 每 ${sampling}s 自适应` : ""
    }`;
    byId("live-cpu").textContent = formatPercent(payload.cpu.usage_percent);
    byId("live-cpu-extra").textContent = `${payload.cpu.logical_cores || "—"} 核 · ${formatTemp(payload.temperatures?.cpu_celsius)}`;
    byId("live-memory").textContent = formatPercent(payload.memory.usage_percent);
    byId("live-memory-extra").textContent = `${formatBytes(payload.memory.used_bytes)} / ${formatBytes(payload.memory.total_bytes)} · 可用 ${formatBytes(payload.memory.available_bytes)}`;

    const gpus = Array.isArray(payload.gpus) ? payload.gpus : [];
    const gpu = gpus.find((item) => Number.isFinite(Number(item.usage_percent))) ?? gpus[0];
    byId("live-gpu").textContent = gpu ? formatPercent(gpu.usage_percent) : "—";
    byId("live-gpu-extra").textContent = gpu
      ? `${gpu.name || "GPU"} · ${formatTemp(payload.temperatures?.gpu_celsius ?? gpu.temperature_celsius)}`
      : "—";

    const battery = payload.battery;
    const batteryState = battery?.state === "charging" ? "充电中"
      : battery?.state === "discharging" ? "放电中"
      : battery?.state === "idle" ? "未充放电" : "—";
    const batteryPower = Number(battery?.charge_power_w) > 0
      ? battery.charge_power_w
      : Number(battery?.discharge_power_w) > 0
        ? battery.discharge_power_w
        : null;
    byId("live-battery").textContent = battery?.charge_percent != null && Number.isFinite(Number(battery.charge_percent))
      ? formatPercent(battery.charge_percent)
      : batteryState;
    byId("live-battery-extra").textContent = `${batteryState} · ${formatWatts(batteryPower)}`;

    byId("live-uptime").textContent = formatUptime(payload.uptime_seconds);
    byId("live-agent").textContent = `服务 ${payload.agent_version || "版本未知"}`;
    byId("legend-cpu").textContent = formatPercent(payload.cpu.usage_percent);
    byId("legend-memory").textContent = formatPercent(payload.memory.usage_percent);
    setMeter("cpu-meter", payload.cpu.usage_percent);
    setMeter("memory-meter", payload.memory.usage_percent);

    const cpuPath = chartPath(samples, (sample) => sample.payload?.cpu?.usage_percent);
    const memoryPath = chartPath(samples, (sample) => sample.payload?.memory?.usage_percent);
    byId("cpu-line").setAttribute("d", cpuPath);
    byId("memory-line").setAttribute("d", memoryPath);
    byId("cpu-area").setAttribute("d", areaPath(cpuPath));
    byId("memory-area").setAttribute("d", areaPath(memoryPath));
    byId("chart-range").textContent = samples.length
      ? `最近 ${samples.length} 次采样 · ${formatTime(samples[0].received_at)} 起`
      : "暂无趋势数据";

    const times = samples.map((sample) => sample.received_at).filter(Boolean);
    const clock = (index) => (times[index] ? formatClock(times[index]) : "—");
    byId("chart-time-start").textContent = clock(0);
    byId("chart-time-mid").textContent = clock(Math.floor((times.length - 1) / 2));
    byId("chart-time-end").textContent = clock(times.length - 1);

    const disks = byId("live-disks");
    clear(disks);
    if (!Array.isArray(payload.disks) || !payload.disks.length) {
      disks.append(element("p", "muted small", "无固定磁盘数据"));
    } else {
      for (const disk of payload.disks) {
        const row = element("div", "live-row");
        const diskTemp = formatTemp(payload.temperatures?.disk_celsius);
        row.append(
          element("span", "", `${disk.mount} · ${formatPercent(disk.usage_percent)}${diskTemp !== "—" ? ` · ${diskTemp}` : ""}`),
          element("span", "", `剩余 ${formatBytes(disk.free_bytes)} / ${formatBytes(disk.total_bytes)}`),
        );
        disks.append(row);
      }
    }

    const network = byId("live-network");
    clear(network);
    const interfaces = Array.isArray(payload.network) ? payload.network : [];
    if (!interfaces.length) {
      network.append(element("p", "muted small", "暂无网络流量数据；请确认 agnet 已更新并且设备已上报。"));
    } else {
      for (const item of interfaces) {
        const row = element("div", "live-row net-row");
        const info = element("div", "net-info");
        info.append(element("span", "", item.name || `接口 ${item.interface_index}`));
        const details = [];
        const link = formatLinkSpeed(item.link_speed_bps);
        if (link) details.push(`链路 ${link}`);
        if (Number.isFinite(Number(item.received_bytes_total))) details.push(`累计 ↓ ${formatBytes(item.received_bytes_total)}`);
        if (Number.isFinite(Number(item.sent_bytes_total))) details.push(`↑ ${formatBytes(item.sent_bytes_total)}`);
        if (details.length) info.append(element("small", "", details.join(" · ")));
        row.append(
          info,
          element("span", "net-rate", `↓ ${formatRate(item.receive_bytes_per_second)} · ↑ ${formatRate(item.send_bytes_per_second)}`),
        );
        network.append(row);
      }
    }
  }

  function formatHardwareValue(value) {
    if (value === null || value === undefined || value === "") return "未知";
    return String(value);
  }

  function hardwareField(label, value) {
    const wrapper = element("div", "hw-field");
    wrapper.append(element("dt", "", label), element("dd", "", formatHardwareValue(value)));
    return wrapper;
  }

  function hardwareGrid(rows) {
    const grid = element("dl", "hw-grid");
    for (const [label, value] of rows) {
      if (value === undefined) continue;
      grid.append(hardwareField(label, value));
    }
    return grid;
  }

  function hardwareTags(label, values) {
    const wrap = element("div", "hw-tags");
    if (label) wrap.append(element("span", "hw-tag-label", label));
    let count = 0;
    for (const value of values) {
      if (!value) continue;
      wrap.append(element("span", "hw-tag", String(value)));
      count += 1;
    }
    wrap.hidden = count === 0 && !label;
    return wrap;
  }

  function hardwareTable(headers, rows) {
    const wrap = element("div", "hw-table-wrap");
    const table = element("table", "hw-table");
    const head = element("thead");
    const headRow = element("tr");
    for (const label of headers) headRow.append(element("th", "", label));
    head.append(headRow);
    const body = element("tbody");
    for (const row of rows) {
      const tr = element("tr");
      for (const cell of row) {
        tr.append(element("td", "", cell === null || cell === undefined || cell === "" ? "—" : String(cell)));
      }
      body.append(tr);
    }
    table.append(head, body);
    wrap.append(table);
    return wrap;
  }

  function hardwareCard(title, { badge, open = true, body, changes } = {}) {
    const details = element("details", "hw-card");
    details.open = open;
    const history = Array.isArray(changes) ? changes : [];
    const summary = element("summary", "hw-card-head");
    summary.append(element("span", "hw-card-title", title));
    if (badge) summary.append(element("span", "badge", String(badge)));
    if (history.length) {
      const latest = history.reduce((acc, item) => (String(item.uploaded_at) > String(acc.uploaded_at) ? item : acc), history[0]);
      const changeBadge = element("span", "badge hw-change-badge", `${history.length} 处变更`);
      changeBadge.title = `最近变化：${formatTime(latest.uploaded_at)}`;
      summary.append(changeBadge);
    }
    details.append(summary);
    if (body || history.length) {
      const container = element("div", "hw-card-body");
      if (body) container.append(body);
      if (history.length) container.append(changeHistoryPanel(history));
      details.append(container);
    }
    return details;
  }

  const CHANGE_KIND_LABELS = { added: "新增", removed: "移除", changed: "变更" };
  const FIELD_LABELS = {
    hostname: "主机名", name: "名称", version: "版本", publisher: "发布者", installed_on: "安装日期",
    model: "型号", size_bytes: "容量", capacity_bytes: "容量", total_bytes: "总容量", vram_bytes: "显存",
    bus: "接口", media: "介质", health: "健康", letters: "盘符", serial: "序列号",
    kind: "类型", rated_mts: "标称速率", configured_mts: "实际速率", part_number: "型号",
    manufacturer: "厂商", vendor: "厂商", refresh_hz: "刷新率", diagonal_inch: "尺寸", primary: "主显示器",
    width: "宽度", height: "高度", driver_version: "驱动版本", driver_date: "驱动日期",
    mac_address: "MAC 地址", ip_addresses: "IP 地址", speed_mbps: "连接速率", connected: "连接状态",
    wifi: "Wi-Fi", ssid: "SSID", channel: "信道", frequency_mhz: "频率", signal_percent: "信号",
    rx_mbps: "接收速率", tx_mbps: "发送速率", description: "说明", id: "编号",
    cores: "核心数", threads: "线程数", base_mhz: "基准频率", max_mhz: "最高频率", socket: "插槽",
    caches: "缓存", features: "指令集", level: "级别", size_kb: "大小", count: "数量",
    product: "型号", bios_vendor: "BIOS 厂商", bios_version: "BIOS 版本", bios_date: "BIOS 日期",
    display_version: "功能更新版本", build: "系统内部版本", arch: "系统架构", install_date: "系统安装日期",
    channels: "通道", design_mwh: "设计容量", full_mwh: "满充容量", wear_percent: "损耗",
    partitions: "分区空间", health_detail: "硬盘健康", letter: "盘符", free_bytes: "剩余空间",
    power_on_hours: "通电时间", power_cycles: "通电次数", written_bytes: "累计写入", read_bytes: "累计读取",
    life_left_percent: "剩余寿命", unsafe_shutdowns: "异常断电", media_errors: "数据错误",
    critical_warning: "严重警告", manufactured: "生产日期", source: "健康来源",
    reallocated_sectors: "重映射扇区", pending_sectors: "待映射扇区",
    uncorrectable_sectors: "无法校正扇区", temperature_celsius: "当前温度",
  };
  const SECTION_LABELS = {
    os: "系统", computer: "整机", cpu: "处理器", motherboard: "主板", memory: "内存",
    modules: "内存条", gpus: "显卡", disks: "磁盘", displays: "显示器", network: "网络",
    audio: "音频", battery: "电池", installed_programs: "已安装程序", hotfixes: "Windows 更新",
    serials: "序列号", collected_at: "采集时间", elapsed_ms: "采集耗时", errors: "采集异常",
  };

  function describeChange(change) {
    const kind = ["added", "removed", "changed"].includes(change.kind) ? change.kind : "changed";
    const segments = String(change.path || "").split(".").filter(Boolean);
    const root = segments[0] || "";
    const leaf = segments[segments.length - 1] || "";
    const label = (segment) => SECTION_LABELS[segment] || FIELD_LABELS[segment] || segment;
    const context = (parts) => parts.map(label).filter((part) => part !== "hardware").join(" · ");
    if (/^\d+$/.test(leaf) && segments.length >= 2) {
      return {
        section: SECTION_LABELS[root] || root,
        item: context(segments.slice(1, -2)),
        field: label(segments[segments.length - 2]),
      };
    }
    const field = FIELD_LABELS[leaf];
    if (!field && kind !== "changed" && segments.length >= 2) {
      return { section: context(segments.slice(0, -1)), item: leaf, field: "" };
    }
    return {
      section: SECTION_LABELS[root] || root,
      item: context(segments.slice(1, -1)),
      field: field || leaf,
    };
  }

  function changeValueText(leaf, value) {
    if (value === null || value === undefined) return "—";
    if (typeof value === "boolean") return value ? "是" : "否";
    if (typeof value === "number") {
      if (leaf.endsWith("_bytes")) return formatBytes(value);
      if (leaf === "wear_percent") return `${value}%`;
      return String(value);
    }
    if (typeof value === "string") return value.trim() || "—";
    if (Array.isArray(value)) {
      if (!value.length) return "—";
      return value.every((item) => item === null || typeof item !== "object")
        ? value.join("、")
        : `${value.length} 个条目`;
    }
    for (const key of ["display_name", "name", "model", "id", "description"]) {
      if (typeof value[key] === "string" && value[key]) return value[key];
    }
    return `${Object.keys(value).length} 个字段`;
  }

  function changeValueContent(change, side) {
    const fragment = document.createDocumentFragment();
    const value = change[side];
    const leaf = String(change.path || "").split(".").pop() || "";
    if (value === null || value === undefined) {
      fragment.append(element("span", "chg-none", "—"));
      return fragment;
    }
    const text = changeValueText(leaf, value);
    const line = element("span", "chg-text", text);
    if (typeof value !== "object") line.title = text;
    fragment.append(line);
    if (typeof value === "object") {
      const details = element("details", "chg-json");
      details.append(element("summary", "", "内容"), element("pre", "", JSON.stringify(value, null, 2)));
      fragment.append(details);
    }
    return fragment;
  }

  function changeRow(change) {
    const kind = ["added", "removed", "changed"].includes(change.kind) ? change.kind : "changed";
    const { section, item, field } = describeChange(change);
    const row = element("tr", `chg-row ${kind}`);
    const kindCell = element("td", "chg-kind-cell");
    kindCell.append(element("span", `chg-kind ${kind}`, CHANGE_KIND_LABELS[kind]));
    const itemCell = element("td", "chg-item-cell");
    const itemText = item || section;
    if (itemText) {
      const label = element("span", "chg-item", itemText);
      label.title = itemText;
      itemCell.append(label);
    }
    const fieldCell = element("td", "chg-field-cell", field || (itemText ? section : ""));
    const oldCell = element("td", "chg-value old");
    oldCell.append(changeValueContent(change, "before"));
    const newCell = element("td", "chg-value new");
    newCell.append(changeValueContent(change, "after"));
    row.append(kindCell, itemCell, fieldCell, oldCell, newCell);
    return row;
  }

  function changeHeadRow() {
    const row = element("tr", "chg-head-row");
    for (const [label, className] of [
      ["变更", "chg-kind-cell"],
      ["对象", "chg-item-cell"],
      ["字段", "chg-field-cell"],
      ["旧值", "chg-value"],
      ["新值", "chg-value"],
    ]) {
      row.append(element("th", className, label));
    }
    return row;
  }

  function changeTable() {
    const scroll = element("div", "chg-scroll");
    const table = element("table", "chg-table");
    const head = element("thead");
    head.append(changeHeadRow());
    const body = element("tbody");
    table.append(head, body);
    scroll.append(table);
    return { scroll, body };
  }

  function changeHistoryPanel(changes) {
    const wrap = element("details", "hw-changes");
    const groups = new Map();
    for (const change of changes) {
      const key = change.snapshot_id;
      if (!groups.has(key)) groups.set(key, { uploaded_at: change.uploaded_at, items: [] });
      groups.get(key).items.push(change);
    }
    const versions = [...groups.entries()].sort(
      (left, right) =>
        String(right[1].uploaded_at).localeCompare(String(left[1].uploaded_at)) || right[0] - left[0],
    );
    const head = element("summary", "hw-changes-head");
    head.append(
      element("span", "", "变更历史"),
      element("span", "hw-changes-meta", `${changes.length} 项 · ${versions.length} 个版本`),
    );
    wrap.append(head);
    const body = element("div", "hw-changes-body");
    const { scroll, body: rows } = changeTable();
    const limit = 40;
    for (const [snapshotId, group] of versions) {
      const headerRow = element("tr", "chg-ver-row");
      const headerCell = element("td", "chg-ver-cell");
      headerCell.colSpan = 5;
      headerCell.append(
        element("span", "chg-version", `版本 #${snapshotId}`),
        element("time", "chg-time", formatTime(group.uploaded_at)),
        element("span", "chg-count", `${group.items.length} 项`),
      );
      headerRow.append(headerCell);
      rows.append(headerRow);
      const itemRows = [];
      group.items.forEach((change, index) => {
        const row = changeRow(change);
        if (index >= limit) row.hidden = true;
        itemRows.push(row);
        rows.append(row);
      });
      if (group.items.length > limit) {
        const moreRow = element("tr", "chg-more-row");
        const moreCell = element("td");
        moreCell.colSpan = 5;
        const more = element("button", "chg-more", `显示全部 ${group.items.length} 项`);
        more.type = "button";
        more.addEventListener("click", () => {
          for (const row of itemRows) row.hidden = false;
          moreRow.remove();
        });
        moreCell.append(more);
        moreRow.append(moreCell);
        rows.append(moreRow);
      }
    }
    body.append(scroll);
    wrap.append(body);
    return wrap;
  }

  // 与桌面端 fmtCache 同格式：`L1 数据 16 × 48 KB`
  function cacheLabel(cache) {
    const sizeKb = Number(cache.size_kb);
    if (!Number.isFinite(sizeKb) || sizeKb <= 0) return null;
    const size = sizeKb >= 1024 && sizeKb % 1024 === 0 ? `${sizeKb / 1024} MB` : `${sizeKb} KB`;
    const kind = cache.kind || "统一";
    const count = Number.isFinite(Number(cache.count)) ? Number(cache.count) : 1;
    return `L${cache.level} ${kind} ${count} × ${size}`;
  }

  // 各分区合计的(已用, 总)字节数;有分区空间数据时才显示
  function diskUsage(disk) {
    const parts = Array.isArray(disk?.partitions) ? disk.partitions : [];
    if (!parts.length) return null;
    let total = 0;
    let free = 0;
    for (const part of parts) {
      total += Number(part.total_bytes) || 0;
      free += Number(part.free_bytes) || 0;
    }
    if (total <= 0) return null;
    const used = Math.max(0, total - free);
    return { used, total, percent: Math.round((used / total) * 100) };
  }

  function diskSummary(disks) {
    const list = Array.isArray(disks) ? disks.filter((disk) => disk && Number(disk.size_bytes) > 0) : [];
    if (!list.length) return null;
    const total = list.reduce((sum, disk) => sum + Number(disk.size_bytes), 0);
    const usages = list.map(diskUsage).filter(Boolean);
    if (!usages.length) return `${formatDecimalBytes(total)} · ${list.length} 块`;
    const used = usages.reduce((sum, usage) => sum + usage.used, 0);
    const capacity = usages.reduce((sum, usage) => sum + usage.total, 0);
    if (capacity <= 0) return `${formatDecimalBytes(total)} · ${list.length} 块`;
    return `${formatDecimalBytes(total)} · 已用 ${formatDecimalBytes(used)}/${formatDecimalBytes(capacity)} (${Math.round(used / capacity * 100)}%) · ${list.length} 块`;
  }

  function healthMetric(label, value, tone, extra) {
    const box = element("div", `hw-health-metric${tone ? ` ${tone}` : ""}`);
    box.append(element("span", "", label), element("strong", "", value === null || value === undefined ? "—" : String(value)));
    if (extra) box.append(extra);
    return box;
  }

  function healthBar(percent) {
    const bar = element("div", "hw-life-bar");
    const fill = element("i", "");
    fill.style.width = `${Math.max(0, Math.min(100, Number(percent) || 0))}%`;
    bar.append(fill);
    return bar;
  }

  function setHardwareEmpty(message) {
    const source = byId("hardware-source");
    source.textContent = "尚无快照";
    byId("serials-count").textContent = "—";
    byId("serials-errors").hidden = true;
    clear(byId("serials-errors"));
    clear(byId("serials-content"));
    byId("serials-content").append(element("p", "muted small", message));
    const empty = byId("hardware-empty");
    empty.textContent = message;
    empty.hidden = false;
    for (const id of ["hardware-summary", "hardware-sections", "hardware-errors"]) {
      const node = byId(id);
      node.hidden = true;
      node.replaceChildren();
    }
  }

  function clearHardware(message) {
    hardwareRequest += 1;
    setHardwareEmpty(message);
    clearParts(message);
  }

  async function loadHardware(id) {
    const requestId = ++hardwareRequest;
    const latest = snapshots[0];
    if (!latest) {
      setHardwareEmpty("该设备尚未上传硬件快照。安装并运行客户端后会自动上传完整配置。");
      clearParts("该设备尚未上报序列号。");
      return;
    }
    try {
      const [data, history] = await Promise.all([
        api(`/api/snapshots/${encodeURIComponent(latest.id)}`),
        api(`/api/clients/${encodeURIComponent(id)}/changes`),
      ]);
      if (requestId !== hardwareRequest || currentClientId !== id) return;
      renderHardware(data, indexChanges(history.changes));
      renderParts(history.changes);
    } catch (error) {
      if (error instanceof AuthError || requestId !== hardwareRequest) return;
      setHardwareEmpty(error.message);
      clearParts(error.message);
    }
  }

  function indexChanges(changes) {
    const index = new Map();
    for (const change of Array.isArray(changes) ? changes : []) {
      if (!change || typeof change.path !== "string") continue;
      if (!index.has(change.path)) index.set(change.path, []);
      index.get(change.path).push(change);
    }
    return index;
  }

  const PART_LABELS = {
    computer: "整机",
    motherboard: "主板",
    bios: "BIOS",
    disks: "硬盘",
    memory: "内存",
    displays: "显示器",
  };
  const PART_OPERATIONS = { replaced: "更换", added: "新增", removed: "移除" };

  function changeSerial(value) {
    if (typeof value === "string") return value.trim() || null;
    if (value && typeof value === "object" && typeof value.serial === "string") {
      return value.serial.trim() || null;
    }
    return null;
  }

  function changeName(value) {
    if (value && typeof value === "object" && typeof value.name === "string") {
      return value.name.trim() || null;
    }
    return null;
  }

  function clearParts(message) {
    partsStatus.textContent = "—";
    partsStatus.className = "badge";
    partsSummary.textContent = message;
    partsList.hidden = true;
    partsList.replaceChildren();
  }

  function partEvents(changes) {
    const events = [];
    for (const change of Array.isArray(changes) ? changes : []) {
      const path = String(change.path || "");
      if (!path.startsWith("serials.")) continue;
      const segments = path.split(".");
      const group = segments[1];
      if (!PART_LABELS[group]) continue;
      const leaf = segments[segments.length - 1];
      if (change.kind === "changed" && leaf !== "serial") continue;
      events.push({
        snapshot_id: change.snapshot_id,
        uploaded_at: change.uploaded_at,
        kind: change.kind === "added" || change.kind === "removed" ? change.kind : "changed",
        group,
        name: changeName(change.before) || changeName(change.after),
        before: changeSerial(change.before),
        after: changeSerial(change.after),
      });
    }
    return events;
  }

  /** 把同一版本里的“移除 + 新增”配对成“更换”，没有配对的保留为移除或新增。 */
  function buildPartCards(events) {
    const cards = [];
    const added = events.filter((event) => event.kind === "added");
    for (const event of events) {
      if (event.kind === "changed") cards.push({ ...event, kind: "replaced" });
    }
    for (const event of events) {
      if (event.kind !== "removed") continue;
      const index = added.findIndex((candidate) => candidate.group === event.group);
      if (index < 0) {
        cards.push(event);
        continue;
      }
      const [replacement] = added.splice(index, 1);
      cards.push({
        group: event.group,
        kind: "replaced",
        name: [event.name, replacement.name].filter(Boolean).join(" → ") || null,
        before: event.before,
        after: replacement.after,
      });
    }
    cards.push(...added);
    return cards;
  }

  function partSerial(text, tone) {
    return element("span", `part-serial ${tone}`, text || "未知序列号");
  }

  function partCard(card) {
    const item = element("article", `part-card ${card.kind}`);
    const head = element("div", "part-card-head");
    head.append(element("span", "part-kind", PART_LABELS[card.group]));
    if (card.name) head.append(element("span", "part-name", card.name));
    head.append(element("span", `part-op ${card.kind}`, PART_OPERATIONS[card.kind] || "变更"));
    const serials = element("div", "part-serials");
    if (card.kind !== "added") serials.append(partSerial(card.before, "old"));
    if (card.kind === "replaced") serials.append(element("span", "part-arrow", "→"));
    if (card.kind !== "removed") serials.append(partSerial(card.after, "new"));
    item.append(head, serials);
    return item;
  }

  function renderParts(changes) {
    const events = partEvents(changes);
    if (!events.length) {
      partsStatus.textContent = "序列号稳定";
      partsStatus.className = "badge parts-stable";
      partsSummary.textContent = "未检测到零部件更换。序列号不变时只刷新硬件内容，不产生新版本。";
      partsList.hidden = true;
      partsList.replaceChildren();
      return;
    }
    const versions = new Map();
    for (const event of events) {
      const key = event.snapshot_id;
      if (!versions.has(key)) versions.set(key, { uploaded_at: event.uploaded_at, events: [] });
      versions.get(key).events.push(event);
    }
    const ordered = [...versions.entries()].sort(
      (left, right) =>
        String(right[1].uploaded_at).localeCompare(String(left[1].uploaded_at)) || right[0] - left[0],
    );
    const cardCount = ordered.reduce((total, [, group]) => total + buildPartCards(group.events).length, 0);
    const latest = ordered[0];
    const latestCards = buildPartCards(latest[1].events);
    partsStatus.textContent = `${cardCount} 项变更`;
    partsStatus.className = "badge parts-changed";
    partsSummary.textContent = `最近一次：${latestCards.map((card) => PART_LABELS[card.group]).join("、")} · ${formatTime(latest[1].uploaded_at)}`;
    partsList.hidden = false;
    partsList.replaceChildren();
    for (const [snapshotId, group] of ordered) {
      const version = element("div", "parts-version");
      const head = element("div", "parts-version-head");
      head.append(
        element("span", "parts-version-tag", `版本 #${snapshotId}`),
        element("time", "", formatTime(group.uploaded_at)),
      );
      const cards = buildPartCards(group.events);
      head.append(element("span", "parts-version-count", `${cards.length} 项`));
      const body = element("div", "parts-cards");
      for (const card of cards) body.append(partCard(card));
      version.append(head, body);
      partsList.append(version);
    }
  }

  function renderHardware(data, changeIndex = new Map()) {
    const changesFor = (...prefixes) => {
      const list = [];
      for (const [path, records] of changeIndex) {
        if (prefixes.some((prefix) => path === prefix || path.startsWith(`${prefix}.`))) {
          list.push(...records);
        }
      }
      list.sort((left, right) => String(left.uploaded_at).localeCompare(String(right.uploaded_at)) || (left.snapshot_id - right.snapshot_id));
      return list;
    };
    const payload = data.payload || {};
    const hardware = payload.hardware || {};
    const serials = payload.serials || {};
    const snapshot = data.snapshot || {};
    const sections = byId("hardware-sections");
    const summary = byId("hardware-summary");
    clear(sections);
    clear(summary);

    const os = hardware.os || {};
    const cpu = hardware.cpu || {};
    const board = hardware.motherboard || {};
    const memory = hardware.memory || {};
    const computer = hardware.computer || {};
    const gpus = Array.isArray(hardware.gpus) ? hardware.gpus : [];
    const disks = Array.isArray(hardware.disks) ? hardware.disks : [];
    const displays = Array.isArray(hardware.displays) ? hardware.displays : [];
    const networks = Array.isArray(hardware.network) ? hardware.network : [];
    const audio = Array.isArray(hardware.audio) ? hardware.audio : [];
    const programs = Array.isArray(hardware.installed_programs) ? hardware.installed_programs : [];
    const hotfixes = Array.isArray(hardware.hotfixes) ? hardware.hotfixes : [];

    byId("hardware-empty").hidden = true;
    byId("hardware-source").textContent = snapshot.id
      ? `版本 #${snapshot.id} · ${formatTime(snapshot.uploaded_at)}`
      : "最新快照";
    sections.hidden = false;
    summary.hidden = false;

    const chips = [
      ["处理器", cpu.name],
      ["内存", memory.total_bytes ? [formatBytes(memory.total_bytes), memory.channels].filter(Boolean).join(" · ") : null],
      ["显卡", gpus.map((gpu) => gpu.name).filter(Boolean).join(" / ") || null],
      ["存储", diskSummary(disks)],
      ["系统", [os.name, os.build ? `(${os.build})` : null].filter(Boolean).join(" ") || null],
      ["主机名", os.hostname],
    ];
    let chipCount = 0;
    for (const [label, value] of chips) {
      if (!value) continue;
      const chip = element("span", "hw-chip");
      chip.append(element("b", "", label), element("span", "", value));
      summary.append(chip);
      chipCount += 1;
    }
    summary.hidden = chipCount === 0;

    // 整机型号只有品牌机 / 笔记本才有，与桌面端一样放在最前面
    if (computer.manufacturer || computer.model) {
      sections.append(hardwareCard("整机", {
        changes: changesFor("hardware.computer"),
        body: hardwareGrid([
          ["厂商", computer.manufacturer],
          ["型号", computer.model],
        ]),
      }));
    }

    if (cpu.name || cpu.vendor || (cpu.caches || []).length) {
      const body = document.createDocumentFragment();
      body.append(hardwareGrid([
        ["型号", cpu.name],
        ["厂商", cpu.vendor],
        ["核心 / 线程", cpu.cores || cpu.threads ? `${cpu.cores || "未知"} 核 / ${cpu.threads || "未知"} 线程` : null],
        ["基础频率", formatFrequency(cpu.base_mhz)],
        ["最大频率", formatFrequency(cpu.max_mhz)],
        ["插槽", cpu.socket],
      ]));
      if ((cpu.caches || []).length) body.append(hardwareTags("缓存", cpu.caches.map(cacheLabel)));
      if ((cpu.features || []).length) body.append(hardwareTags("指令集", cpu.features));
      sections.append(hardwareCard("处理器", { badge: cpu.cores ? `${cpu.cores} 核` : undefined, changes: changesFor("hardware.cpu"), body }));
    }

    if (board.manufacturer || board.product || board.bios_version) {
      sections.append(hardwareCard("主板", {
        changes: changesFor("hardware.motherboard"),
        body: hardwareGrid([
          ["厂商", board.manufacturer],
          ["型号", board.product],
          ["BIOS", [board.bios_vendor, board.bios_version].filter(Boolean).join(" ") || null],
          ["BIOS 日期", board.bios_date],
        ]),
      }));
    }

    const modules = Array.isArray(memory.modules) ? memory.modules : [];
    if (memory.total_bytes || modules.length) {
      const body = document.createDocumentFragment();
      body.append(hardwareGrid([
        ["总容量", memory.total_bytes ? formatBytes(memory.total_bytes) : null],
        // 通道是推测值，与桌面端一样标注
        ["通道", memory.channels ? `${memory.channels}(推测)` : null],
      ]));
      if (modules.length) {
        body.append(hardwareTable(
          ["插槽", "容量", "类型", "运行速率", "标称速率", "厂商", "型号"],
          modules.map((module) => [
            module.slot,
            module.capacity_bytes ? formatBytes(module.capacity_bytes) : null,
            module.kind,
            module.configured_mts ? `${module.configured_mts} MT/s` : null,
            module.rated_mts ? `${module.rated_mts} MT/s` : null,
            module.manufacturer,
            module.part_number,
          ]),
        ));
      }
      sections.append(hardwareCard("内存", { badge: memory.total_bytes ? formatBytes(memory.total_bytes) : undefined, changes: changesFor("hardware.memory"), body }));
    }

    if (gpus.length) {
      const body = element("div", "hw-items");
      for (const gpu of gpus) {
        const item = element("article", "hw-item");
        const head = element("div", "hw-item-head");
        head.append(element("strong", "", gpu.name || "未知显卡"), element("span", "badge", gpu.vendor || "显卡"));
        item.append(head, hardwareGrid([
          ["型号", gpu.name],
          ["厂商", gpu.vendor],
          ["显存", gpu.vram_bytes ? formatGpuMemory(gpu.vram_bytes) : null],
          ["驱动版本", gpu.driver_version],
          ["驱动日期", gpu.driver_date],
        ]));
        body.append(item);
      }
      sections.append(hardwareCard("显卡", { badge: `${gpus.length} 块`, changes: changesFor("hardware.gpus"), body }));
    }

    if (disks.length) {
      const body = document.createDocumentFragment();
      body.append(hardwareTable(
        ["型号", "容量", "已用空间", "介质", "接口", "健康", "盘符"],
        disks.map((disk) => {
          const usage = diskUsage(disk);
          return [
            disk.model,
            disk.size_bytes ? formatDecimalBytes(disk.size_bytes) : null,
            usage ? `${formatDecimalBytes(usage.used)} / ${formatDecimalBytes(usage.total)} · ${usage.percent}%` : null,
            disk.media,
            disk.bus,
            disk.health,
            (disk.letters || []).join(" ") || null,
          ];
        }),
      ));
      // 分区明细：桌面端同一口径，便于看每块盘的已用/剩余空间
      const partitionRows = [];
      for (const disk of disks) {
        for (const part of Array.isArray(disk.partitions) ? disk.partitions : []) {
          const total = Number(part.total_bytes);
          const free = Number(part.free_bytes);
          if (!Number.isFinite(total) || total <= 0 || !Number.isFinite(free)) {
            partitionRows.push([disk.model, part.letter, null, null, null, null]);
            continue;
          }
          const used = Math.max(0, total - free);
          partitionRows.push([
            disk.model,
            part.letter,
            formatDecimalBytes(total),
            formatDecimalBytes(used),
            formatDecimalBytes(free),
            `${Math.round((used / total) * 100)}%`,
          ]);
        }
      }
      if (partitionRows.length) {
        body.append(hardwareTable(
          ["磁盘", "盘符", "总空间", "已用", "剩余", "使用率"],
          partitionRows,
        ));
      }
      // 硬盘健康(NVMe 日志 / SATA SMART):只展示真正读到的字段,未知不显示 0
      const healthDisks = disks.filter((disk) => disk.health_detail && typeof disk.health_detail === "object");
      if (healthDisks.length) {
        const healthList = element("div", "hw-health-list");
        const known = (value) => {
          if (value === undefined || value === null) return null;
          const number = Number(value);
          return Number.isFinite(number) ? number : null;
        };
        for (const disk of healthDisks) {
          const h = disk.health_detail;
          const item = element("article", "hw-health");
          const head = element("div", "hw-health-head");
          head.append(element("strong", "", disk.model || "硬盘"), element("span", "badge", `${h.source || "硬盘"} 健康`));
          const grid = element("div", "hw-health-grid");
          const life = known(h.life_left_percent);
          if (life !== null) grid.append(healthMetric("剩余寿命", `${life}%`, life < 20 ? "warn" : "", healthBar(life)));
          const hours = known(h.power_on_hours);
          if (hours !== null) grid.append(healthMetric("通电时间", `${hours} 小时`));
          const cycles = known(h.power_cycles);
          if (cycles !== null) grid.append(healthMetric("通电次数", `${cycles} 次`));
          const written = known(h.written_bytes);
          if (written !== null) grid.append(healthMetric("累计写入", formatDecimalBytes(written)));
          const read = known(h.read_bytes);
          if (read !== null) grid.append(healthMetric("累计读取", formatDecimalBytes(read)));
          const unsafe = known(h.unsafe_shutdowns);
          if (unsafe !== null) grid.append(healthMetric("异常断电", `${unsafe} 次`, unsafe > 0 ? "warn" : ""));
          const errors = known(h.media_errors);
          if (errors !== null) grid.append(healthMetric("数据错误", `${errors} 次`, errors > 0 ? "warn" : ""));
          const critical = known(h.critical_warning);
          if (critical !== null) grid.append(healthMetric("严重警告", String(critical), critical > 0 ? "warn" : ""));
          for (const [label, field] of [
            ["重映射扇区", "reallocated_sectors"],
            ["待映射扇区", "pending_sectors"],
            ["无法校正扇区", "uncorrectable_sectors"],
          ]) {
            const count = known(h[field]);
            if (count !== null) grid.append(healthMetric(label, `${count} 个`, count > 0 ? "warn" : ""));
          }
          const temperature = known(h.temperature_celsius);
          if (temperature !== null) grid.append(healthMetric("当前温度", `${temperature} °C`, temperature >= 50 ? "warn" : ""));
          if (h.source) grid.append(healthMetric("健康来源", h.source));
          if (!grid.childElementCount) grid.append(healthMetric("健康来源", "未知"));
          item.append(head, grid);
          healthList.append(item);
        }
        body.append(healthList);
      }
      sections.append(hardwareCard("硬盘", {
        badge: `${disks.length} 块`,
        changes: changesFor("hardware.disks"),
        body,
      }));
    }

    if (displays.length) {
      sections.append(hardwareCard("显示器", {
        badge: `${displays.length} 台`,
        changes: changesFor("hardware.displays"),
        body: hardwareTable(
          ["显示器", "厂商", "生产日期", "分辨率", "刷新率", "尺寸", "主屏"],
          displays.map((display) => [
            display.name,
            display.manufacturer,
            display.manufactured,
            display.width && display.height ? `${display.width} × ${display.height}` : null,
            Number(display.refresh_hz) > 0 ? `${display.refresh_hz} Hz` : null,
            Number(display.diagonal_inch) > 0 ? `${Number(display.diagonal_inch).toFixed(1)} 英寸` : null,
            display.primary ? "是" : null,
          ]),
        ),
      }));
    }

    if (networks.length) {
      const body = element("div", "hw-items");
      for (const adapter of networks) {
        const item = element("article", "hw-item");
        const head = element("div", "hw-item-head");
        head.append(
          element("strong", "", adapter.name || `网卡 ${adapter.interface_index ?? ""}`.trim()),
          element("span", `badge${adapter.connected ? " hw-connected" : ""}`, adapter.connected ? "已连接" : "未连接"),
        );
        item.append(head, hardwareGrid([
          ["名称", adapter.name],
          ["状态", adapter.connected ? "已连接" : "未连接"],
          ["速率", adapter.connected ? formatMbps(adapter.speed_mbps) : "未连接"],
          ["IP 地址", (adapter.ip_addresses || []).join(", ") || null],
          ["MAC 地址", adapter.mac_address],
        ]));
        if (adapter.wifi) {
          const wifi = adapter.wifi;
          const band = wifiBand(wifi.frequency_mhz);
          const channelParts = [];
          if (wifi.channel) channelParts.push(`信道 ${wifi.channel}`);
          if (wifi.frequency_mhz) channelParts.push(`${wifi.frequency_mhz} MHz`);
          if (band) channelParts.push(band);
          item.append(hardwareTags("无线", [
            wifi.ssid ? `Wi-Fi ${wifi.ssid}` : null,
            channelParts.length ? channelParts.join(" · ") : null,
            Number.isFinite(Number(wifi.signal_percent)) ? `信号 ${wifi.signal_percent}%` : null,
            wifi.rx_mbps || wifi.tx_mbps
              ? [wifi.rx_mbps ? `接收 ${formatMbps(wifi.rx_mbps)}` : null, wifi.tx_mbps ? `发送 ${formatMbps(wifi.tx_mbps)}` : null].filter(Boolean).join(" · ")
              : null,
          ]));
        }
        body.append(item);
      }
      sections.append(hardwareCard("网卡", { badge: `${networks.length} 个`, changes: changesFor("hardware.network"), body }));
    }

    const audioNames = audio.map((device) => device.name).filter(Boolean);
    if (audioNames.length) {
      sections.append(hardwareCard("声卡", { changes: changesFor("hardware.audio"), body: hardwareTags("", audioNames) }));
    }

    sections.append(hardwareCard("系统", {
      changes: changesFor("hardware.os", "app_version"),
      body: hardwareGrid([
        ["版本", os.name],
        ["功能更新", os.display_version],
        ["内部版本", os.build],
        ["位数", os.arch],
        ["主机名", os.hostname],
        ["安装日期", os.install_date],
        ["采集时间", hardware.collected_at],
        ["采集耗时", Number.isFinite(Number(hardware.elapsed_ms)) ? `${hardware.elapsed_ms} ms` : null],
        ["客户端版本", payload.app_version],
      ]),
    }));

    if (programs.length) {
      sections.append(hardwareCard("已安装程序", {
        badge: `${programs.length} 个`,
        open: false,
        changes: changesFor("hardware.installed_programs"),
        body: hardwareTable(
          ["名称", "版本", "厂商", "安装日期"],
          programs.map((program) => [program.name, program.version, program.publisher, program.installed_on]),
        ),
      }));
    }

    if (hotfixes.length) {
      sections.append(hardwareCard("系统更新", {
        badge: `${hotfixes.length} 项`,
        open: false,
        changes: changesFor("hardware.hotfixes"),
        body: hardwareTable(
          ["补丁编号", "说明", "安装日期"],
          hotfixes.map((hotfix) => [hotfix.id, hotfix.description, hotfix.installed_on]),
        ),
      }));
    }

    // 电池与桌面端一样放在最后
    if (hardware.battery) {
      const battery = hardware.battery;
      const wear = Number(battery.wear_percent);
      const stateText = battery.state === "charging" ? "充电中"
        : battery.state === "discharging" ? "放电中"
        : battery.state === "idle" ? "未充放电" : null;
      const power = (value) => value != null && Number.isFinite(Number(value))
        ? `${Number(value).toFixed(1)} W` : null;
      sections.append(hardwareCard("电池", {
        badge: Number.isFinite(wear) ? `损耗 ${wear.toFixed(1)}%` : undefined,
        changes: changesFor("hardware.battery"),
        body: hardwareGrid([
          ["名称", battery.name],
          // 与桌面端一致用 mWh
          ["设计容量", battery.design_mwh != null ? `${battery.design_mwh} mWh` : null],
          ["满充容量", battery.full_mwh != null ? `${battery.full_mwh} mWh` : null],
          ["损耗", Number.isFinite(wear) ? `${wear.toFixed(1)}%` : null],
          ["状态", stateText],
          ["充电功率", power(battery.charge_power_w)],
          ["放电功率", power(battery.discharge_power_w)],
        ]),
      }));
    }

    const serialRows = [];
    const addSerial = (label, entry) => {
      if (entry) serialRows.push([label, entry.name, entry.serial]);
    };
    addSerial("整机", serials.computer);
    addSerial("主板", serials.motherboard);
    addSerial("BIOS", serials.bios);
    for (const entry of serials.disks || []) serialRows.push(["磁盘", entry.name, entry.serial]);
    for (const entry of serials.memory || []) serialRows.push(["内存", entry.name, entry.serial]);
    for (const entry of serials.displays || []) serialRows.push(["显示器", entry.name, entry.serial]);

    const serialContent = byId("serials-content");
    clear(serialContent);
    byId("serials-count").textContent = serialRows.length ? `${serialRows.length} 项` : "无";
    if (serialRows.length) serialContent.append(hardwareTable(["部件", "名称", "序列号"], serialRows));
    else serialContent.append(element("p", "muted small", "未采集到序列号。"));

    const serialErrors = byId("serials-errors");
    clear(serialErrors);
    const serialIssues = Array.isArray(serials.errors) ? serials.errors : [];
    serialErrors.hidden = !serialIssues.length;
    if (serialIssues.length) {
      serialErrors.append(element("strong", "", `序列号采集异常（${serialIssues.length} 项）`));
      for (const error of serialIssues) serialErrors.append(element("p", "", `${error.section || "未知项"}：${error.message || "未知错误"}`));
    }
    const errors = hardware.errors || [];
    const errorBox = byId("hardware-errors");
    clear(errorBox);
    if (errors.length) {
      errorBox.hidden = false;
      errorBox.append(element("strong", "", `采集异常（${errors.length} 项）`));
      for (const error of errors) {
        errorBox.append(element("p", "", `${error.section || "未知项"}：${error.message || "未知错误"}`));
      }
    } else {
      errorBox.hidden = true;
    }

    if (!summary.childNodes.length && !sections.querySelector(".hw-card")) {
      setHardwareEmpty("最新快照中没有可展示的硬件字段。");
    }
  }

  function chartPath(samples, pick) {
    if (!samples.length) return "";
    const values = samples.map((sample) => {
      const value = Number(pick(sample));
      return Number.isFinite(value) ? Math.max(0, Math.min(100, value)) : 0;
    });
    const width = 600;
    const height = 112;
    const offset = 4;
    const point = (index, value) => {
      const x = values.length === 1 ? width / 2 : (index / (values.length - 1)) * width;
      const y = offset + height - (value / 100) * height;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    };
    if (values.length === 1) {
      const [, y] = point(0, values[0]).split(",");
      return `M0,${y} L${width},${y}`;
    }
    return values.map((value, index) => `${index ? "L" : "M"}${point(index, value)}`).join(" ");
  }

  /** 仅用于仪表条展示，不参与任何业务计算。 */
  function setMeter(id, value) {
    const number = Number(value);
    const percent = Number.isFinite(number) ? Math.max(0, Math.min(100, number)) : 0;
    byId(id).style.setProperty("--value", `${percent.toFixed(1)}%`);
  }

  function clearMeter(id) {
    byId(id).style.removeProperty("--value");
  }

  function areaPath(linePath) {
    return linePath ? `${linePath} L600,116 L0,116 Z` : "";
  }

  function formatPercent(value) {
    if (value === null || value === undefined || value === "") return "—";
    const number = Number(value);
    return Number.isFinite(number) ? `${number.toFixed(1)}%` : "—";
  }

  function formatWatts(value) {
    if (value === null || value === undefined || value === "") return "—";
    const number = Number(value);
    return Number.isFinite(number) ? `${number.toFixed(1)} W` : "—";
  }

  function formatTemp(value) {
    const number = Number(value);
    return Number.isFinite(number) && number > 0 ? `${number.toFixed(0)} °C` : "—";
  }

  // 与桌面客户端 fmtBinary / fmtDecimal 完全同一口径：
  // 先按显示口径取整再判断进位，1023.96 MB 进成 1 GB，不会显示成 1024 MB
  function formatScaled(value, base) {
    let number = Number(value);
    if (!Number.isFinite(number) || number < 0) return "—";
    const units = ["B", "KB", "MB", "GB", "TB"];
    let unit = 0;
    const shown = () => (number >= 100 ? Math.round(number) : Math.round(number * 10) / 10);
    while (shown() >= base && unit < units.length - 1) {
      number /= base;
      unit += 1;
    }
    const rounded = shown();
    return `${Number.isInteger(rounded) ? rounded.toFixed(0) : rounded.toFixed(1)} ${units[unit]}`;
  }

  function formatBytes(value) {
    return formatScaled(value, 1024);
  }

  // 硬盘容量/写入量按厂商标称的十进制单位
  function formatDecimalBytes(value) {
    return formatScaled(value, 1000);
  }

  // CPU 频率：与桌面端一致，换算成 GHz 保留两位
  function formatFrequency(mhz) {
    const number = Number(mhz);
    if (!Number.isFinite(number) || number <= 0) return null;
    return `${(number / 1000).toFixed(2)} GHz`;
  }

  // 网卡 / Wi-Fi 速率：1000 Mbps 及以上换算成 Gbps
  function formatMbps(value) {
    const number = Number(value);
    if (!Number.isFinite(number) || number <= 0) return null;
    if (number < 1000) return `${Number(number.toFixed(1))} Mbps`;
    return `${Number((number / 1000).toFixed(2))} Gbps`;
  }

  // 显存：与桌面端 fmtVram 一致，1 GB 以上四舍五入到整 GB
  function formatGpuMemory(value) {
    const number = Number(value);
    if (!Number.isFinite(number) || number < 0) return "—";
    const gib = number / 1024 ** 3;
    if (gib < 1) return formatBytes(number);
    return `${Math.round(gib)} GB`;
  }

  // 与桌面端 wifiBand 相同的频段判断
  function wifiBand(mhz) {
    const value = Number(mhz);
    if (!Number.isFinite(value)) return null;
    if (value >= 2400 && value <= 2500) return "2.4 GHz";
    if (value >= 4900 && value <= 5900) return "5 GHz";
    if (value >= 5925 && value <= 7125) return "6 GHz";
    return null;
  }

  function formatRate(value) {
    return `${formatBytes(value)}/s`;
  }

  function formatLinkSpeed(bitsPerSecond) {
    const value = Number(bitsPerSecond);
    if (!Number.isFinite(value) || value <= 0) return null;
    if (value >= 1e9) return `${(value / 1e9).toFixed(value % 1e9 ? 1 : 0)} Gbps`;
    return `${Math.round(value / 1e6)} Mbps`;
  }

  function formatUptime(seconds) {
    let total = Math.max(0, Math.floor(Number(seconds) || 0));
    const days = Math.floor(total / 86400);
    total %= 86400;
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor((total % 3600) / 60);
    if (days) return `${days} 天 ${hours} 小时`;
    if (hours) return `${hours} 小时 ${minutes} 分钟`;
    return `${minutes} 分钟`;
  }

  function relativeTime(value) {
    if (!value) return "未知";
    const time = new Date(value).getTime();
    if (Number.isNaN(time)) return String(value);
    const seconds = Math.max(0, Math.round((Date.now() - time) / 1000));
    if (seconds < 10) return "刚刚";
    if (seconds < 60) return `${seconds} 秒前`;
    if (seconds < 3600) return `${Math.floor(seconds / 60)} 分钟前`;
    if (seconds < 86400) return `${Math.floor(seconds / 3600)} 小时前`;
    return `${Math.floor(seconds / 86400)} 天前`;
  }

  function renderSnapshots() {
    clear(snapshotList);
    for (const snapshot of snapshots) {
      const selected = selectedSnapshots.includes(snapshot.id);
      const item = element("div", `snapshot-item${selected ? " selected" : ""}`);
      const select = element("button", "snapshot-select");
      select.type = "button";
      select.dataset.snapshotId = String(snapshot.id);
      select.setAttribute("aria-pressed", String(selected));
      const text = element("span");
      text.append(element("span", "snapshot-time", formatTime(snapshot.uploaded_at)), element("span", "snapshot-sub", `版本 #${snapshot.id} · 炉大师 ${snapshot.app_version} · ${snapshot.change_count} 项变更`));
      select.append(element("span", "checkmark"), text);
      select.addEventListener("click", () => toggleSnapshot(snapshot.id));
      const view = element("button", "snapshot-json", "查看 JSON");
      view.type = "button";
      view.addEventListener("click", () => viewSnapshot(snapshot));
      item.append(select, view);
      snapshotList.append(item);
    }
    if (!snapshots.length) snapshotList.append(element("p", "muted small", "此设备还没有快照。"));
    compareButton.disabled = selectedSnapshots.length !== 2;
    compareButton.textContent = selectedSnapshots.length === 2 ? `比较 #${selectedSnapshots[0]} 与 #${selectedSnapshots[1]}` : "比较所选版本";
  }

  function toggleSnapshot(id) {
    const index = selectedSnapshots.indexOf(id);
    if (index >= 0) selectedSnapshots.splice(index, 1);
    else {
      if (selectedSnapshots.length === 2) selectedSnapshots.shift();
      selectedSnapshots.push(id);
    }
    comparisonSection.hidden = true;
    clear(changesList);
    renderSnapshots();
  }

  async function compareSelected() {
    if (selectedSnapshots.length !== 2) return;
    compareButton.disabled = true;
    compareButton.textContent = "正在比较…";
    try {
      const [from, to] = selectedSnapshots;
      const data = await api(`/api/compare?from=${encodeURIComponent(from)}&to=${encodeURIComponent(to)}`);
      renderComparison(data);
    } catch (error) {
      if (!(error instanceof AuthError)) showToast(error.message);
    } finally {
      compareButton.disabled = selectedSnapshots.length !== 2;
      compareButton.textContent = selectedSnapshots.length === 2 ? `比较 #${selectedSnapshots[0]} 与 #${selectedSnapshots[1]}` : "比较所选版本";
    }
  }

  function renderComparison(data) {
    const changes = Array.isArray(data.changes) ? data.changes : [];
    clear(changesList);
    comparisonSection.hidden = false;
    byId("change-count").textContent = `${changes.length} 项变更`;
    byId("compare-summary").textContent = `版本 #${data.from} → #${data.to} · 已忽略采集时间与耗时`;
    if (!changes.length) {
      changesList.append(element("p", "muted small", "两个版本没有可比较的差异。"));
      return;
    }
    const { scroll, body: rows } = changeTable();
    for (const change of changes) rows.append(changeRow(change));
    changesList.append(scroll);
  }

  async function viewSnapshot(snapshot) {
    try {
      const data = await api(`/api/snapshots/${encodeURIComponent(snapshot.id)}`);
      currentJson = JSON.stringify(data.payload, null, 2);
      byId("json-title").textContent = `版本 #${snapshot.id} · ${snapshot.app_version}`;
      jsonContent.textContent = currentJson;
      copyStatus.textContent = "";
      if (!jsonDialog.open) jsonDialog.showModal();
    } catch (error) {
      if (!(error instanceof AuthError)) showToast(error.message);
    }
  }

  async function copyJson() {
    if (!currentJson) return;
    try {
      if (navigator.clipboard && window.isSecureContext) {
        await navigator.clipboard.writeText(currentJson);
      } else {
        const textarea = element("textarea", "copy-helper");
        textarea.value = currentJson;
        textarea.setAttribute("readonly", "");
        document.body.append(textarea);
        textarea.select();
        const copied = document.execCommand("copy");
        textarea.remove();
        if (!copied) throw new Error("copy failed");
      }
      copyStatus.textContent = "已复制到剪贴板";
    } catch {
      copyStatus.textContent = "复制失败，请在 JSON 中全选后手动复制";
    }
  }

  function openNoteDialog() {
    if (!currentClient) return;
    noteTarget = currentClient;
    noteInput.value = noteTarget.note || "";
    noteError.hidden = true;
    if (!noteDialog.open) noteDialog.showModal();
    noteInput.focus();
    noteInput.select();
  }

  async function confirmNote() {
    if (!noteTarget) return;
    const target = noteTarget;
    const button = byId("confirm-note");
    const value = noteInput.value.trim();
    if (value.length > 64) {
      noteError.textContent = "备注不能超过 64 个字符";
      noteError.hidden = false;
      return;
    }
    button.disabled = true;
    button.textContent = "正在保存…";
    try {
      await api(`/api/admin/clients/${encodeURIComponent(target.client_id)}/note`, {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ note: value }),
      });
      noteDialog.close();
      showToast(value ? `已将 ${target.hostname || "设备"} 备注为「${value}」` : "已清除备注");
      // 记忆到当前数据与列表，避免等待下一轮轮询才看到备注
      target.note = value;
      const listed = clients.find((item) => item.client_id === target.client_id);
      if (listed) listed.note = value;
      renderClients();
      renderDetails({ client: target, snapshots });
    } catch (error) {
      noteError.textContent = error.message;
      noteError.hidden = false;
      showToast(error.message);
    } finally {
      button.disabled = false;
      button.textContent = "保存备注";
      noteTarget = null;
    }
  }

  function openDeleteDialog() {
    if (!currentClient) return;
    deleteTarget = currentClient;
    byId("delete-target").textContent = `将删除 ${currentClient.hostname || "未知主机"}（${currentClient.client_id}）的全部快照与遥测记录。`;
    if (!deleteDialog.open) deleteDialog.showModal();
  }

  async function confirmDelete() {
    if (!deleteTarget) return;
    const target = deleteTarget;
    const button = byId("confirm-delete");
    button.disabled = true;
    button.textContent = "正在删除…";
    try {
      await api(`/api/admin/clients/${encodeURIComponent(target.client_id)}`, { method: "DELETE" });
      deleteDialog.close();
      showToast("设备及其历史记录已删除");
      currentClientId = null;
      currentClient = null;
      showEmptyDetail();
      await loadClients(null);
    } catch (error) {
      showToast(error.message);
    } finally {
      button.disabled = false;
      button.textContent = "确认删除";
      deleteTarget = null;
    }
  }

  function formatTime(value) {
    if (!value) return "未知时间";
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return String(value);
    return new Intl.DateTimeFormat("zh-CN", {
      year: "numeric", month: "2-digit", day: "2-digit",
      hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false,
    }).format(date);
  }

  function formatClock(value) {
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return String(value);
    return new Intl.DateTimeFormat("zh-CN", {
      hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false,
    }).format(date);
  }

  loginForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const username = usernameInput.value.trim();
    const password = passwordInput.value;
    loginError.hidden = true;
    if (!username) {
      loginError.textContent = "请输入用户名";
      loginError.hidden = false;
      return;
    }
    if (!password) {
      loginError.textContent = "请输入密码";
      loginError.hidden = false;
      return;
    }
    credentials = encodeCredentials(username, password);
    loginButton.disabled = true;
    loginButton.textContent = "正在验证…";
    try {
      const data = await api("/api/clients");
      clients = Array.isArray(data.clients) ? data.clients : [];
      saveCredentials(credentials);
      showDashboard();
      renderClients();
      showEmptyDetail();
      startPolling();
    } catch (error) {
      credentials = "";
      if (error instanceof AuthError) {
        loginError.textContent = "用户名或密码错误";
        loginError.hidden = false;
      } else {
        showLogin(error.message);
        showToast(error.message);
      }
    } finally {
      loginButton.disabled = false;
      loginButton.textContent = "进入控制台";
    }
  });

  function scheduleSnapshotSearch() {
    clearTimeout(searchTimer);
    const request = ++searchRequest;
    const query = deviceSearch.value.trim();
    snapshotMatches = new Set();
    latestSnapshotMatches = new Set();
    renderClients({ resetScroll: true });
    if (!query) return;
    searchTimer = setTimeout(async () => {
      try {
        const result = await api(`/api/search?q=${encodeURIComponent(query)}`);
        if (request !== searchRequest || deviceSearch.value.trim() !== query) return;
        latestSnapshotMatches = new Set(result.latest_ids || []);
        snapshotMatches = new Set([...latestSnapshotMatches, ...(result.historical_ids || [])]);
        renderClients();
      } catch (error) {
        if (request === searchRequest && !(error instanceof AuthError)) showToast(`搜索失败：${error.message}`);
      }
    }, 250);
  }

  deviceSearch.addEventListener("input", scheduleSnapshotSearch);

  function applyDeviceView() {
    saveDeviceView();
    syncDeviceControls();
    renderClients({ resetScroll: true });
  }

  for (const [control, key] of [[statusFilter, "status"], [osFilter, "os"], [changeFilter, "change"], [sortSelect, "sort"]]) {
    control.addEventListener("change", () => {
      deviceView[key] = control.value;
      applyDeviceView();
    });
  }
  sortDirButton.addEventListener("click", () => {
    deviceView.dir = deviceView.dir === "asc" ? "desc" : "asc";
    applyDeviceView();
  });
  filterResetButton.addEventListener("click", () => {
    deviceView = { ...DEVICE_VIEW_DEFAULTS };
    deviceSearch.value = "";
    clearTimeout(searchTimer);
    searchRequest += 1;
    snapshotMatches = new Set();
    latestSnapshotMatches = new Set();
    applyDeviceView();
  });

  deviceList.addEventListener("scroll", () => {
    if (deviceScrollFrame) return;
    deviceScrollFrame = requestAnimationFrame(() => {
      deviceScrollFrame = 0;
      renderDeviceWindow();
    });
  });
  window.addEventListener("resize", () => renderDeviceWindow());
  const identityDialog = byId("identity-dialog");
  byId("close-identity").addEventListener("click", showDashboardPage);
  byId("identity-review-button").addEventListener("click", () => {
    showPage("identity-dialog", "identity-review-button");
    refreshIdentityReview();
  });
  async function refreshIdentityReview() {
    const list = byId("identity-candidates");
    const merges = byId("identity-merges");
    const distinct = byId("identity-distinct");
    const status = byId("identity-status");
    clear(list); clear(merges); clear(distinct);
    status.textContent = "正在检查最新快照…";
    try {
      const [data, mergeData, distinctData] = await Promise.all([api("/api/admin/identity/candidates"), api("/api/admin/identity/merges"), api("/api/admin/identity/distinct")]);
      const candidates = Array.isArray(data.candidates) ? data.candidates : [];
      status.textContent = candidates.length ? `发现 ${candidates.length} 组疑似记录${data.truncated ? "（结果已截断）" : ""}` : (data.truncated ? "已检查的设备中没有发现疑似记录；设备数量超过检查上限。" : "没有发现疑似重复设备。");
      const labels = { system_uuid: "系统 UUID", system_serial: "整机序列号", board_serial: "主板序列号", mac: "以太网 / WLAN MAC", hostname: "主机名", model: "厂商和型号" };
      for (const candidate of candidates) {
        const item = element("div", "identity-candidate");
        const links = element("div", "identity-links");
        for (const [index, id] of [candidate.left_id, candidate.right_id].entries()) {
          const client = clients.find((row) => row.client_id === id);
          const name = (client && (client.note || client.hostname)) || "未知主机";
          const button = element("button", "ghost compact", `${index ? "右" : "左"}：${name} · ${id.slice(0, 8)}`);
          button.type = "button"; button.title = id;
          button.addEventListener("click", () => { showDashboardPage(); selectClient(id); });
          links.append(button);
        }
        item.append(links, element("p", "small", `相同：${candidate.matched.map((key) => labels[key] || key).join("、")}`));
        if (candidate.conflicts.length) item.append(element("p", "error-text small", `冲突：${candidate.conflicts.map((key) => labels[key] || key).join("、")}`));
        const actions = element("div", "identity-links identity-actions");
        for (const [target, source, label] of [[candidate.left_id,candidate.right_id,"保留左侧并合并"],[candidate.right_id,candidate.left_id,"保留右侧并合并"]]) {
          const button = element("button", "ghost compact", label); button.type = "button";
          button.addEventListener("click", async () => {
            if (!confirm(`确认这两条记录属于同一设备？\n保留：${target}\n合并：${source}\n可在此撤销。`)) return;
            button.disabled = true;
            try {
              await api("/api/admin/identity/merges", { method:"POST", headers:{"Content-Type":"application/json"}, body:JSON.stringify({source_id:source,target_id:target}) });
              await loadClients(target); await refreshIdentityReview(); showToast("设备已合并");
            } catch (error) { showToast(error.message); button.disabled = false; }
          });
          actions.append(button);
        }
        const different = element("button", "ghost compact", "判定为不同设备"); different.type = "button";
        different.addEventListener("click", async () => {
          if (!confirm("确认这两条记录属于不同设备？此组合将不再作为疑似重复提示，可随时撤销。")) return;
          different.disabled = true;
          try { await api("/api/admin/identity/distinct", { method:"POST", headers:{"Content-Type":"application/json"}, body:JSON.stringify({left_id:candidate.left_id,right_id:candidate.right_id}) }); await refreshIdentityReview(); showToast("已判定为不同设备"); }
          catch (error) { showToast(error.message); different.disabled = false; }
        });
        actions.append(different);
        item.append(actions); list.append(item);
      }
      const decisions = Array.isArray(distinctData.decisions) ? distinctData.decisions : [];
      if (!decisions.length) distinct.append(element("p", "muted small", "暂无不同设备判定。"));
      for (const decision of decisions) {
        const item = element("div", "identity-candidate");
        item.append(element("p", "small", `${decision.left_name || decision.left_id} · ${decision.left_id.slice(0,8)} / ${decision.right_name || decision.right_id} · ${decision.right_id.slice(0,8)}`));
        const undo = element("button", "ghost compact", "撤销不同设备判定"); undo.type = "button";
        undo.addEventListener("click", async () => {
          undo.disabled = true;
          try { await api(`/api/admin/identity/distinct/${decision.id}`, { method:"DELETE" }); await refreshIdentityReview(); showToast("已撤销判定"); }
          catch (error) { showToast(error.message); undo.disabled = false; }
        });
        item.append(undo); distinct.append(item);
      }
      const active = Array.isArray(mergeData.merges) ? mergeData.merges : [];
      if (!active.length) merges.append(element("p", "muted small", "暂无人工合并记录。"));
      for (const merge of active) {
        const item = element("div", "identity-candidate");
        item.append(element("p", "small", `${merge.source_name || merge.source_id} → ${merge.target_name || merge.target_id}`));
        item.append(element("p", "muted small", `${merge.source_id} → ${merge.target_id}`));
        const undo = element("button", "ghost compact", "撤销合并"); undo.type = "button";
        undo.addEventListener("click", async () => {
          if (!confirm("确认撤销？合并后的新快照和遥测会按原设备编号拆回。")) return;
          undo.disabled = true;
          try { await api(`/api/admin/identity/merges/${merge.id}/undo`, { method:"POST" }); await loadClients(); await refreshIdentityReview(); showToast("已撤销合并"); }
          catch (error) { showToast(error.message); undo.disabled = false; }
        });
        item.append(undo); merges.append(item);
      }
    } catch (error) { status.textContent = error.message; }
  }


  let networkPeriod = "day";
  let pingMetric = "latency";
  let networkRequest = 0;
  document.querySelectorAll("[data-network-period]").forEach((button) => button.addEventListener("click", () => {
    networkPeriod = button.dataset.networkPeriod;
    document.querySelectorAll("[data-network-period]").forEach((item) => item.setAttribute("aria-pressed", String(item === button)));
    if (currentClientId) loadNetworkStats(currentClientId);
  }));
  async function loadNetworkStats(id, { silent = false } = {}) {
    const request = ++networkRequest;
    const message = byId("network-stats-message");
    if (!silent) message.textContent = "正在读取统计…";
    try {
      const data = await api(`/api/clients/${encodeURIComponent(id)}/network-statistics/samples?period=${networkPeriod}`);
      if (request !== networkRequest || id !== currentClientId) return;
      const total = Number(data.total_ticks) || 0;
      byId("device-uptime-rate").textContent = `总在线率：${total ? (100 * data.online_ticks / total).toFixed(1) + "%" : "暂无数据"}`;
      byId("network-stats-start").textContent = data.started_at ? `统计始于 ${formatTime(data.started_at)}` : "尚未开始统计";
      message.textContent = data.started_at ? "在线率仅包含有监测记录的时段；Ping 检测由 agnet 发起，未采集的数据不计入。" : "统计从新版上线后开始积累，暂无历史数据。";
      const days = networkPeriod === "day" ? 1 : networkPeriod === "week" ? 7 : 30;
      const end = Date.now();
      const rangeStart = end - days * 86400000;
      const startedAt = Date.parse(data.started_at);
      const observedStart = Number.isFinite(startedAt) ? Math.max(rangeStart, Math.min(startedAt, end)) : end;
      // Use finer buckets while history is short; widen them as history grows.
      const intervals = [60000, 300000, 900000, 3600000, 21600000, 43200000, 86400000];
      const width = intervals.find((interval) => (end - observedStart) / interval <= 48) || 86400000;
      const start = Math.floor(observedStart / width) * width;
      const count = Math.max(1, Math.ceil((end - start) / width));
      const pingBin = () => ({total:0,success:0,latency:0,measured:0});
      const bins = Array.from({length:count}, () => ({ticks:0,online:0,rx:0,tx:0,traffic:0,wifi:{count:0,signal:0,rxCount:0,txCount:0,rx:0,tx:0,channel:null,frequency:null,ssid:null},server:pingBin(),gateway:pingBin(),internet:pingBin()}));
      const indexFor = (stamp) => Math.floor((Date.parse(stamp) - start) / width);
      const samples = (data.samples || []).map((s) => ({...s,time:Date.parse(s.observed_at)})).filter((s)=>Number.isFinite(s.time)).sort((a,b)=>a.time-b.time);
      for (const sample of samples) { const i=indexFor(sample.observed_at); if (i>=0 && i<count && sample.received_bytes != null && sample.sent_bytes != null) { bins[i].rx+=Number(sample.received_bytes); bins[i].tx+=Number(sample.sent_bytes); bins[i].traffic++; } }
      let cursor=0, last=-Infinity;
      for (const tick of data.ticks || []) { const time=Date.parse(tick); while(cursor<samples.length && samples[cursor].time<=time) last=samples[cursor++].time; const i=indexFor(tick); if(i>=0 && i<count && data.started_at && time>=Date.parse(data.started_at)) { bins[i].ticks++; if(time-last<=120000) bins[i].online++; } }
      for (const p of data.pings || []) { const i=indexFor(p.observed_at); if(i>=0 && i<count && ["server","gateway","internet"].includes(p.target)) { const item=bins[i][p.target]; item.total++; if(p.success) item.success++; if(p.success && p.latency_ms != null && Number.isFinite(p.latency_ms)) { item.latency += p.latency_ms; item.measured++; } } }
      for (const sample of data.wifi || []) { const i=indexFor(sample.observed_at); if(i<0 || i>=count) continue; const wifi=bins[i].wifi; if(Number.isFinite(sample.signal_percent)&&sample.signal_percent>=0&&sample.signal_percent<=100){wifi.signal+=Number(sample.signal_percent);wifi.count++;} if(Number.isFinite(sample.receive_mbps)&&sample.receive_mbps>=0){wifi.rx+=Number(sample.receive_mbps);wifi.rxCount++;} if(Number.isFinite(sample.transmit_mbps)&&sample.transmit_mbps>=0){wifi.tx+=Number(sample.transmit_mbps);wifi.txCount++;} if(Number.isFinite(sample.channel))wifi.channel=Number(sample.channel); if(Number.isFinite(sample.frequency_mhz))wifi.frequency=Number(sample.frequency_mhz); if(sample.ssid)wifi.ssid=sample.ssid; }
      const container=byId("network-stats-content"); clear(container);
      const first = bins.findIndex((v) => v.ticks || v.traffic || v.wifi.count || v.wifi.rxCount || v.wifi.txCount || v.wifi.channel != null || v.server.total || v.gateway.total || v.internet.total);
      const visibleBins = first < 0 ? [] : bins.slice(first);
      const chartWidth = Math.max(320, container.clientWidth - 36);
      const labelStep = (length) => Math.max(1, Math.ceil((length-1) / Math.max(1, Math.floor((chartWidth-100)/120))));
      const sum = (key) => visibleBins.reduce((total, bin) => total + bin[key], 0);
      const percentage = (value) => `${value.toFixed(1)}%`;
      const overview = element("div", "network-overview");
      for (const [label, value, hint] of [
        ["时段在线率", sum("ticks") ? percentage(100*sum("online")/sum("ticks")) : "—", "按有效监测时段计算"],
        ["下载流量", sum("traffic") ? formatBytes(sum("rx")) : "—", "根据采样速率估算"],
        ["上传流量", sum("traffic") ? formatBytes(sum("tx")) : "—", "根据采样速率估算"],
        ["Wi‑Fi 信号", visibleBins.some((v)=>v.wifi.count) ? `${(visibleBins.reduce((n,v)=>n+v.wifi.signal,0)/visibleBins.reduce((n,v)=>n+v.wifi.count,0)).toFixed(0)}%` : "—", "当前关联 Wi‑Fi 的历史均值"],
      ]) { const card=element("div","network-overview-card"); card.append(element("span","",label),element("strong","",value),element("small","",hint)); overview.append(card); }
      container.append(overview);
      const chart=(title,values,format,summary) => {
        const section=element("div","network-stat-chart");
        const heading=element("div", "network-stat-heading");
        heading.append(element("h4","",title), element("strong", "network-stat-summary", summary == null ? "暂无数据" : format(summary)));
        section.append(heading);
        if (!values.some((v) => v != null)) {
          section.append(element("p", "muted small", "暂无数据")); container.append(section); return;
        }
        const chartScroll=element("div","network-stat-scroll");
        const max = title.includes("在线率") || title.includes("信号强度") ? 100 : Math.max(1, ...values.filter((v) => v != null));
        const svgNS = "http://www.w3.org/2000/svg";
        const svgNode = (name, attrs = {}, text = null) => {
          const node = document.createElementNS(svgNS, name);
          for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, String(value));
          if (text !== null) node.textContent = text;
          return node;
        };
        const svg = svgNode("svg", {viewBox:`0 0 ${chartWidth} 220`, width:"100%", height:220, role:"img", "aria-label":`${title}趋势图`});
        for (let n=0; n<=4; n++) {
          const y=28+n*35;
          svg.append(svgNode("line", {x1:52,y1:y,x2:chartWidth-12,y2:y,class:"network-chart-grid"}));
          svg.append(svgNode("text", {x:45,y:y+4,"text-anchor":"end",class:"network-chart-axis"}, format(max*(4-n)/4)));
        }
        let path = "";
        let connected = false;
        const points = [];
        values.forEach((v,i)=>{
          const time = new Date(start+(first+i)*width);
          const x=72+(values.length > 1 ? i*(chartWidth-100)/(values.length-1) : 0);
          const label=width < 86400000 ? time.toLocaleString([], {month:"numeric",day:"numeric",hour:"2-digit",minute:"2-digit"}) : time.toLocaleDateString([], {month:"numeric",day:"numeric"});
          const showLabel = i === 0 || i === values.length-1 || i % labelStep(values.length) === 0;
          if(showLabel) svg.append(svgNode("text", {x,y:192,"text-anchor":"middle",class:"network-chart-axis"}, label));
          if (v == null) { connected=false; return; }
          const y=168-140*v/max;
          path+=`${connected ? " L" : " M"}${x} ${y}`;
          connected=true;
          points.push({x,y,value:v,time,showLabel});
        });
        svg.append(svgNode("path", {d:path.trim(),class:"network-chart-line"}));
        for (const point of points) {
          const circle=svgNode("circle", {cx:point.x,cy:point.y,r:4,class:"network-chart-point"});
          circle.append(svgNode("title", {}, `${point.time.toLocaleString()} — ${new Date(Math.min(end,point.time.getTime()+width)).toLocaleString()} · ${format(point.value)}`));
          svg.append(circle);
          if(point.showLabel) svg.append(svgNode("text", {x:point.x,y:Math.max(14,point.y-10),"text-anchor":"middle",class:"network-chart-value"},format(point.value)));
        }
        chartScroll.append(svg);
        const intervalLabel = width < 3600000 ? `${width / 60000} 分钟` : width < 86400000 ? `${width / 3600000} 小时` : "1 天";
        section.append(chartScroll,element("p","muted small",`每点 ${intervalLabel} · ${new Date(start+first*width).toLocaleString()} — ${new Date(end).toLocaleString()} · 缺失数据时折线断开 · 每 30 秒自动刷新`));container.append(section);
      };
      chart("设备在线率",visibleBins.map((v)=>v.ticks ? 100*v.online/v.ticks : null),percentage,sum("ticks") ? 100*sum("online")/sum("ticks") : null);
      chart("下载流量（估算）",visibleBins.map((v)=>v.traffic ? v.rx : null),formatBytes,sum("traffic") ? sum("rx") : null);
      chart("上传流量（估算）",visibleBins.map((v)=>v.traffic ? v.tx : null),formatBytes,sum("traffic") ? sum("tx") : null);
      const latestWifi=(data.wifi || []).slice().sort((a,b)=>Date.parse(b.observed_at)-Date.parse(a.observed_at))[0];
      const wifiSection=element("div","network-stat-chart");
      const wifiHead=element("div","network-stat-heading"); wifiHead.append(element("h4","","Wi‑Fi 历史"),element("strong","network-stat-summary",latestWifi?.ssid || "未连接 Wi‑Fi")); wifiSection.append(wifiHead);
      if(!visibleBins.some((v)=>v.wifi.count || v.wifi.rxCount || v.wifi.txCount || v.wifi.channel != null)) { wifiSection.append(element("p","muted small","暂无 Wi‑Fi 历史数据。仅 Windows agnet 2.0.0 及以上版本会采集当前已连接的 Wi‑Fi；不会扫描周边热点。")); }
      else {
        const wifiMeta=element("p","muted small",`最新：${latestWifi?.ssid || "SSID 未提供"}${latestWifi?.channel != null ? ` · 信道 ${latestWifi.channel}` : ""}${latestWifi?.frequency_mhz ? ` · ${latestWifi.frequency_mhz} MHz` : ""}${latestWifi?.receive_mbps ? ` · 下行 ${latestWifi.receive_mbps.toFixed(0)} Mbps` : ""}${latestWifi?.transmit_mbps ? ` · 上行 ${latestWifi.transmit_mbps.toFixed(0)} Mbps` : ""}`); wifiSection.append(wifiMeta); container.append(wifiSection);
        chart("Wi‑Fi 信号强度",visibleBins.map((v)=>v.wifi.count?v.wifi.signal/v.wifi.count:null),(v)=>`${v.toFixed(0)}%`,visibleBins.some((v)=>v.wifi.count)?visibleBins.reduce((n,v)=>n+v.wifi.signal,0)/visibleBins.reduce((n,v)=>n+v.wifi.count,0):null);
        const wifiRates=visibleBins.map((v)=>Math.max(v.wifi.rxCount?v.wifi.rx/v.wifi.rxCount:0,v.wifi.txCount?v.wifi.tx/v.wifi.txCount:0) || null);
        const availableWifiRates=wifiRates.filter((v)=>v!=null);
        const averageWifiRate=availableWifiRates.length?availableWifiRates.reduce((a,b)=>a+b,0)/availableWifiRates.length:null;
        chart("Wi‑Fi 链路速率（采样均值）",wifiRates,(v)=>`${v.toFixed(0)} Mbps`,averageWifiRate);
      }
      const pingSeries = [];
      for (const [key, title, color] of [["server", "服务器", "#72c8ff"], ["gateway", "默认网关", "#78dba9"], ["internet", "news.qq.com", "#ffbd70"]]) {
        const total = visibleBins.reduce((n, bin) => n + bin[key].total, 0);
        const success = visibleBins.reduce((n, bin) => n + bin[key].success, 0);
        const measured = visibleBins.reduce((n, bin) => n + bin[key].measured, 0);
        const latency = visibleBins.reduce((n, bin) => n + bin[key].latency, 0);
        const latest=(data.pings || []).filter((entry)=>entry.target===key).sort((a,b)=>Date.parse(b.observed_at)-Date.parse(a.observed_at))[0];
        const current=latest && Date.now()-Date.parse(latest.observed_at)<=120000 ? latest : null;
        pingSeries.push({key,title,color, rate:total ? 100*success/total : null, latency:measured ? latency/measured : null,current});
      }
      const pingSection=element("div", "network-stat-chart");
      const pingHeading=element("div", "network-stat-heading");
      pingHeading.append(element("h4", "", "agnet 网络连通性"));
      const metricSwitch=element("div", "network-metric-switch");
      for(const [metric,label] of [["latency","延迟"],["rate","连通率"]]) {
        const button=element("button","ghost compact",label); button.type="button";
        button.setAttribute("aria-pressed",String(pingMetric===metric));
        button.addEventListener("click",()=>{if(pingMetric!==metric){pingMetric=metric;void loadNetworkStats(id,{silent:true});}});
        metricSwitch.append(button);
      }
      pingHeading.append(metricSwitch); pingSection.append(pingHeading);
      const legend=element("div", "ping-chart-legend");
      for (const series of pingSeries) {
        const item=element("div", "ping-chart-legend-item");
        const dot=element("span", "ping-chart-dot"); dot.style.backgroundColor=series.color;
        const status=series.current ? (series.current.success ? "正常" : "检测失败") : "无近期数据";
        const recent=series.current?.latency_ms != null ? ` · 最新 ${series.current.latency_ms.toFixed(1)} ms` : "";
        item.append(dot, element("strong", "", series.title), element("span", "", `${status}${recent} · 时段连通率 ${series.rate == null ? "—" : percentage(series.rate)} · 平均延迟 ${series.latency == null ? "—" : series.latency.toFixed(1) + " ms"}`));
        legend.append(item);
      }
      pingSection.append(legend);
      if (!pingSeries.some((series) => series[pingMetric] != null)) {
        pingSection.append(element("p", "muted small", pingMetric === "latency" && pingSeries.some((series) => series.rate != null) ? "当前时段没有可用的成功响应延迟。" : "暂无 agnet Ping 数据；设备更新后开始采集。"));
      } else {
        const pingFirst = visibleBins.findIndex((bin)=>pingSeries.some(({key})=>bin[key][pingMetric === "rate" ? "total" : "measured"]));
        const pingBins = visibleBins.slice(pingFirst);
        const ns="http://www.w3.org/2000/svg";
        const node=(name,attrs={},text=null)=>{const el=document.createElementNS(ns,name); for(const [k,v] of Object.entries(attrs)) el.setAttribute(k,String(v)); if(text!==null) el.textContent=text; return el;};
        const svg=node("svg",{viewBox:`0 0 ${chartWidth} 220`,width:"100%",height:220,role:"img","aria-label":`服务器、默认网关与 news.qq.com 的 Ping ${pingMetric==="rate"?"连通率":"延迟"}`});
        const latencyMax=Math.max(1,...pingBins.flatMap((bin)=>pingSeries.map(({key})=>bin[key].measured ? bin[key].latency/bin[key].measured : 0)));
        for(let n=0;n<=4;n++) {
          const y=28+n*35;
          const label=pingMetric==="rate"?`${100-n*25}%`:`${(latencyMax*(4-n)/4).toFixed(1)} ms`;
          svg.append(node("line",{x1:60,y1:y,x2:chartWidth-28,y2:y,class:"network-chart-grid"}),node("text",{x:55,y:y+4,"text-anchor":"end",class:"network-chart-axis"},label));
        }
        const xAt=(i)=>80+(pingBins.length>1?i*(chartWidth-110)/(pingBins.length-1):0);
        pingBins.forEach((_,i)=>{if(i!==0 && i!==pingBins.length-1 && i%labelStep(pingBins.length)!==0)return;const time=new Date(start+(first+pingFirst+i)*width);const label=width<86400000?time.toLocaleString([],{month:"numeric",day:"numeric",hour:"2-digit",minute:"2-digit"}):time.toLocaleDateString([],{month:"numeric",day:"numeric"});svg.append(node("text",{x:xAt(i),y:192,"text-anchor":"middle",class:"network-chart-axis"},label));});
        for(const series of pingSeries) {
          const metric=pingMetric;
          let path="",connected=false;const points=[];
          pingBins.forEach((bin,i)=>{
            const v=bin[series.key];const value=metric==="rate"?(v.total?100*v.success/v.total:null):(v.measured?v.latency/v.measured:null);
            if(value==null){connected=false;return;}
            const x=xAt(i),y=168-140*value/(metric==="rate"?100:latencyMax);
            path+=`${connected?" L":" M"}${x} ${y}`;connected=true;points.push({x,y,value,i});
          });
          svg.append(node("path",{d:path.trim(),class:"network-chart-line",style:`stroke:${series.color}`}));
          for(const point of points){const circle=node("circle",{cx:point.x,cy:point.y,r:metric==="rate"?4:3,fill:series.color,stroke:"var(--inset)","stroke-width":2});const time=new Date(start+(first+pingFirst+point.i)*width);circle.append(node("title",{},`${series.title} · ${time.toLocaleString()} · ${metric==="rate"?"连通率 "+percentage(point.value):"平均延迟 "+point.value.toFixed(1)+" ms"}`));svg.append(circle);}
        }
        const scroll=element("div","network-stat-scroll");scroll.append(svg);pingSection.append(scroll);
      }
      const pingInterval=width<3600000?`${width/60000} 分钟`:width<86400000?`${width/3600000} 小时`:"1 天";
      pingSection.append(element("p","muted small",`每点 ${pingInterval} · ${pingMetric==="latency"?"仅统计成功响应的平均延迟":"按检测次数计算连通率"} · 数据缺失时折线断开 · 每 30 秒刷新`));
      container.append(pingSection);
    } catch(error) { if(request===networkRequest && id===currentClientId) { message.textContent=error.message; byId("device-uptime-rate").textContent="总在线率：暂无数据"; } }
  }

  setInterval(() => {
    if (!document.hidden && !dashboardView.hidden && detailTab === "network" && currentClientId) {
      void loadNetworkStats(currentClientId, { silent: true });
    }
  }, 30000);

  const probeDialog = byId("probe-dialog");
  let generatedProbe = null;
  let selectedProbeKey = null;
  function probeServerUrl() {
    const url = new URL(byId("probe-server-url").value.trim());
    if (!/^https?:$/.test(url.protocol) || url.username || url.password || url.search || url.hash || (url.pathname !== "/" && url.pathname !== "")) throw new Error("请输入完整的服务器根地址，例如 http://10.100.20.51:8787");
    return url;
  }
  function showProbeDetails(data) {
    selectedProbeKey = data.id;
    byId("probe-created").hidden = true;
    byId("probe-recover").hidden = true;
    byId("probe-token").value = "";
    byId("probe-command-windows").value = "";
    generatedProbe = null;
    if (!data.token) { byId("probe-recover-title").textContent = data.name; byId("probe-recover").hidden = false; return; }
    const url = probeServerUrl();
    const query = `server_url=${encodeURIComponent(url.origin)}&auto_update=${Boolean(data.auto_update)}`;
    const windowsUrl = `${url.origin}/api/probe/install/windows/${data.token}?${query}`;
    generatedProbe = true;
    byId("probe-detail-title").textContent = `${data.name} · ${data.scope === "single" ? "单台设备" : "通用密钥"} · 自动更新${data.auto_update ? "已开启" : "已关闭"}`;
    byId("probe-token").value = data.token;
    byId("probe-command-windows").value = `Invoke-RestMethod -Uri '${windowsUrl.replace(/'/g, "''")}' | Invoke-Expression`;
    byId("probe-command-uninstall").value = "& (Join-Path ${env:ProgramFiles(x86)} 'FurnaceEE Agnet\\furnace-agnet.exe') uninstall";
    byId("probe-created").hidden = false;
  }
  async function loadProbeKeys() {
    const container = byId("probe-keys");
    clear(container);
    const data = await api("/api/admin/probe-keys");
    if (!data.keys.length) { container.append(element("p", "muted small", "尚未创建密钥")); return; }
    for (const key of data.keys) {
      const row = element("div", "live-row");
      const open = element("button", "probe-key-open", `${key.name} · ${key.scope === "single" ? "单台" : "通用"} · ${key.device_count} 台${key.bound_client_id ? ` · ${key.bound_client_id}` : ""}`);
      open.type = "button";
      open.addEventListener("click", async () => {
        try { showProbeDetails(await api(`/api/admin/probe-keys/${key.id}`)); }
        catch (error) { showToast(error.message); }
      });
      row.append(open);
      const revoke = element("button", "danger compact", "撤销");
      revoke.type = "button";
      revoke.addEventListener("click", async () => {
        if (!window.confirm(`撤销密钥“${key.name}”？使用它的agnet将停止上报。`)) return;
        try { await api(`/api/admin/probe-keys/${key.id}`, { method: "DELETE" }); await loadProbeKeys(); showToast("密钥已撤销"); } catch (error) { showToast(error.message); }
      });
      row.append(revoke); container.append(row);
    }
  }
  byId("probe-management-button").addEventListener("click", async () => {
    byId("probe-server-url").value = window.location.origin;
    showPage("probe-dialog", "probe-management-button");
    try { const [proxy, rules] = await Promise.all([api("/api/admin/agnet-proxy"), api("/api/admin/alert-rules")]); byId("agnet-proxy-enabled").checked = proxy.enabled; byId("agnet-proxy-url").value = proxy.url; byId("alert-offline-minutes").value=rules.offline_minutes; byId("alert-disk-percent").value=rules.disk_free_percent; byId("alert-ping-failures").value=rules.ping_failures; await loadProbeKeys(); } catch (error) { showToast(error.message); }
  });
  byId("save-alert-rules").addEventListener("click", async () => {
    const button=byId("save-alert-rules"); button.disabled=true;
    try { await api("/api/admin/alert-rules", {method:"PUT",headers:{"Content-Type":"application/json"},body:JSON.stringify({offline_minutes:Number(byId("alert-offline-minutes").value),disk_free_percent:Number(byId("alert-disk-percent").value),ping_failures:Number(byId("alert-ping-failures").value)})}); showToast("告警设置已保存"); } catch(error) { showToast(error.message); } finally { button.disabled=false; }
  });
  byId("save-agnet-proxy").addEventListener("click", async () => {
    const button = byId("save-agnet-proxy"); button.disabled = true;
    try { const result = await api("/api/admin/agnet-proxy", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ enabled: byId("agnet-proxy-enabled").checked, url: byId("agnet-proxy-url").value.trim() }) }); byId("agnet-proxy-url").value = result.url; showToast("下载设置已保存"); }
    catch (error) { showToast(error.message); } finally { button.disabled = false; }
  });
  byId("close-probe").addEventListener("click", showDashboardPage);
  byId("probe-server-url").addEventListener("change", async () => {
    if (selectedProbeKey === null) return;
    try { showProbeDetails(await api(`/api/admin/probe-keys/${selectedProbeKey}`)); } catch (error) { showToast(error.message); }
  });
  byId("create-probe-key").addEventListener("click", async () => {
    try {
      const url = probeServerUrl();
      const name = byId("probe-key-name").value.trim();
      if (!name) throw new Error("请输入密钥名称");
      const autoUpdate = byId("probe-create-auto-update").checked;
      const data = await api("/api/admin/probe-keys", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ name, scope: byId("probe-key-scope").value, server_url: url.origin, auto_update: autoUpdate }) });
      showProbeDetails({ ...data, name, scope: byId("probe-key-scope").value, auto_update: autoUpdate });
      await loadProbeKeys();
    } catch (error) { showToast(error.message); }
  });
  async function copyProbeCommand(id) {
    if (!generatedProbe) return;
    const field = byId(id);
    try { await navigator.clipboard.writeText(field.value); showToast("安装命令已复制"); }
    catch { field.focus(); field.select(); if (document.execCommand("copy")) showToast("安装命令已复制"); else showToast("请手动复制所选命令"); }
  }
  byId("copy-probe-windows").addEventListener("click", () => copyProbeCommand("probe-command-windows"));
  byId("copy-probe-uninstall").addEventListener("click", () => copyProbeCommand("probe-command-uninstall"));
  byId("confirm-probe-recover").addEventListener("click", async () => {
    if (selectedProbeKey === null) return;
    const token = byId("probe-recover-token").value.trim();
    try {
      await api(`/api/admin/probe-keys/${selectedProbeKey}/recover`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ token }) });
      byId("probe-recover-token").value = "";
      showProbeDetails(await api(`/api/admin/probe-keys/${selectedProbeKey}`));
      await loadProbeKeys();
      showToast("密钥已恢复");
    } catch (error) { showToast(error.message); }
  });
  byId("refresh-button").addEventListener("click", () => loadClients());
  byId("favorite-button").addEventListener("click", () => { if(!currentClientId)return; if(favorites.has(currentClientId)) favorites.delete(currentClientId); else favorites.add(currentClientId); saveIds(FAVORITES_KEY,[...favorites]); renderDetails({client:currentClient,snapshots}); renderClients(); });
  byId("device-view-toggle").addEventListener("click", () => { compactDevices = !compactDevices; DEVICE_ROW = compactDevices ? 72 : 138; deviceList.classList.toggle("compact-devices", compactDevices); byId("device-view-toggle").textContent = compactDevices ? "舒展视图" : "紧凑视图"; renderClients({resetScroll:true}); });
  byId("dashboard-nav-button").addEventListener("click", showDashboardPage);
  const operationsDialog = byId("operations-dialog");
  const selectedTaskDevices = new Set();
  function taskFilteredProbes() { const query=byId("task-device-search").value.trim().toLocaleLowerCase();return clients.filter(c=>c.client_kind==="probe"&&[c.client_id,c.note,c.hostname,c.os_name].filter(Boolean).join(" ").toLocaleLowerCase().includes(query)); }
  function renderTaskDevices() {
    const list=byId("task-device-list"); clear(list);
    const probes=taskFilteredProbes();
    for(const client of probes){const label=element("label","ops-device-option");const check=document.createElement("input");check.type="checkbox";check.checked=selectedTaskDevices.has(client.client_id);check.addEventListener("change",()=>{if(check.checked)selectedTaskDevices.add(client.client_id);else selectedTaskDevices.delete(client.client_id);renderTaskDevices();});label.append(check,element("span","",client.note||client.hostname||client.client_id),element("small","muted",`${client.os_name||"系统未知"} · ${client.app_version||"版本未知"}`));list.append(label);}
    if(!probes.length)list.append(element("p","muted small",query?"没有匹配的 agnet 设备":"暂无 agnet 设备"));
    byId("task-selection-count").textContent=`已选 ${selectedTaskDevices.size} 台`;
  }
  async function loadOperations() {
    const [groups, tags, tasks, retention, audit, software, baselines, summary] = await Promise.all([api("/api/admin/groups"), api("/api/admin/tags"), api("/api/admin/tasks"), api("/api/admin/retention"), api("/api/admin/audit"), api("/api/software"), api("/api/admin/software-baselines"), api("/api/admin/operations/summary")]);
    const opsKpis=byId("operations-kpis");clear(opsKpis);for(const [label,value,tone] of [["探针在线",`${summary.endpoints.online}/${summary.endpoints.probes}`,"good"],["活动告警",String(summary.alerts.active),summary.alerts.active?"warn":"good"],["待执行任务",String(summary.tasks.pending),""],["近 7 日失败",String(summary.tasks.failed_7d),summary.tasks.failed_7d?"warn":"good"]]){const card=element("div",`ops-kpi ${tone}`);card.append(element("span","",label),element("strong","",value));opsKpis.append(card);}
    renderTaskDevices();
    const fillClients=(id)=>{const select=byId(id),value=select.value;clear(select);select.append(element("option","","选择设备"));for(const client of clients){const option=element("option","",`${client.note||client.hostname||client.client_id} · ${client.client_id.slice(0,8)}`);option.value=client.client_id;select.append(option);}if([...select.options].some(o=>o.value===value))select.value=value;};fillClients("group-client-select");fillClients("tag-client-select");
    const groupSelect=byId("group-select"),previousGroup=groupSelect.value;clear(groupSelect);groupSelect.append(element("option","","选择分组"));for(const group of groups.groups){const option=element("option","",group.name);option.value=group.id;groupSelect.append(option);}groupSelect.value=previousGroup;
    const groupList=byId("group-list"); clear(groupList);
    if (!groups.groups.length) groupList.append(element("p","muted small","尚未创建分组"));
    for (const group of groups.groups) { const row=element("div","ops-entity-row");const swatch=element("span","ops-color-dot","");swatch.style.background=group.color;row.append(swatch,element("strong","",group.name),element("span","muted small",`${group.device_count} 台`));const removeMember=element("button","ghost compact","移出所选设备");removeMember.type="button";removeMember.addEventListener("click",async()=>{const clientId=byId("group-client-select").value;if(!clientId){showToast("先选择要移出的设备");return;}try{await api(`/api/admin/groups/${group.id}/members`,{method:"DELETE",headers:{"Content-Type":"application/json"},body:JSON.stringify({client_id:clientId})});await loadOperations();showToast("设备已移出分组");}catch(e){showToast(e.message)}});const del=element("button","danger compact","删除分组");del.type="button";del.addEventListener("click",async()=>{try{await api(`/api/admin/groups/${group.id}`,{method:"DELETE"});await loadOperations();}catch(e){showToast(e.message)}});row.append(removeMember,del);groupList.append(row); }
    const tagSelect=byId("tag-select"); clear(tagSelect); tagSelect.append(element("option","","选择标签")); for(const tag of tags.tags){const option=element("option","",tag.name);option.value=tag.id;tagSelect.append(option);} const tagList=byId("tag-list");clear(tagList);if(!tags.tags.length)tagList.append(element("p","muted small","尚未创建标签"));for(const tag of tags.tags){const row=element("div","ops-entity-row");const dot=element("span","ops-color-dot","");dot.style.background=tag.color;row.append(dot,element("strong","",tag.name),element("span","muted small",`${tag.device_count} 台`));const removeMember=element("button","ghost compact","移除所选设备");removeMember.type="button";removeMember.addEventListener("click",async()=>{const client_id=byId("tag-client-select").value;if(!client_id){showToast("先选择要移除标签的设备");return;}try{await api(`/api/admin/tags/${tag.id}/members`,{method:"DELETE",headers:{"Content-Type":"application/json"},body:JSON.stringify({client_id})});await loadOperations();showToast("标签已从设备移除");}catch(e){showToast(e.message)}});const del=element("button","danger compact","删除标签");del.type="button";del.addEventListener("click",async()=>{try{await api(`/api/admin/tags/${tag.id}`,{method:"DELETE"});await loadOperations();}catch(e){showToast(e.message)}});row.append(removeMember,del);tagList.append(row);}
    const taskList=byId("task-list"),taskStatuses={queued:"排队中",issued:"已下发",done:"已完成",failed:"失败"};clear(taskList); if(!tasks.tasks.length)taskList.append(element("p","muted small","暂无任务。勾选设备并执行操作后，任务会显示在这里。"));for(const task of tasks.tasks.slice(0,12)){const row=element("div","ops-task-row");row.append(element("strong","",`#${task.id} · ${task.kind}`),element("span",`ops-status ${task.status}`,taskStatuses[task.status]||task.status),element("span","muted small",`${task.done}/${task.targets} 台完成`),element("time","muted small",formatTime(task.requested_at)));taskList.append(row);}
    const softwareList=byId("software-list");clear(softwareList); for(const item of software.items.sort((a,b)=>b.devices-a.devices||a.name.localeCompare(b.name)).slice(0,50)){softwareList.append(element("p","muted small",`${item.name}${item.version ? ` ${item.version}` : ""} · ${item.devices} 台${item.publisher ? ` · ${item.publisher}` : ""}`));}
    const baselineList=byId("baseline-list");clear(baselineList); if(!baselines.items.length) baselineList.append(element("p","muted small","尚未建立软件基线")); for(const base of baselines.items){const row=element("div","network-stat-chart");row.append(element("strong","",base.name),element("span","muted small",`${base.mode === "required" ? "必须安装" : "禁止安装"} · ${base.program_name}${base.required_version ? ` ${base.required_version}` : ""}`));const del=element("button","danger compact","删除");del.type="button";del.addEventListener("click",async()=>{try{await api(`/api/admin/software-baselines/${base.id}`,{method:"DELETE"});await loadOperations();}catch(e){showToast(e.message)}});row.append(del);baselineList.append(row);}
    const opsSummary=byId("operations-summary"); if(opsSummary) opsSummary.textContent=`健康 ${summary.health_score}/100 · 更新于 ${formatTime(summary.generated_at)}`;
    byId("retention-telemetry").value=retention.telemetry_days;byId("retention-events").value=retention.events_days;byId("retention-snapshots").value=retention.snapshots_per_device;
    const auditList=byId("audit-list");clear(auditList);for(const entry of audit.entries.slice(0,12)){auditList.append(element("p","muted small",`${formatTime(entry.created_at)} · ${entry.action} · ${entry.subject}`));}
  }
  byId("operations-button").addEventListener("click",()=>{showPage("operations-dialog", "operations-button");void loadOperations().catch(e=>showToast(e.message));});
  byId("close-operations").addEventListener("click",showDashboardPage);
  document.querySelectorAll("[data-ops-tab]").forEach(button=>button.addEventListener("click",()=>{const tab=button.dataset.opsTab;document.querySelectorAll("[data-ops-tab]").forEach(item=>item.classList.toggle("active",item===button));document.querySelectorAll("[data-ops-panel]").forEach(panel=>panel.hidden=panel.dataset.opsPanel!==tab);}));
  byId("task-device-search").addEventListener("input",renderTaskDevices);
  byId("task-select-filtered").addEventListener("click",()=>{for(const client of taskFilteredProbes())selectedTaskDevices.add(client.client_id);renderTaskDevices();});
  byId("task-select-online").addEventListener("click",()=>{for(const client of taskFilteredProbes())if(isOnline(client))selectedTaskDevices.add(client.client_id);renderTaskDevices();});
  byId("task-clear-selection").addEventListener("click",()=>{selectedTaskDevices.clear();renderTaskDevices();});
  byId("assign-group").addEventListener("click",async()=>{try{const group=byId("group-select").value,client_id=byId("group-client-select").value;if(!group||!client_id)throw new Error("请选择分组和设备");await api(`/api/admin/groups/${group}/members`,{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({client_id})});await loadOperations();showToast("设备已加入分组");}catch(e){showToast(e.message)}});
  byId("create-group").addEventListener("click",async()=>{try{const name=byId("group-name").value.trim();if(!name)throw new Error("请输入分组名称");await api("/api/admin/groups",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({name,color:byId("group-color").value})});byId("group-name").value="";await loadOperations();showToast("分组已创建");}catch(e){showToast(e.message)}});
  byId("create-tag").addEventListener("click",async()=>{try{const name=byId("tag-name").value.trim();if(!name)throw new Error("请输入标签名称");await api("/api/admin/tags",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({name,color:byId("tag-color").value})});byId("tag-name").value="";await loadOperations();showToast("标签已创建");}catch(e){showToast(e.message)}});
  byId("assign-tag").addEventListener("click",async()=>{try{const client_id=byId("tag-client-select").value,tag=byId("tag-select").value;if(!client_id||!tag)throw new Error("请选择设备和标签");await api(`/api/admin/tags/${tag}/members`,{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({client_id})});showToast("标签已添加到设备");await loadOperations();}catch(e){showToast(e.message)}});
  byId("create-baseline").addEventListener("click",async()=>{try{const name=byId("baseline-name").value.trim(),program_name=byId("baseline-program").value.trim();if(!name||!program_name)throw new Error("请输入基线名称和软件名称");await api("/api/admin/software-baselines",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({name,program_name,mode:byId("baseline-mode").value})});byId("baseline-name").value="";byId("baseline-program").value="";await loadOperations();showToast("软件基线已创建");}catch(e){showToast(e.message)}});
  document.querySelectorAll(".task-button").forEach(button=>button.addEventListener("click",async()=>{try{const client_ids=[...selectedTaskDevices];if(!client_ids.length)throw new Error("请先勾选需要操作的 agnet 设备");await api("/api/admin/tasks",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({kind:button.dataset.task,client_ids})});await loadOperations();showToast(`已创建任务，目标 ${client_ids.length} 台设备`);}catch(e){showToast(e.message)}}));
  byId("save-retention").addEventListener("click",async()=>{try{await api("/api/admin/retention",{method:"PUT",headers:{"Content-Type":"application/json"},body:JSON.stringify({telemetry_days:Number(byId("retention-telemetry").value),events_days:Number(byId("retention-events").value),snapshots_per_device:Number(byId("retention-snapshots").value)})});showToast("保留策略已保存");}catch(e){showToast(e.message)}});
  function applyAttentionFilter(status, change) {
    clearTimeout(searchTimer); searchRequest += 1;
    deviceSearch.value = ""; snapshotMatches = new Set(); latestSnapshotMatches = new Set();
    deviceView = { ...DEVICE_VIEW_DEFAULTS, status, change };
    syncDeviceControls(); saveDeviceView(); renderClients({ resetScroll: true });
    byId("device-search").focus();
  }
  byId("attention-offline").addEventListener("click", () => applyAttentionFilter("offline", "all"));
  byId("attention-changed").addEventListener("click", () => applyAttentionFilter("all", "changed"));
  for (const [index, tab] of ["live", "hardware", "serials", "parts", "network", "events", "history"].entries()) {
    const button = byId(`detail-tab-${tab}`);
    button.addEventListener("click", () => selectDetailTab(tab));
    button.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
      event.preventDefault();
      const tabs = ["live", "hardware", "serials", "parts", "network", "events", "history"];
      selectDetailTab(tabs[(index + (event.key === "ArrowRight" ? 1 : -1) + tabs.length) % tabs.length], true);
    });
  }
  serverUpdateButton.addEventListener("click", onServerUpdateClick);
  byId("logout-button").addEventListener("click", () => logout());
  compareButton.addEventListener("click", compareSelected);
  noteButton.addEventListener("click", openNoteDialog);
  byId("close-note").addEventListener("click", () => noteDialog.close());
  byId("cancel-note").addEventListener("click", () => noteDialog.close());
  byId("confirm-note").addEventListener("click", confirmNote);
  noteDialog.addEventListener("close", () => { noteTarget = null; });
  noteInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") { event.preventDefault(); confirmNote(); }
  });
  deleteButton.addEventListener("click", openDeleteDialog);
  byId("close-delete").addEventListener("click", () => deleteDialog.close());
  byId("cancel-delete").addEventListener("click", () => deleteDialog.close());
  byId("confirm-delete").addEventListener("click", confirmDelete);
  deleteDialog.addEventListener("close", () => { deleteTarget = null; });
  byId("close-json").addEventListener("click", () => jsonDialog.close());
  byId("copy-json").addEventListener("click", copyJson);
  jsonDialog.addEventListener("close", () => { currentJson = ""; });
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && !dashboardView.hidden) void refreshLive();
  });
  syncDeviceControls();
  if (credentials) {
    showDashboard();
    loadClients(null);
    startPolling();
  } else {
    usernameInput.focus();
  }
})();
