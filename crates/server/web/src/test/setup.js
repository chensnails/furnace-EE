import '@testing-library/jest-dom/vitest';
import { vi } from 'vitest';

// jsdom 缺少以下浏览器 API，antd 组件与自定义 hooks 会用到。
if (!window.matchMedia) {
  window.matchMedia = (query) => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  });
}
if (!window.ResizeObserver) {
  window.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}
if (!window.scrollTo) window.scrollTo = () => {};
if (!Element.prototype.scrollIntoView) Element.prototype.scrollIntoView = () => {};
window.getComputedStyle = window.getComputedStyle.bind(window);

vi.spyOn(console, 'error').mockImplementation((...args) => {
  const text = args.map(String).join(' ');
  if (text.includes('React act') || text.includes('not wrapped in act')) return;
  // 测试中保留真实错误输出，便于定位
  process.stderr.write(`${text}\n`);
});
