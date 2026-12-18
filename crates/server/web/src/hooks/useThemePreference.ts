import { useEffect, useState } from 'react';
import { THEME_KEY } from '../lib/constants';
import { applyThemeToDocument, resolveTheme, type ThemeName, type ThemePreference } from '../theme/tokens';

/** 读取/保存主题偏好（仅暗黑与浅色），并同步到文档属性与 antd 主题。 */
export function useThemePreference() {
  const [preference, setPreference] = useState<ThemePreference>(() => {
    try { return resolveTheme(localStorage.getItem(THEME_KEY) || localStorage.getItem('furnace-semi.theme')); }
    catch { return 'dark'; }
  });
  const theme: ThemeName = resolveTheme(preference);
  useEffect(() => {
    applyThemeToDocument(theme);
    try { localStorage.setItem(THEME_KEY, preference); } catch { /* 存储不可用时忽略 */ }
  }, [theme, preference]);
  return { preference, setPreference, theme };
}
