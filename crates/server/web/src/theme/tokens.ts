export type ThemeName = 'dark' | 'light';
export type ThemePreference = ThemeName;

export interface Palette {
  primary: string;
  success: string;
  warning: string;
  background: string;
  container: string;
  elevated: string;
  text: string;
  /** 次要/辅助文字，保证在容器背景上至少 4.5:1 对比度。 */
  textSecondary: string;
  border: string;
}

export const THEME_OPTIONS: { value: ThemePreference; label: string }[] = [
  { value: 'dark', label: '深色玻璃' },
  { value: 'light', label: '浅色玻璃' },
];

export const THEME_META: Record<ThemeName, string> = {
  dark: '#101010',
  light: '#edf3fb',
};

export const PALETTES: Record<ThemeName, Palette> = {
  dark: { primary: '#aebfd6', success: '#66d4ad', warning: '#f1bd78', background: '#111111', container: 'rgba(29, 29, 29, 0.96)', elevated: 'rgba(45, 45, 45, 0.98)', text: '#f5f5f5', textSecondary: '#bcbcbc', border: 'rgba(255, 255, 255, 0.15)' },
  light: { primary: '#1d4ed8', success: '#168b72', warning: '#b86a16', background: '#edf3fb', container: 'rgba(255, 255, 255, 0.72)', elevated: 'rgba(255, 255, 255, 0.94)', text: '#172033', textSecondary: '#52627a', border: 'rgba(73, 102, 145, 0.20)' },
};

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

/** 仅保留暗黑/浅色两套主题；旧版本存下的 glass / warm / system 等偏好统一回退到暗黑。 */
export function resolveTheme(preference: string | null | undefined): ThemeName {
  return preference === 'light' ? 'light' : 'dark';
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
  root.style.setProperty('--furnace-glass-surface', theme === 'light' ? 'rgba(255, 255, 255, 0.72)' : 'rgba(29, 29, 29, 0.96)');
  root.style.setProperty('--furnace-glass-strong', theme === 'light' ? 'rgba(248, 251, 255, 0.84)' : 'rgba(29, 29, 29, 0.97)');
  document.querySelector('meta[name="color-scheme"]')?.setAttribute('content', theme === 'light' ? 'light' : 'dark');
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', THEME_META[theme]);
}

/** 生成 antd ConfigProvider 主题配置。 */
export function buildAntdTheme(theme: ThemeName) {
  const palette = PALETTES[theme];
  return {
    cssVar: {} as const,
    token: {
      colorPrimary: palette.primary,
      colorSuccess: palette.success,
      colorWarning: palette.warning,
      colorBgBase: palette.background,
      colorBgContainer: palette.container,
      colorBgElevated: palette.elevated,
      colorText: palette.text,
      colorTextSecondary: palette.textSecondary,
      // 辅助说明文字统一提亮，避免默认半透明 tertiary 在深色背景上对比度不足。
      colorTextTertiary: palette.textSecondary,
      colorTextDescription: palette.textSecondary,
      colorBorder: palette.border,
      borderRadius: 8,
      fontFamily: FONT_FAMILY,
    },
    components: {
      Layout: { headerBg: palette.container, siderBg: palette.container, bodyBg: palette.background },
      Card: { headerBg: 'transparent' },
      Table: { headerBg: palette.elevated },
      Menu: theme === 'dark' ? { itemBg: 'transparent', itemSelectedBg: '#303030', itemSelectedColor: '#ffffff', itemHoverBg: '#272727' } : {},
      // 暗黑主题主色较亮，主按钮使用深色文字保证 ≥4.5:1 对比度。
      Button: theme === 'dark' ? { primaryColor: '#0b1220' } : {},
    },
  };
}
