import { afterEach, describe, expect, it, vi } from 'vitest';
import { copyText } from './clipboard';

describe('copyText', () => {
  afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals(); });

  it('uses the clipboard API when available', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    await copyText('example');
    expect(writeText).toHaveBeenCalledWith('example');
  });

  it('falls back to selected text on HTTP and removes the temporary input', async () => {
    vi.stubGlobal('navigator', {});
    const execCommand = vi.fn(() => true);
    vi.stubGlobal('document', document);
    Object.defineProperty(document, 'execCommand', { configurable: true, value: execCommand });
    await copyText('example');
    expect(execCommand).toHaveBeenCalledWith('copy');
    expect(document.querySelector('textarea')).toBeNull();
  });
});
