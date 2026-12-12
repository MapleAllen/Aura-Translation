import { fireEvent, render, screen } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import NotificationCenter from './NotificationCenter.svelte';
import { createDaemonErrorNotification, type AppNotification } from './notifications';

describe('NotificationCenter', () => {
  it('only auto-dismisses the transient selection notice', () => {
    vi.useFakeTimers();
    try {
      const ondismiss = vi.fn();
      const reminder = createDaemonErrorNotification({
        code: 'selection-unavailable', message: '未能读取这次选中的文字。', recoverable: true,
      });
      const error = createDaemonErrorNotification({ code: 'service', message: '连接失败', recoverable: true });
      render(NotificationCenter, { notifications: [reminder, error], ondismiss });
      vi.advanceTimersByTime(3999);
      expect(ondismiss).not.toHaveBeenCalled();
      vi.advanceTimersByTime(5000);
      expect(ondismiss).toHaveBeenCalledOnce();
      expect(ondismiss).toHaveBeenCalledWith(reminder.id);
    } finally {
      vi.useRealTimers();
    }
  });

  it('renders thin notification strips and dismisses them through the callback', async () => {
    const ondismiss = vi.fn();
    const notifications: AppNotification[] = [
      {
        id: 'daemon-1',
        kind: 'error',
        title: '后台错误',
        message: '无法创建托盘图标。',
        scope: 'global',
      },
    ];

    render(NotificationCenter, { notifications, ondismiss });

    expect(screen.getByTestId('notification-strip')).toBeInTheDocument();
    expect(screen.getByRole('alert')).toHaveTextContent('后台错误');
    expect(screen.getByRole('alert')).toHaveTextContent('无法创建托盘图标。');

    await fireEvent.click(screen.getByRole('button', { name: /关闭通知：后台错误/ }));
    expect(ondismiss).toHaveBeenCalledWith('daemon-1');
  });
});
