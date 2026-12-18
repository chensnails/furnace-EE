import { defineConfig, devices } from '@playwright/test';

// 端到端冒烟测试：针对生产构建产物（vite preview），接口在用例内用 page.route 模拟。
// 默认使用系统已安装的 Edge（Windows 开发机与 windows-latest CI 均自带），无需额外下载浏览器。
export default defineConfig({
  testDir: './tests/e2e',
  timeout: 30_000,
  retries: 0,
  reporter: [['list']],
  use: {
    baseURL: 'http://127.0.0.1:4173/ant/',
    channel: process.env.PLAYWRIGHT_CHANNEL || 'msedge',
    trace: 'retain-on-failure',
  },
  projects: [
    { name: 'desktop', use: { ...devices['Desktop Edge'], channel: process.env.PLAYWRIGHT_CHANNEL || 'msedge' } },
    { name: 'mobile', use: { ...devices['Pixel 7'], channel: process.env.PLAYWRIGHT_CHANNEL || 'msedge' } },
  ],
  webServer: {
    command: 'pnpm exec vite preview --port 4173 --strictPort --host 127.0.0.1',
    url: 'http://127.0.0.1:4173/ant/',
    reuseExistingServer: true,
    timeout: 60_000,
  },
});
