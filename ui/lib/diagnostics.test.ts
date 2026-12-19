import { render } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { expect, it, vi } from 'vitest';
import Layout from '../routes/+layout.svelte';

const { invoke } = vi.hoisted(() => ({
  invoke: vi.fn().mockResolvedValue(undefined),
}));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

it('reports only a fixed error kind and throttles repeated WebView failures', () => {
  const now = vi.spyOn(performance, 'now').mockReturnValue(100);
  const { unmount } = render(Layout, {
    children: createRawSnippet(() => ({ render: () => '<span></span>' })),
  });
  try {
    const sensitive = 'synthetic-key-and-private-clipboard';
    const error = new ErrorEvent('error', {
      error: new Error(sensitive),
      message: sensitive,
      filename: 'https://private.invalid/' + sensitive,
      lineno: 345,
    });
    window.dispatchEvent(error);
    window.dispatchEvent(error);
    now.mockReturnValue(1200);
    const rejection = Object.assign(new Event('unhandledrejection'), { reason: new Error(sensitive) });
    window.dispatchEvent(rejection);
    expect(invoke.mock.calls).toEqual([
      ['report_frontend_error', { kind: 'error' }],
      ['report_frontend_error', { kind: 'rejection' }],
    ]);
  } finally {
    unmount();
    now.mockRestore();
  }
});
