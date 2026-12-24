import { hostFor } from './hosts';
import { tr } from './i18n.svelte';
import type { ApiKeyStorage, Provider } from './appConfig';

export type NotificationKind = 'error' | 'warning' | 'info';
export type NotificationScope = 'global' | 'settings';

export type AppNotification = {
  id: string;
  kind: NotificationKind;
  title: string;
  message: string;
  scope: NotificationScope;
  transientSelection?: boolean;
  requestId?: number;
};

export type DaemonErrorPayload = {
  request_id?: number;
  code: string;
  message: string;
  recoverable: boolean;
};

export type HotkeyConflictPayload = {
  hotkey: string;
  error: string;
};

export type AuraGuardBlockedPayload = {
  reason: string;
};


let notificationCounter = 0;

function nextNotificationId(prefix: string) {
  notificationCounter += 1;
  return `${prefix}-${notificationCounter}`;
}

export function createDaemonErrorNotification(
  payload: DaemonErrorPayload,
): AppNotification {
  if (payload.code === 'history-write-failed') {
    return {
      id: nextNotificationId('history'),
      requestId: payload.request_id,
      kind: 'warning',
      title: tr('翻译已完成'),
      message: tr('本次历史未保存。请先复制译文。'),
      scope: 'global',
    };
  }
  if (payload.code === 'selection-unavailable') {
    return {
      id: nextNotificationId('selection'),
      kind: 'info',
      title: tr('划词翻译'),
      message: payload.message,
      scope: 'global',
      transientSelection: true,
    };
  }
  return {
    id: nextNotificationId('daemon'),
    kind: 'error',
    title: payload.recoverable ? tr('后台提醒') : tr('后台错误'),
    message: payload.message,
    scope: 'global',
  };
}

export function createHotkeyConflictNotification(
  payload: HotkeyConflictPayload,
): AppNotification {
  return {
    id: nextNotificationId('hotkey'),
    kind: 'warning',
    title: tr('快捷键冲突'),
    message: tr('无法注册 "{0}"：{1}', payload.hotkey, payload.error),
    scope: 'settings',
  };
}

export function createAuraGuardNotification(reason: string): AppNotification {
  return {
    id: nextNotificationId('aura-guard'),
    kind: 'warning',
    title: tr('已跳过敏感剪贴板内容'),
    message: reason,
    scope: 'global',
  };
}

export function formatTranslationError(input: unknown): string {
  const message = String(input ?? tr('翻译失败。'));

  if (message.startsWith('No API key configured')) {
    return tr('尚未配置 API Key。请为当前服务商保存密钥。');
  }

  if (message.startsWith('Provider request timed out')) {
    return tr('服务商请求超时。请重试，或切换服务商或模型。');
  }

  if (message.startsWith('API error (401')) {
    return tr('认证失败。请检查当前服务商的 API Key。');
  }

  if (message.startsWith('API error (403')) {
    return tr('服务商拒绝了本次请求。请检查账号权限和模型访问权限。');
  }

  if (message.startsWith('API error (429')) {
    return tr('服务商触发了限流。请稍等后重试。');
  }

  if (message.startsWith('Network error:')) {
    return tr('无法连接服务商。请检查网络连接和 API 地址。');
  }

  if (message.startsWith('Malformed SSE data:')) {
    return tr('服务商返回了无效的流式响应。请重试或切换服务商。');
  }

  if (message.startsWith('Stream error:')) {
    return tr('翻译流意外结束。请重试。');
  }

  if (message.startsWith('Invalid API key header:') || message.startsWith('API Key 请求头无效：')) {
    return tr('API Key 包含无效字符，无法发送。');
  }

  return message;
}

export function shouldShowPlaintextApiKeyWarning(
  provider: Provider,
  storage: ApiKeyStorage,
) {
  return provider !== 'ollama' && !hostFor(provider) && storage !== 'system';
}

export function usesSystemCredentialStorage(storage: ApiKeyStorage) {
  return storage === 'system';
}
