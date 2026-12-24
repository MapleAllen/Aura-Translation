<script lang="ts">
  import { setInterfaceLanguage, tr } from './i18n.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { onMount } from 'svelte';

  // Only a single-use token enters this window. The native reader checks the
  // selection again on click, before passing text to the translation window.
  let token = $state<number | null>(null);
  let bounds = Promise.resolve();

  function hide(expected: number) {
    if (expected !== token) return;
    token = null;
    bounds = bounds.then(() => getCurrentWindow().hide()).catch(() => {});
  }

  function accept() {
    if (token === null) return;
    const current = token;
    hide(current);
    void invoke('accept_selection', { token: current }).catch(() => {
      // The selection can expire between pointer down and click.
    });
  }

  onMount(() => {
    const target = { kind: 'WebviewWindow' as const, label: 'selection-icon' };
    let disposed = false;
    const off: Array<() => void> = [];
    async function subscribe(name: string, handle: (value: number) => void) {
      const stop = await listen<number>(name, event => {
        if (!disposed) handle(event.payload);
      }, { target });
      if (disposed) stop();
      else off.push(stop);
    }
    void Promise.all([
      listen<string>('ui-language', ({ payload }) => setInterfaceLanguage(payload), { target }).then(stop => {
        if (disposed) stop();
        else off.push(stop);
      }),
      subscribe('automatic-invalidated', hide),
      subscribe('confirm-selection', current => {
        if (token === current) accept();
      }),
      subscribe('selection-icon', current => {
        token = current;
        bounds = bounds.then(async () => {
          if (current !== token) return;
          await invoke('bubble_bounds', { token: current, width: 42, height: 42 });
        }).catch(() => hide(current));
      }),
    ]).then(() => {
      if (!disposed) return invoke('mark_ui_ready');
    }).catch(() => console.error('选区图标初始化失败'));
    return () => {
      disposed = true;
      off.forEach(stop => stop());
    };
  });
</script>

{#if token !== null}
  <button aria-label={tr('翻译选区')} onclick={accept}>
    <img draggable="false" src="/aura-mark.png" alt="" />
  </button>
{/if}

<style>
  button {
    width: 42px;
    height: 42px;
    padding: 3px;
    cursor: pointer;
    background: var(--color-aura-surface-strong);
    border: 1px solid var(--color-aura-border);
    border-radius: 14px;
  }
  button:hover { background: var(--color-aura-accent-soft); }
</style>
