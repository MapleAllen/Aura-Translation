import { fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../routes/+page.svelte';
import { createDefaultAppConfig, defaultDesktop } from './appConfig';

const invoke = vi.fn();
const hide = vi.fn();
const handlers = new Map<string, (event: {payload: unknown}) => void>();
const emit = (event: string, payload?: unknown) => handlers.get(event)!({ payload });
const config = { ...createDefaultAppConfig(), provider: 'mcp', model: 'local' };
const start = (token: number, icon = false) =>
  emit('automatic-translation', { token, text: 'private source', icon, automatic: true, config });
const requests = () => invoke.mock.calls.filter(([name]) => name === 'translate_text');

vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invoke(...args) }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'aura', hide }) }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, fn: (event: {payload: unknown}) => void, options?: {target: unknown}) => {
    if (name !== 'config-updated') expect(options?.target).toEqual({kind: 'WebviewWindow', label: 'aura'});
    handlers.set(name, fn);
    return () => handlers.delete(name);
  },
}));

describe('Aura route', () => {
  beforeEach(async () => {
    handlers.clear();
    invoke.mockReset().mockResolvedValue(undefined);
    hide.mockReset().mockResolvedValue(undefined);
    render(Page);
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('mark_ui_ready'));
    expect(handlers.has('automatic-invalidated')).toBe(true);
    expect(handlers.has('trigger-translate')).toBe(false);
    expect(screen.queryByRole('textbox')).toBeNull();
  });

  it('keeps the moved result pinned through a replacement and ignores the old dismissal', async () => {
    start(7);
    const first = requests()[0][1].requestId;
    emit('translation-chunk', { request_id: first, content: '旧译文' });
    emit('translation-done', { request_id: first });
    await fireEvent.click(await screen.findByRole('button', { name: '固定浮窗' }));
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('data-tauri-drag-region');
    start(8, true);
    expect(requests()).toHaveLength(1);
    expect(handlers.has('selection-icon')).toBe(false);
    start(9);
    emit('automatic-invalidated', 7);
    await tick();
    expect(status).toHaveTextContent('旧译文');
    const second = requests()[1][1].requestId;
    emit('translation-chunk', { request_id: second, content: '新译文' });
    emit('translation-done', { request_id: second });
    await tick();
    expect(screen.getByRole('status')).toBe(status);
    expect(status).toHaveTextContent(/^新译文$/);
    expect(screen.getByRole('button', { name: '取消固定' })).toBeInTheDocument();
    expect(hide).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole('button', { name: '关闭浮窗' }));
    expect(invoke).toHaveBeenCalledWith('dismiss_bubble', { token: 9 });
    expect(hide).toHaveBeenCalledOnce();
  });

  it('uses the space left at a pinned corner and restores normal sizing after unpinning', async () => {
    invoke.mockImplementation(async name => name === 'bubble_bounds' ? [96, 90] : undefined);
    start(11);
    const finish = (index: number, content: string) => {
      const request_id = requests()[index][1].requestId;
      emit('translation-chunk', { request_id, content });
      emit('translation-done', { request_id });
    };
    finish(0, '短');
    await fireEvent.click(await screen.findByRole('button', { name: '固定浮窗' }));
    start(12);
    finish(1, '长段落'.repeat(100));
    const surface = screen.getByRole('status').closest('.surface') as HTMLElement;
    await vi.waitFor(() => expect(surface.style.getPropertyValue('--width-limit')).toBe('96px'));
    expect(surface.style.getPropertyValue('--content-limit')).toBe('54px');
    await fireEvent.click(screen.getByRole('button', { name: '复制译文' }));
    expect(invoke).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '长段落'.repeat(100) });
    await fireEvent.click(screen.getByRole('button', { name: '取消固定' }));
    expect(surface.style.getPropertyValue('--width-limit')).toBe('390px');
    await fireEvent.click(screen.getByRole('button', { name: '关闭浮窗' }));
    expect(hide).toHaveBeenCalledOnce();
  });

  it('operates the current translation from the tray without moving keyboard focus', async ({ onTestFinished }) => {
    const origin = document.createElement('input');
    onTestFinished(() => origin.remove());
    document.body.append(origin);
    origin.focus();
    start(41);
    const request_id = requests()[0][1].requestId;
    emit('translation-chunk', { request_id, content: '结果' });
    handlers.get('bubble-action')?.({ payload: { token: 41, action: 'copy' } });
    emit('translation-done', { request_id });
    await tick();
    const action = (action: string, token = 41) => handlers.get('bubble-action')?.({ payload: { token, action } });
    action('close', 40);
    expect(hide).not.toHaveBeenCalled();
    action('pin');
    await tick();
    expect(invoke).toHaveBeenCalledWith('bubble_pin', { token: 41, pinned: true });
    action('copy');
    await tick();
    expect(invoke.mock.calls.filter(([name]) => name === 'copy_result_to_clipboard'))
      .toEqual([['copy_result_to_clipboard', { text: '结果' }]]);
    action('pin');
    await tick();
    expect(invoke).toHaveBeenCalledWith('bubble_pin', { token: 41, pinned: false });
    await fireEvent.keyDown(window, { key: 'Escape', isComposing: true });
    expect(hide).not.toHaveBeenCalled();
    action('close');
    await tick();
    expect(hide).toHaveBeenCalledOnce();
    expect(origin).toHaveFocus();
  });

  it('styles a newly opened bubble and updates pinned content without another request', async () => {
    const root = document.documentElement;
    const desktop = { ...defaultDesktop(), face: 'serif', font: 23, opacity: 78 };
    emit('automatic-translation', {
      token: 9, text: 'Example', icon: false, automatic: true, config: { ...config, desktop },
    });
    const request_id = requests()[0][1].requestId;
    emit('translation-chunk', { request_id, content: '示例' });
    emit('translation-done', { request_id });
    const body = await screen.findByRole('status');
    expect(root.style.getPropertyValue('--font-body')).toContain('SimSun');
    expect(root.style.getPropertyValue('--aura-translation-size')).toBe('23px');
    expect(root.style.getPropertyValue('--aura-bubble-opacity')).toBe('78%');
    await fireEvent.click(screen.getByRole('button', { name: '固定浮窗' }));

    emit('config-updated', { ...config, desktop: {
      ...desktop, face: 'mono', font: 14, opacity: 99, theme: 'dark', reduced: true,
    } });
    await tick();
    expect(root.style.getPropertyValue('--font-body')).toContain('Consolas');
    expect(root.style.getPropertyValue('--aura-translation-size')).toBe('14px');
    expect(root.style.getPropertyValue('--aura-bubble-opacity')).toBe('99%');
    expect(root.dataset.theme).toBe('dark');
    expect(root).toHaveClass('reduced-motion');
    expect(screen.getByRole('status')).toBe(body);
    expect(body).toHaveTextContent('示例');
    expect(screen.getByRole('button', { name: '取消固定' })).toHaveAttribute('aria-pressed', 'true');
    expect(requests()).toHaveLength(1);
    expect(hide).not.toHaveBeenCalled();
  });

  it('keeps the automatic result when history storage fails', async () => {
    start(9);
    const request_id = requests()[0][1].requestId;
    emit('translation-chunk', { request_id, content: '翻译结果' });
    emit('translation-done', { request_id });
    expect(handlers.has('daemon-error')).toBe(true);
    emit('daemon-error', { code: 'history-write-failed', request_id, message: 'private path', recoverable: true });
    await tick();
    expect(screen.getByRole('status')).toHaveTextContent('翻译结果');
    const warning = screen.getByRole('alert');
    expect(warning).toHaveTextContent(/^历史未保存$/);
    expect(warning).toHaveAttribute('title', '本次历史未保存，请先复制译文。');
    expect(document.body.textContent).not.toContain('private');
    await fireEvent.click(screen.getByRole('button', { name: '固定浮窗' }));
    await fireEvent.click(screen.getByRole('button', { name: '复制译文' }));
    expect(invoke).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '翻译结果' });
    expect(screen.getByRole('alert')).toBe(warning);
    expect(screen.getByRole('button', { name: '关闭浮窗' })).toBeEnabled();
    start(10);
    await tick();
    expect(screen.queryByRole('alert')).toBeNull();
    const next = requests()[1][1].requestId;
    emit('translation-chunk', { request_id: next, content: '已保存的结果' });
    emit('translation-done', { request_id: next });
    emit('daemon-error', { code: 'history-write-failed', request_id, recoverable: true });
    await tick();
    expect(screen.getByRole('status')).toHaveTextContent('已保存的结果');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('keeps a newer appearance when a queued task arrives or is retried', async () => {
    emit('config-updated', { ...config, desktop: { ...defaultDesktop(), face: 'serif', font: 26 } });
    start(15);
    emit('translation-error', { request_id: requests()[0][1].requestId });
    const root = document.documentElement;
    expect(root.style.getPropertyValue('--font-body')).toContain('SimSun');
    await fireEvent.click(await screen.findByRole('button', { name: '重试' }));
    expect(root.style.getPropertyValue('--aura-translation-size')).toBe('26px');
    expect(requests()).toHaveLength(2);
  });

  it('discards superseded chunks and cancels on invalidation even before a response', async () => {
    start(1);
    start(2);
    const first = requests()[0][1].requestId;
    expect(invoke).toHaveBeenCalledWith('cancel_translate', { requestId: first });
    emit('translation-chunk', { request_id: first, content: 'obsolete' });
    emit('automatic-invalidated', 2);
    emit('translation-chunk', { request_id: requests()[1][1].requestId, content: 'late' });
    await tick();
    expect(document.body.textContent?.trim()).toBe('');
    expect(hide).toHaveBeenCalledOnce();
    expect(invoke).not.toHaveBeenCalledWith('bubble_bounds', expect.anything());
  });

  it('renders only the translation and waits for successful copy, then unpins on Escape', async () => {
    start(10);
    const request = requests()[0][1];
    expect(request).toMatchObject({ automatic: true, automaticToken: 10, provider: 'mcp' });
    emit('translation-chunk', { request_id: request.requestId, content: '你好' });
    emit('translation-done', { request_id: request.requestId });
    expect(await screen.findByRole('status')).toHaveTextContent('你好');
    expect(document.body.textContent).not.toContain('private source');
    expect(document.body.textContent).not.toContain('local');
    await fireEvent.click(screen.getByRole('button', { name: '固定浮窗' }));
    expect(invoke).toHaveBeenCalledWith('bubble_pin', { pinned: true, token: 10 });
    invoke.mockRejectedValueOnce(new Error('unavailable'));
    await fireEvent.click(screen.getByRole('button', { name: '复制译文' }));
    await fireEvent.click(await screen.findByRole('button', { name: '复制失败' }));
    expect(await screen.findByText('已复制')).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '你好' });
    await fireEvent.keyDown(window, { key: 'Escape', isComposing: true });
    expect(hide).not.toHaveBeenCalled();
    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(invoke).toHaveBeenCalledWith('dismiss_bubble', { token: 10 });
    expect(hide).toHaveBeenCalledOnce();
  });

  it('retires a pinned retry rejected by the editor guard and accepts a new selection', async () => {
    start(20);
    const request_id = requests()[0][1].requestId;
    emit('translation-chunk', { request_id, content: '第一段' });
    emit('translation-done', { request_id });
    await fireEvent.click(await screen.findByRole('button', { name: '固定浮窗' }));
    start(21);
    emit('translation-error', { request_id: requests()[1][1].requestId });
    invoke.mockImplementation(async name => {
      if (name === 'translate_text') throw '本次翻译已被取消或替换。';
    });
    await fireEvent.click(await screen.findByRole('button', { name: '重试' }));
    await tick();
    expect(screen.getByRole('status')).toHaveTextContent('请重新划词');
    expect(screen.queryByRole('button', { name: '重试' })).toBeNull();
    expect(document.body.textContent).not.toContain('private source');
    invoke.mockResolvedValue(undefined);
    start(22);
    const next = requests().at(-1)![1];
    expect(next.automaticToken).toBe(22);
    emit('translation-chunk', { request_id: next.requestId, content: '恢复' });
    emit('translation-done', { request_id: next.requestId });
    await tick();
    expect(screen.getByRole('status')).toHaveTextContent('恢复');
    expect(screen.getByRole('button', { name: '取消固定' })).toBeInTheDocument();
  });

  it('keeps raw service errors private and retries with the same token and a fresh request id', async () => {
    start(6);
    const first = requests()[0][1].requestId;
    emit('translation-error', { request_id: first, message: 'secret' });
    await fireEvent.click(await screen.findByRole('button', { name: '重试' }));
    expect(document.body.textContent).not.toContain('secret');
    expect(requests()[1][1].requestId).not.toBe(first);
    expect(requests()[1][1].automaticToken).toBe(6);
  });
});
