/** 兼容安全上下文剪贴板 API 和内网 HTTP 页面。 */
export async function copyText(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch { /* 权限被拒绝时尝试传统复制方式 */ }
  }

  const previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const input = document.createElement('textarea');
  input.value = text;
  input.readOnly = true;
  input.setAttribute('aria-hidden', 'true');
  Object.assign(input.style, { position: 'fixed', left: '-9999px', top: '0', opacity: '0' });
  document.body.appendChild(input);
  try {
    input.focus();
    input.select();
    if (!document.execCommand('copy')) throw new Error('复制未获浏览器允许');
  } finally {
    input.remove();
    previousFocus?.focus({ preventScroll: true });
  }
}
