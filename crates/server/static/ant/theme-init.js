// 首屏渲染前同步解析主题，避免先闪默认深色再切到用户选择的主题。
// 该文件为经典脚本，由 index.html 在 <head> 中同步加载（CSP script-src 'self' 允许）。
(function () {
  try {
    var THEMES = ['dark', 'light'];
    var META_COLOR = { dark: '#101010', light: '#edf3fb' };
    // 仅保留暗黑/浅色两套主题；旧偏好（glass/warm/system 等）统一回退到暗黑。
    var pref = localStorage.getItem('furnace-ui.theme') || localStorage.getItem('furnace-semi.theme') || 'dark';
    var resolved = THEMES.indexOf(pref) >= 0 ? pref : 'dark';
    var root = document.documentElement;
    root.setAttribute('data-theme', resolved);
    root.setAttribute('theme-mode', resolved);
    root.style.colorScheme = resolved === 'light' ? 'light' : 'dark';
    var scheme = document.querySelector('meta[name="color-scheme"]');
    if (scheme) scheme.setAttribute('content', resolved === 'light' ? 'light' : 'dark');
    var themeColor = document.querySelector('meta[name="theme-color"]');
    if (themeColor) themeColor.setAttribute('content', META_COLOR[resolved]);
  } catch (error) {
    /* 存储不可用时保持默认主题 */
  }
})();
