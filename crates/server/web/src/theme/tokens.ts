export type ThemeName = 'glass' | 'dark' | 'warm' | 'light';
export type ThemePreference = ThemeName | 'system';

export interface Palette {
  primary: string;
  success: string;
  warning: string;
  background: string;
  container: string;
  elevated: string;
  text: string;
  border: string;
}

export const THEME_OPTIONS: { value: ThemePreference; label: string }[] = [
  { value: 'glass', label: '玻璃' },
  { value: 'dark', label: '深色' },
  { value: 'warm', label: '暖灰' },
  { value: 'light', label: '浅色' },
  { value: 'system', label: '跟随系统' },
];

export const THEME_META: Record<ThemeName, string> = {
  dark: '#141820',
  warm: '#1f1b18',
  glass: '#141820',
  light: '#f5f7fa',
};

export const PALETTES: Record<ThemeName, Palette> = {
  glass: { primary: '#5d9eea', success: '#54c899', warning: '#e9a657', background: '#141820', container: '#1d2430', elevated: '#252f3d', text: '#f2f5f9', border: '#344152' },
  dark: { primary: '#5d9eea', success: '#54c899', warning: '#e9a657', background: '#141820', container: '#1d2430', elevated: '#252f3d', text: '#f2f5f9', border: '#344152' },
  warm: { primary: '#d8965b', success: '#5cbf8a', warning: '#e7b15d', background: '#1f1b18', container: '#29231e', elevated: '#312a24', text: '#f6eee7', border: '#4a3f35' },
  light: { primary: '#1677ff', success: '#1f9d70', warning: '#d48806', background: '#f5f7fa', container: '#ffffff', elevated: '#ffffff', text: '#1f2329', border: '#d9dfe7' },
};

/** 玻璃主题仅改变画布背景，组件对比度仍由 antd token 控制。 */
export const GLASS_BACKGROUND = 'radial-gradient(circle at 15% 0, #385777 0, transparent 35%), radial-gradient(circle at 90% 20%, #493d67 0, transparent 28%), #141820';

/** 间距 / 圆角 / 字号等布局令牌，作为 CSS 变量的唯一来源。 */
export const LAYOUT_TOKENS = {
  radiusSm: '6px',
  radiusMd: '8px',
  radiusLg: '12px',
  spaceXs: '4px',
  spaceSm: '8px',
  spaceMd: '16px',
  spaceLg: '24px',
  contentMaxWidth: '1760px',
  siderWidth: '224px',
  siderCollapsedWidth: '64px',
  topbarHeight: '60px',
};

export function resolveTheme(preference: string, prefersLight: boolean): ThemeName {
  if (preference === 'system') return prefersLight ? 'light' : 'dark';
  return preference in PALETTES ? (preference as ThemeName) : 'glass';
}

export const FONT_FAMILY = 'Inter,-apple-system,BlinkMacSystemFont,"Segoe UI","Microsoft YaHei",sans-serif';

/** 把当前主题同步到文档属性与 CSS 变量，CSS 不再重复维护色板。 */
export function applyThemeToDocument(theme: ThemeName): void {
  const root = document.documentElement;
  const palette = PALETTES[theme];
  root.setAttribute('theme-mode', theme);
  root.setAttribute('data-theme', theme);
  root.style.colorScheme = theme === 'light' ? 'light' : 'dark';
  root.style.setProperty('--furnace-bg', palette.background);
  root.style.setProperty('--furnace-container', palette.container);
  root.style.setProperty('--furnace-elevated', palette.elevated);
  root.style.setProperty('--furnace-text', palette.text);
  root.style.setProperty('--furnace-border', palette.border);
  root.style.setProperty('--furnace-primary', palette.primary);
  root.style.setProperty('--furnace-glass-bg', GLASS_BACKGROUND);
  document.querySelector('meta[name="color-scheme"]')?.setAttribute('content', theme === 'light' ? 'light' : 'dark');
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', THEME_META[theme]);
}

/** 生成 antd ConfigProvider 主题配置。 */
export function buildAntdTheme(theme: ThemeName) {
  const palette = PALETTES[theme];
  return {
    cssVar: true as const,
    token: {
      colorPrimary: palette.primary,
      colorSuccess: palette.success,
      colorWarning: palette.warning,
      colorBgBase: palette.background,
      colorBgContainer: palette.container,
      colorBgElevated: palette.elevated,
      colorText: palette.text,
      colorBorder: palette.border,
      borderRadius: 8,
      fontFamily: FONT_FAMILY,
    },
    components: {
      Layout: { headerBg: palette.container, siderBg: palette.container, bodyBg: palette.background },
      Card: { headerBg: 'transparent' },
      Table: { headerBg: palette.elevated },
    },
  };
}
