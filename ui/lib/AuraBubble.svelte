<script lang="ts">
  import { tr } from './i18n.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { onMount } from 'svelte';
  import type { AppConfig, AutomaticTranslation } from './appConfig';
  import { applyAppearance } from './theme';
  import { translateText } from './windowTranslation';
  import Icon from './TranslationIcon.svelte';

  let task = $state<AutomaticTranslation | null>(null);
  let stage = $state<'waiting' | 'loading' | 'streaming' | 'done' | 'error' | 'expired'>('waiting');
  let output = $state('');
  let pinned = $state(false);
  let historyWarning = $state(false);
  let feedback = $state('');
  let surface = $state<HTMLDivElement>();
  let limits = $state<[number, number] | null>(null);
  let sequence = 0;
  let active: number | null = null;
  let waitTimer: ReturnType<typeof setTimeout>;
  let feedbackTimer: ReturnType<typeof setTimeout>;
  let pendingPin = Promise.resolve();
  let bounds = Promise.resolve();

  function cancel() {
    clearTimeout(waitTimer);
    clearTimeout(feedbackTimer);
    feedback = '';
    if (active !== null) {
      void invoke('cancel_translate', { requestId: active }).catch(() => {});
      active = null;
    }
  }

  function flash(message: string) {
    feedback = message;
    clearTimeout(feedbackTimer);
    feedbackTimer = setTimeout(() => feedback = '', 1600);
  }

  function pin(value: boolean) {
    if (!task) return;
    const token = task.token;
    pinned = value;
    pendingPin = pendingPin.then(() => invoke<void>('bubble_pin', { pinned: value, token })).catch(() => {
      if (task?.token === token && pinned === value) {
        pinned = !value;
        if (task) flash(tr('固定失败'));
      }
    });
  }

  function close() {
    if (!task) return;
    const token = task.token;
    cancel();
    task = null;
    output = '';
    pinned = false;
    void invoke('dismiss_bubble', { token }).catch(() => {});
    // A pending native resize may itself show the window. Hide after it finishes.
    bounds = bounds.then(() => getCurrentWindow().hide()).catch(() => {});
  }

  function fail(id: number, reason?: unknown) {
    if (active !== id) return;
    clearTimeout(waitTimer);
    active = null;
    output = '';
    stage = reason === '本次翻译已被取消或替换。' ? 'expired' : 'error';
  }

  function start(payload: AutomaticTranslation) {
    if (payload.icon) return;
    cancel();
    task = payload;
    historyWarning = false;
    // Keep the last result visible until the first new chunk or the loading indicator.
    if (!pinned) output = '';
    stage = 'waiting';
    const id = ++sequence;
    active = id;
    waitTimer = setTimeout(() => {
      if (active === id && stage === 'waiting') { output = ''; stage = 'loading'; }
    }, 160);
    void translateText(payload.config, payload.text, id, {
      automatic: true, automaticToken: payload.token,
    }).catch(reason => fail(id, reason));
  }

  async function copy() {
    const current = task;
    try {
      await invoke('copy_result_to_clipboard', { text: output });
      if (task === current) flash(tr('已复制'));
    } catch {
      if (task === current) flash(tr('复制失败'));
    }
  }

  $effect(() => {
    const node = surface;
    const token = task?.token;
    if (!node || token === undefined || stage === 'waiting') return;
    let last = '';
    let timer: ReturnType<typeof setTimeout> | undefined;
    const measure = () => {
      timer = undefined;
      const width = Math.ceil(node.offsetWidth);
      const height = Math.ceil(node.offsetHeight);
      const key = width + '/' + height;
      if (key === last) return;
      last = key;
      bounds = bounds.then(async () => {
        if (task?.token !== token || surface !== node || last !== key) return;
        const available = await invoke<[number, number] | null>('bubble_bounds', { width, height, token });
        if (task?.token === token) limits = available;
      }).catch(() => {
        if (task?.token === token) close();
      });
    };
    measure();
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => {
      timer ??= setTimeout(measure, 40);
    });
    observer?.observe(node);
    return () => {
      observer?.disconnect();
      clearTimeout(timer);
    };
  });

  onMount(() => {
    let disposed = false;
    let receivedConfig = false;
    const off: Array<() => void> = [];
    async function subscribe<T>(name: string, handler: (payload: T) => void) {
      const stop = await listen<T>(name, ({ payload }) => {
        if (!disposed) handler(payload);
      }, name === 'config-updated' ? undefined : { target: { kind: 'WebviewWindow', label: 'aura' } });
      if (disposed) stop();
      else off.push(stop);
    }
    void Promise.all([
      subscribe<AutomaticTranslation>('automatic-translation', payload => {
        // The first task seeds a newly created webview. Queued tasks and retries
        // can carry an older snapshot than the last global appearance change.
        if (!receivedConfig) applyAppearance(payload.config);
        start(payload);
      }),
      subscribe<number>('automatic-invalidated', token => {
        if (task?.token === token) close();
      }),
      subscribe<{ token: number; action: 'copy' | 'pin' | 'close' }>('bubble-action', ({ token, action }) => {
        if (task?.token !== token) return;
        if (action === 'close') close();
        if (action === 'pin' && (stage === 'done' || pinned)) pin(!pinned);
        if (action === 'copy' && stage === 'done') void copy();
      }),
      subscribe<AppConfig>('config-updated', config => {
        receivedConfig = true;
        applyAppearance(config);
      }),
      subscribe<{ request_id: number; content: string }>('translation-chunk', chunk => {
        if (active !== chunk.request_id) return;
        if (stage === 'waiting') output = '';
        output += chunk.content;
        if (stage !== 'streaming' && output.trim()) stage = 'streaming';
      }),
      subscribe<{ request_id: number }>('translation-done', ({ request_id }) => {
        if (active !== request_id) return;
        if (!output.trim()) return fail(request_id);
        clearTimeout(waitTimer);
        stage = 'done';
        active = null;
      }),
      subscribe<{ code: string; request_id?: number }>('daemon-error', ({ code, request_id }) => {
        if (code === 'history-write-failed' && task && request_id === sequence) historyWarning = true;
      }),
      subscribe<{ request_id: number }>('translation-error', ({ request_id }) => fail(request_id)),
    ]).then(() => {
      if (!disposed) return invoke('mark_ui_ready');
    }).catch(() => console.error('Aura 浮窗初始化失败'));
    return () => {
      disposed = true;
      cancel();
      off.forEach(stop => stop());
    };
  });
</script>

<svelte:window onkeydown={event => {
  if (event.key === 'Escape' && !event.isComposing) close();
}} />

{#if task && (stage !== 'waiting' || pinned)}
  <div class="surface" class:expired={stage === 'expired'} bind:this={surface}
    style:--width-limit={(pinned && limits ? Math.min(390, limits[0]) : 390) + 'px'}
    style:--content-limit={(pinned && limits ? limits[1] - 36 : 444) + 'px'}
    style:--max-height={Math.min(385, Math.max(160, (window.screen.availHeight || 768) * .37)) + 'px'}>
    <div class="content">
      <div class="body" role="status" dir="auto" class:pinned
        data-tauri-drag-region={pinned ? '' : undefined}>{#if stage === 'loading'}{tr('正在翻译…')}{:else if stage === 'error'}{tr('翻译失败')}{:else if stage === 'expired'}{tr('任务已失效，请重新划词或复制。')}{:else}{output}{/if}</div>
      {#if stage === 'error'}
        <button onclick={() => task && start(task)}>{tr('重试')}</button>
        <button onclick={() => invoke('open_translation_settings')}>{tr('服务设置')}</button>
      {/if}
    </div>
    <div class="tools" class:feedback={!!feedback}>
      {#if stage === 'done' || pinned}
        <button aria-label={pinned ? tr('取消固定') : tr('固定浮窗')} aria-pressed={pinned} onclick={() => pin(!pinned)}><Icon name="pin" /></button>
      {/if}
      {#if stage === 'done'}
        <button aria-label={feedback || tr('复制译文')} onclick={copy}>
          {#if feedback && pinned && limits && limits[0] < 128}
            <Icon name={feedback === tr('已复制') ? 'check' : 'retry'} />
          {:else if feedback}{feedback}{:else}<Icon name="copy" />{/if}
        </button>
      {/if}
      <button aria-label={tr('关闭浮窗')} onclick={close}><Icon name="close" /></button>
    </div>
    {#if historyWarning && stage === 'done'}
      <p class="history-warning" role="alert" title={tr('本次历史未保存，请先复制译文。')}>{tr('历史未保存')}</p>
    {/if}
  </div>
{/if}

<style>
  .surface {
    min-width: 96px;
    width: max-content;
    max-width: var(--width-limit);
    padding-bottom: 36px;
    position: relative;
    font-size: 12px;
    color: var(--color-aura-text);
  }
  .surface:has(.feedback) { min-width: min(128px, var(--width-limit)); }
  .expired, .expired .body { max-width: 100vw; }
  .expired .body { max-height: calc(100vh - 36px); }
  .content { max-height: var(--content-limit); overflow: auto; }
  .body, .tools {
    background: color-mix(in srgb, var(--color-aura-surface-strong) var(--aura-bubble-opacity, 96%), transparent);
    backdrop-filter: blur(24px);
    border: 1px solid var(--color-aura-border);
    border-radius: 14px;
  }
  .body {
    font-size: var(--aura-translation-size, 17px);
    width: max-content;
    min-width: 100%;
    max-width: var(--width-limit);
    max-height: min(var(--max-height), var(--content-limit));
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    padding: 13px 17px;
    line-height: 1.65;
    user-select: text;
    overscroll-behavior: contain;
  }
  .pinned { cursor: move; user-select: none; }
  .tools {
    display: flex;
    position: absolute;
    bottom: 0;
    right: 0;
    padding: 2px;
    opacity: 0;
    border-radius: 11px;
  }
  .surface:hover .tools, .surface:focus-within .tools, .feedback { opacity: 1; }
  .surface:has(.history-warning), .surface:has(.history-warning) .body {
    max-width: var(--width-limit, 390px);
  }
  .surface:has(.history-warning) { min-width: 96px; }
  .surface:has(.history-warning) .tools.feedback { max-width: 100%; }
  .surface:has(.history-warning) .tools.feedback button {
    min-width: 25px;
    padding-inline: 2px;
    line-height: 1.15;
  }
  .surface:has(.history-warning) .body {
    max-height: min(var(--max-height), calc(var(--content-limit, 444px) - 18px));
    padding-block: clamp(2px, calc(var(--content-limit, 444px) - 54px), 13px);
    line-height: min(1.65em, 30px);
  }
  .history-warning {
    background: var(--color-aura-surface-strong);
    color: var(--color-aura-warning);
    text-align: center;
    line-height: 18px;
    border-radius: 8px;
  }
  @media (hover: none) { .tools { opacity: 1; } }
  button { cursor: pointer; padding: 0 6px; min-width: 30px; height: 30px; border-radius: 9px; }
  button:hover, button[aria-pressed=true] { color: var(--color-aura-accent); background: var(--color-aura-accent-soft); }
  .tools button { padding: 0 5px; }
  .content > button { background: var(--color-aura-surface-strong); color: var(--color-aura-accent); }
</style>
