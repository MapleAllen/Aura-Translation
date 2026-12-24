<script lang="ts">
  import { tr } from './i18n.svelte';
  import type { AppConfig } from './appConfig';
  import { destination } from './dashboard';
  import {
    matchesDestination, replayBlocked, replayDestination, stdioLaunch,
    type ReplayDestination, type TranslationHistoryEntry,
  } from './translationHistory';

  let { current, entries, onretry }: {
    current?: AppConfig;
    entries: TranslationHistoryEntry[];
    onretry?: (id: string, original: boolean) => void;
  } = $props();

  let dialog: HTMLDialogElement;
  type Replay = {
    id: string;
    original: boolean;
    provider: string;
    address: string;
    model: string;
    target: ReplayDestination;
    launch?: string;
  };
  let replay = $state<Replay | null>(null);

  export function request(id: string, original: boolean) {
    const entry = entries.find((e) => e.id === id);
    if (!entry || replayBlocked(current, original ? entry : current)) return;
    if (current && (current.provider !== entry.provider || current.api_base_url !== entry.api_base_url ||
        (entry.provider === 'mcp' && (current.model !== entry.model || stdioLaunch(current))))) {
      replay = {
        id, original, provider: entry.provider, address: entry.api_base_url, model: entry.model,
        target: replayDestination(current), launch: stdioLaunch(current),
      };
      dialog.showModal();
    } else onretry?.(id, original);
  }

  function canReplay(request: Replay) {
    const entry = entries.find((e) => e.id === request.id);
    return !!current && matchesDestination(request.target, current) &&
      request.launch === stdioLaunch(current) && !!entry &&
      entry.provider === request.provider && entry.api_base_url === request.address &&
      entry.model === request.model && !replayBlocked(current, request.original ? entry : current);
  }

  function finish(send: boolean) {
    if (send && replay && canReplay(replay)) onretry?.(replay.id, replay.original);
    dialog.close();
    replay = null;
  }
</script>

<dialog
  bind:this={dialog}
  onkeydown={(event) => { if (event.key === 'Escape') event.stopPropagation(); }}
  oncancel={() => replay = null}
>
  {#if replay}
    <div class="form">
      <h2>{tr('确认重译目的地')}</h2>
      <p>{tr('原方案 ·')} {destination(replay.address)} · {replay.model}</p>
      <p>{tr('当前方案 ·')} {destination(replay.target.api_base_url)} · {replay.target.model}</p>
      {#if replay.launch}<p>{tr('同一命令可运行不同脚本，请确认所选方案的启动参数。')}</p>{/if}
      {#if !canReplay(replay)}<p role="alert">{tr('记录或配置已变更，请取消后重试。')}</p>{/if}
      <div class="flex">
        <button class="btn" onclick={() => finish(false)}>{tr('取消')}</button>
        <button class="primary" disabled={!canReplay(replay)} onclick={() => finish(true)}>
          {tr('确认发送到')}{replay.original ? tr('原方案') : tr('当前方案')}
        </button>
      </div>
    </div>
  {/if}
</dialog>

<style>
  dialog { max-width: min(30rem, 90vw); padding: 1rem; border-radius: 12px; margin: auto; }
  dialog::backdrop { background: #0005; }
  p { overflow-wrap: anywhere; margin: .65rem 0; }
  button { padding: .4rem .75rem; cursor: pointer; }
  button:disabled { opacity: .5; cursor: default; }
  .primary { background: var(--aura-accent, #5256bf); color: white; border-radius: 6px; }
</style>
