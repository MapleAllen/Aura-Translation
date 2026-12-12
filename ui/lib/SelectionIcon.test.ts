import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import Page from '../routes/+page.svelte';

const invoke = vi.fn().mockResolvedValue(undefined);
const hide = vi.fn().mockResolvedValue(undefined);
const handlers = new Map<string, (event: {payload: number}) => void>();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invoke(...args) }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'selection-icon', hide }) }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, handler: (event: {payload: number}) => void, options: {target: unknown}) => {
    expect(options.target).toEqual({ kind: 'WebviewWindow', label: 'selection-icon' });
    handlers.set(name, handler);
    return () => handlers.delete(name);
  },
}));

it('positions the icon by its own token and never closes or translates in the pinned result', async () => {
  render(Page);
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('mark_ui_ready'));
  handlers.get('selection-icon')!({ payload: 7 });
  handlers.get('automatic-invalidated')!({ payload: 6 });
  const button = await screen.findByRole('button', { name: '翻译选区' });
  expect(button).not.toHaveFocus();
  expect(hide).not.toHaveBeenCalled();
  expect(invoke).toHaveBeenCalledWith('bubble_bounds', { token: 7, width: 42, height: 42 });
  expect(invoke).not.toHaveBeenCalledWith('accept_selection', expect.anything());
  await fireEvent.click(button);
  expect(invoke).toHaveBeenCalledWith('accept_selection', { token: 7 });
  expect(hide).toHaveBeenCalledOnce();
  expect(invoke.mock.calls.map(call => call[0])).toEqual(['mark_ui_ready', 'bubble_bounds', 'accept_selection']);
  handlers.get('selection-icon')!({ payload: 10 });
  handlers.get('automatic-invalidated')!({ payload: 10 });
  await vi.waitFor(() => expect(hide).toHaveBeenCalledTimes(2));
  expect(screen.queryByRole('button')).toBeNull();
});

it('confirms the current icon once from the keyboard-accessible tray menu', async () => {
  invoke.mockClear();
  render(Page);
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('mark_ui_ready'));
  handlers.get('selection-icon')!({ payload: 15 });
  const button = await screen.findByRole('button', { name: '翻译选区' });
  expect(button).not.toHaveFocus();
  handlers.get('confirm-selection')?.({ payload: 14 });
  expect(invoke).not.toHaveBeenCalledWith('accept_selection', expect.anything());
  handlers.get('confirm-selection')?.({ payload: 15 });
  handlers.get('confirm-selection')?.({ payload: 15 });
  expect(invoke.mock.calls.filter(([name]) => name === 'accept_selection'))
    .toEqual([['accept_selection', { token: 15 }]]);
});
