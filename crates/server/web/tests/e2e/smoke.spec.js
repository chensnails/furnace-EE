import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

const NOW = new Date().toISOString();
const CLIENTS = [
  {
    client_id: 'c1', hostname: 'PC-001', note: '财务电脑', os_name: 'Windows 11', app_version: '2.0.5', client_kind: 'probe',
    last_seen: NOW, manufacturer: 'Dell', model: 'OptiPlex', snapshot_count: 1, cpu_percent: 12.5, memory_percent: 40.2,
    part_change_versions: 0, ip_addresses: ['10.0.0.8'], mac_addresses: ['AA:BB:CC:DD:EE:FF'],
  },
  {
    client_id: 'c2', hostname: 'PC-002', note: '研发电脑', os_name: 'Windows 10', app_version: '2.0.5', client_kind: 'probe',
    last_seen: '2020-01-01T00:00:00Z', manufacturer: 'Lenovo', model: 'ThinkCentre', snapshot_count: 0, cpu_percent: 0, memory_percent: 0,
    part_change_versions: 0, ip_addresses: [], mac_addresses: [],
  },
];
const ALERTS = [{ client_id: 'c1', name: '财务电脑', kind: 'offline', updated_at: NOW }];

async function mockApi(page) {
  await page.route('**/api/**', async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname;
    let body = {};
    if (path === '/api/clients') body = { clients: CLIENTS };
    else if (path === '/api/alerts') body = { alerts: ALERTS };
    else if (path === '/api/events') body = { events: [] };
    else if (path === '/api/admin/groups') body = { groups: [] };
    else if (path === '/api/admin/tags') body = { tags: [] };
    else if (path === '/api/clients/c1') body = { client: CLIENTS[0], snapshots: [] };
    else if (path.endsWith('/telemetry')) body = { samples: [] };
    else if (path === '/api/admin/operations/summary') body = { health_score: 88 };
    else if (path === '/api/admin/tasks') body = request.method() === 'POST' ? { ok: true } : { tasks: [] };
    else if (path === '/api/admin/software-baselines') body = { items: [] };
    else if (path === '/api/admin/software-baselines/results') body = { items: [] };
    else if (path === '/api/software') body = { items: [] };
    else if (path.startsWith('/api/search')) body = { latest_ids: [], historical_ids: [] };
    else if (path.startsWith('/api/admin/alerts/')) body = { ok: true };
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
  });
}

async function loginContext(page) {
  await mockApi(page);
  await page.addInitScript(() => {
    sessionStorage.setItem('furnace-server.credentials', btoa('admin:password-123'));
  });
}

test.describe('桌面端核心流程', () => {
  test('登录后进入设备中心并显示真实连接状态', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', '仅桌面项目运行');
    await mockApi(page);
    await page.goto('/ant/#/devices');
    await expect(page.getByRole('heading', { level: 1, name: '登录控制台' })).toBeVisible();
    await page.getByLabel('用户名').fill('admin');
    await page.getByLabel('密码').fill('password-123');
    await page.getByRole('button', { name: '进入控制台' }).click();
    await expect(page.getByRole('heading', { level: 1, name: '设备中心' })).toBeVisible();
    await expect(page.getByText('服务已连接')).toBeVisible();
    await expect(page.getByText('财务电脑')).toBeVisible();
  });

  test('设备筛选、打开详情与 URL 同步', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', '仅桌面项目运行');
    await loginContext(page);
    await page.goto('/ant/#/devices');
    await expect(page.getByText('财务电脑')).toBeVisible();
    await page.getByLabel('搜索设备').fill('财务');
    await expect(page).toHaveURL(/q=/);
    await expect(page.getByText('研发电脑')).toHaveCount(0);
    await page.getByRole('button', { name: /财务电脑/ }).first().click();
    await expect(page).toHaveURL(/#\/devices\/c1/);
    await expect(page.getByRole('heading', { level: 1, name: '财务电脑' })).toBeVisible();
    await page.getByRole('button', { name: /返回设备列表/ }).click();
    await expect(page.getByLabel('搜索设备')).toHaveValue('财务');
  });

  test('统计卡片筛选、清除及设备信息紧凑排列', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', '仅桌面项目运行');
    await loginContext(page);
    await page.goto('/ant/#/devices');
    await expect(page.getByText('财务电脑')).toBeVisible();
    const cell = page.locator('.device-cell').filter({ hasText: '财务电脑' });
    const dot = await cell.locator('.state-dot').boundingBox();
    const name = await cell.locator('b').boundingBox();
    expect(Math.abs((dot.y + dot.height / 2) - (name.y + name.height / 2))).toBeLessThan(8);
    await page.getByRole('button', { name: /当前在线/ }).click();
    await expect(page.getByText('研发电脑')).toHaveCount(0);
    await expect(page.getByText('状态：在线')).toBeVisible();
    await page.getByRole('button', { name: '清空筛选' }).click();
    await expect(page.getByText('研发电脑')).toBeVisible();
    await page.getByRole('button', { name: /当前告警/ }).click();
    await expect(page).toHaveURL(/#\/alerts/);
  });

  test('告警确认与创建批量任务', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', '仅桌面项目运行');
    await loginContext(page);
    await page.goto('/ant/#/alerts');
    await expect(page.getByText('财务电脑')).toBeVisible();
    await page.getByRole('button', { name: /确\s*认/ }).first().click();
    await expect(page.getByRole('dialog', { name: '确认告警' })).toBeVisible();
    await page.getByRole('button', { name: '确认告警' }).click();
    await expect(page.getByText('告警已确认')).toBeVisible();

    await page.goto('/ant/#/operations');
    await expect(page.getByText('创建批量任务')).toBeVisible();
    await page.getByRole('row', { name: /财务电脑/ }).getByRole('checkbox').check();
    await page.getByRole('button', { name: '立即采集' }).click();
    await expect(page.getByText('任务已创建，agnet 下次轮询时执行')).toBeVisible();
  });

  test('主题切换仅保留暗黑与浅色', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', '仅桌面项目运行');
    await loginContext(page);
    await page.goto('/ant/#/devices');
    await page.getByLabel('界面主题').click();
    const options = page.locator('.ant-select-item-option');
    await expect(options).toHaveCount(2);
    await page.getByTitle('浅色').click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
    await page.getByLabel('界面主题').click();
    await page.getByTitle('深色玻璃').click();
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  });
});

test.describe('移动端适配', () => {
  test('设备详情在手机宽度内展示', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'mobile', '仅移动端项目运行');
    await loginContext(page);
    await page.goto('/ant/#/devices/c1?tab=network');
    await expect(page.getByRole('heading', { name: '历史网络统计' })).toBeVisible();
    const widths = await page.locator('.device-detail-workspace').evaluate((element) => ({ width: element.getBoundingClientRect().width, viewport: window.innerWidth }));
    expect(widths.width).toBeLessThanOrEqual(widths.viewport);
  });
  test('窄屏显示设备卡片列表与“更多”菜单', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'mobile', '仅移动端项目运行');
    await loginContext(page);
    await page.goto('/ant/#/devices');
    await expect(page.getByRole('heading', { level: 1, name: '设备中心' })).toBeVisible();
    await expect(page.getByRole('button', { name: '更多操作' })).toBeVisible();
    await page.getByRole('button', { name: '更多操作' }).click();
    await expect(page.getByText('退出登录')).toBeVisible();
    await expect(page.locator('.device-card-list')).toBeVisible();
  });

  test('网络图表适应手机、平板、桌面和超宽屏', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', '桌面项目调整视口覆盖全部宽度');
    await loginContext(page);
    await page.route('**/api/clients/c1/network-statistics/samples**', (route) => route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        total_ticks: 4, online_ticks: 3,
        samples: [{ observed_at: NOW, received_bytes: 2048, sent_bytes: 1024 }],
        wifi: [{ observed_at: NOW, signal_percent: 80, receive_mbps: 300, transmit_mbps: 50 }],
        pings: [{ observed_at: NOW, target: 'server', success: true, latency_ms: 2 }],
      }),
    }));
    for (const width of [320, 375, 768, 1024, 1440, 2560]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto('/ant/#/devices/c1?tab=network');
      const chart = page.getByRole('img', { name: /采样区间流量/ });
      await expect(chart).toBeVisible();
      const layout = await page.evaluate(() => ({
        viewport: window.innerWidth,
        document: document.documentElement.scrollWidth,
        chart: document.querySelector('.chart-canvas')?.clientWidth || 0,
        svg: document.querySelector('.chart-canvas svg')?.getBoundingClientRect().width || 0,
      }));
      expect(layout.document, `页面在 ${width}px 视口出现横向溢出`).toBeLessThanOrEqual(layout.viewport + 1);
      expect(Math.abs(layout.chart - layout.svg), `图表在 ${width}px 视口未填满容器`).toBeLessThanOrEqual(2);
    }
  });
});

test.describe('可访问性扫描（axe）', () => {
  const pages = [
    ['设备中心', '/ant/#/devices'], ['告警', '/ant/#/alerts'], ['运维工作台', '/ant/#/operations'],
    ['节点管理', '/ant/#/agents'], ['身份整理', '/ant/#/identity'], ['资产管理', '/ant/#/assets'], ['接口与令牌', '/ant/#/api'],
  ];
  for (const theme of ['dark', 'light']) {
    test(`登录页（${theme}）无 critical/serious 问题`, async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== 'desktop', '仅桌面项目运行');
      await mockApi(page);
      await page.addInitScript((value) => localStorage.setItem('furnace-ui.theme', value), theme);
      await page.goto('/ant/#/devices');
      await expect(page.getByRole('heading', { level: 1, name: '登录控制台' })).toBeVisible();
      const results = await new AxeBuilder({ page }).analyze();
      const serious = results.violations.filter((item) => ['critical', 'serious'].includes(item.impact));
      expect(serious.map((item) => `${item.id}: ${item.help}`)).toEqual([]);
    });
    for (const [title, url] of pages) {
      test(`${title}（${theme}）无 critical/serious 问题`, async ({ page }, testInfo) => {
        test.skip(testInfo.project.name !== 'desktop', '仅桌面项目运行');
        await loginContext(page);
        await page.addInitScript((value) => localStorage.setItem('furnace-ui.theme', value), theme);
        await page.goto(url);
        await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible();
        const results = await new AxeBuilder({ page }).analyze();
        const serious = results.violations.filter((item) => ['critical', 'serious'].includes(item.impact));
        expect(serious.map((item) => ({ id: item.id, help: item.help, nodes: item.nodes.map((node) => ({ target: node.target, summary: node.failureSummary })) })), `${title} (${theme})`).toEqual([]);
      });
    }
  }

  test('主要页面在手机和桌面视口内无横向页面溢出或运行时错误', async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'desktop', '桌面项目调整视口检查全部页面');
    await loginContext(page);
    const pageErrors = [];
    page.on('pageerror', (error) => pageErrors.push(error.message));
    const pages = [
      ['设备中心', '/ant/#/devices'], ['告警', '/ant/#/alerts'], ['运维工作台', '/ant/#/operations'],
      ['节点管理', '/ant/#/agents'], ['身份整理', '/ant/#/identity'], ['资产管理', '/ant/#/assets'], ['接口与令牌', '/ant/#/api'],
    ];
    for (const width of [375, 768, 1024, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      for (const [title, url] of pages) {
        await page.goto(url);
        await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible();
        const layout = await page.locator('.page-content').evaluate((element) => ({
          client: element.clientWidth,
          scroll: element.scrollWidth,
          overflowing: [...element.querySelectorAll('*')]
            .filter((child) => child.scrollWidth > child.clientWidth + 4)
            .slice(0, 8)
            .map((child) => ({ tag: child.tagName, className: typeof child.className === 'string' ? child.className : '', client: child.clientWidth, scroll: child.scrollWidth })),
          tabs: [...element.querySelectorAll('.card-toolbar .ant-tabs, .card-toolbar .ant-tabs-nav, .card-toolbar .ant-tabs-nav-wrap, .card-toolbar .ant-tabs-nav-list, .card-toolbar .ant-tabs-tab')].map((child) => ({ className: child.className, client: child.clientWidth, scroll: child.scrollWidth, rect: child.getBoundingClientRect().toJSON() })),
        }));
        expect(layout.scroll, `${title} 在 ${width}px 视口出现内容溢出：${JSON.stringify(layout)}`).toBeLessThanOrEqual(layout.client + 1);
      }
    }
    expect(pageErrors).toEqual([]);
  });
});
