import { message as staticMessage } from 'antd';

type MessageApi = {
  success: (content: string) => void;
  error: (content: string) => void;
  warning: (content: string) => void;
  info: (content: string) => void;
};

// 默认使用静态 message 兜底；App 挂载后通过 bindToast 注入带主题上下文的实例。
let api: MessageApi = {
  success: (content) => { void staticMessage.success(content); },
  error: (content) => { void staticMessage.error(content); },
  warning: (content) => { void staticMessage.warning(content); },
  info: (content) => { void staticMessage.info(content); },
};

export function bindToast(next: MessageApi): void {
  api = next;
}

export const Toast = {
  success: ({ content }: { content: string }) => api.success(content),
  error: ({ content }: { content: string }) => api.error(content),
  warning: ({ content }: { content: string }) => api.warning(content),
  info: ({ content }: { content: string }) => api.info(content),
};
