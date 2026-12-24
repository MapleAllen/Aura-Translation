<script lang="ts">
  import { interfaceLanguage, tr } from './i18n.svelte';
  import { tick } from 'svelte';
  import { blockedLocally, serviceSummary, triggers, type Application, type Draft, type Page } from './dashboard';
  import { icons } from './dashboardArt';
  import { languageLabel } from './languages';
  import type { TranslationProfilesStore } from './translationProfiles';

  type Props = {
    live: Draft;
    profileStore: TranslationProfilesStore | null;
    activeProfileName: string;
    apps: Application[];
    appLoading: boolean;
    appFailed: boolean;
    selectionReady: boolean;
    copyReady: boolean;
    paused: boolean;
    ready: boolean;
    busy: boolean;
    revision: number | undefined;
    onpage: (page: Page) => void;
    onmode: (mode: 'aura' | 'normal') => void;
    onselection: (selection: string) => void;
    oncopy: (enabled: boolean) => void;
    onpause: (minutes: number) => void;
    onprofile: (id: string) => void;
  };

  let {
    live, profileStore, activeProfileName, apps, appLoading, appFailed, selectionReady, copyReady,
    paused, ready, busy, revision, onpage, onmode, onselection, oncopy, onpause, onprofile,
  }: Props = $props();

  const d = $derived(live.desktop);
  const service = $derived(serviceSummary(live));
  const copyOn = $derived(copyReady && live.aura_mode_enabled);
  const automatic = $derived(copyOn || (selectionReady && d.selection !== 'off'));
  const allowed = $derived(apps.filter((a) => d.rules[a.id]?.enabled ?? d.default_on).length);
  const noApps = $derived(selectionReady && (
    (!d.default_on && !Object.values(d.rules).some((rule) => rule.enabled)) ||
    (!appFailed && !appLoading && apps.length > 0 && allowed === 0)
  ));
  const appSummary = $derived.by(() => {
    if (!selectionReady) return tr('当前系统不支持');
    if (appFailed) return tr('无法识别应用');
    if (appLoading) return tr('正在读取…');
    if (!apps.length) return d.default_on ? tr('默认开启') : tr('默认关闭');
    return tr('已允许 {0} / {1} 个应用', allowed, apps.length);
  });
  const status = $derived.by(() => {
    if (paused) {
      const end = new Date(d.paused_until * 1000);
      return Number.isNaN(end.getTime()) ? tr('已暂停') :
        tr('已暂停至 ') + end.toLocaleTimeString(interfaceLanguage(), { hour: '2-digit', minute: '2-digit', hour12: false });
    }
    if (!ready) return tr('待配置');
    if (!automatic) return tr('已关闭');
    if (noApps) return tr('未允许任何应用');
    return tr('已开启');
  });
  const language = (code: string) => languageLabel(code, tr('其他'));
  const direction = $derived(
    live.recipe.second
      ? language(live.recipe.second) + ' ⇄ ' + language(live.target_lang)
      : language(live.source_lang) + ' → ' + language(live.target_lang),
  );
  const safeName = (name: string) => !name || /(?:https?:\/\/|stdio:)/i.test(name) ? tr('翻译方案') : name;
  const selectionLabel = (value: string) => value === 'modifier' ? tr('按住 {0} 划词', d.modifier) : tr(triggers[value]);

  const modes = [
    { id: 'aura', label: 'Aura 浮窗', icon: 'scan-text' },
    { id: 'normal', label: '双语窗口', icon: 'columns-2' },
  ] as const;
  const titles = { pause: '暂停自动翻译', selection: '划词翻译', copy: '复制后翻译', profiles: '切换翻译方案' };
  let dialog: HTMLDialogElement;
  let menu = $state<keyof typeof titles | null>(null);
  let openedRevision = $state<number>();
  let pendingProfile = $state<string>();
  const pending = $derived(profileStore?.profiles.find((profile) => profile.id === pendingProfile));
  const stale = $derived(openedRevision !== revision);

  async function open(choice: keyof typeof titles) {
    pendingProfile = undefined;
    openedRevision = revision;
    menu = choice;
    await tick();
    if (dialog?.isConnected) dialog.showModal();
  }

  function choose(action: () => void) {
    if (busy || stale) return;
    dialog.close();
    menu = null;
    action();
  }
</script>

{#snippet icon(id: string)}
  <svg class="ico" viewBox="0 0 24 24" aria-hidden="true">{@html icons[id]}</svg>
{/snippet}
{#snippet field(symbol: string, label: string)}
  <span class="flex overview-label">{@render icon(symbol)}{label}</span>
{/snippet}
{#snippet item(symbol: string, label: string, value: string, action: () => void, dropdown = false)}
  <button class="row" onclick={action} disabled={busy}>
    {@render field(symbol, label)}
    <span class="flex overview-value">
      <span class="cut" title={value}>{value}</span>
      {@render icon(dropdown ? 'chevron-down' : 'chevron-right')}
    </span>
  </button>
{/snippet}

<div class="overview" data-testid="dashboard-overview">
  <section aria-labelledby="automatic-heading">
    <div class="flex sectionhead">
      <h2 id="automatic-heading">{tr('自动翻译')}</h2>
      <span class="flex overview-status" class:running={!paused && ready && automatic && !noApps} role="status">
        <i class="dot"></i>{status}
      </span>
      {#if paused}
        <button class="link" aria-label={tr('恢复翻译')} disabled={busy} onclick={() => onpause(0)}>
          {@render icon('play')}{tr('恢复')}
        </button>
      {:else if !automatic}
        <button class="link" onclick={() => onpage('general')}>{tr('设置触发方式')}{@render icon('chevron-right')}</button>
      {:else if noApps}
        <button class="link" onclick={() => onpage('apps')}>{tr('选择应用')}{@render icon('chevron-right')}</button>
      {:else}
        <button class="link" aria-label={tr('暂停翻译')} disabled={busy} onclick={() => open('pause')}>
          {@render icon('pause')}{tr('暂停')}{@render icon('chevron-down')}
        </button>
      {/if}
    </div>
    <div class="panel">
      <div class="row">
        {@render field('columns-2', tr('译文显示'))}
        <div class="seg" role="group" aria-label={tr('译文显示')}>
          {#each modes as mode}
            <button
              class:selected={d.mode === mode.id}
              aria-pressed={d.mode === mode.id}
              disabled={busy}
              onclick={() => onmode(mode.id)}
            >
              {@render icon(mode.icon)}{tr(mode.label)}
            </button>
          {/each}
        </div>
      </div>
      {@render item('mouse-pointer-2', tr('划词翻译'), selectionReady ? selectionLabel(d.selection) : tr('当前系统不支持'),
        () => selectionReady ? open('selection') : onpage('general'))}
      {@render item('copy', tr('复制后翻译'), !copyReady ? tr('当前系统不支持') : copyOn ? tr('已开启') : tr('已关闭'),
        () => copyReady ? open('copy') : onpage('general'))}
      {@render item('panels-top-left', tr('应用范围'), appSummary, () => onpage('apps'))}
    </div>
  </section>

  <section aria-labelledby="configuration-heading">
    <h2 id="configuration-heading">{tr('翻译配置')}</h2>
    <div class="panel">
      {@render item('layers', tr('当前方案'), safeName(activeProfileName), () => open('profiles'), true)}
      {@render item('languages', tr('语言方向'), direction, () => onpage('profiles'))}
      <button class="row" onclick={() => onpage('provider')}>
        {@render field('server', tr('翻译服务'))}
        <span class="flex overview-value">
          {service.name} · <span>{service.scope}</span>{@render icon('chevron-right')}
        </span>
      </button>
    </div>
  </section>
</div>

<dialog bind:this={dialog} aria-labelledby="overview-dialog-title" onclose={() => { if (!dialog?.open) menu = null; }}>
  {#if menu}
    <div class="form overview-options">
      <h2 id="overview-dialog-title">{tr(titles[menu])}</h2>
      {#if stale}
        <p role="alert">{tr('设置已变更，请关闭后重新选择。')}</p>
      {:else if menu === 'pause'}
        {#each [5, 30, -1] as minutes}
          <button class="btn" disabled={busy} onclick={() => choose(() => onpause(minutes))}>
            {minutes < 0 ? tr('直到恢复') : minutes + tr(' 分钟')}
          </button>
        {/each}
      {:else if menu === 'selection'}
        {#each Object.keys(triggers) as key}
          <button class="btn" aria-pressed={d.selection === key} disabled={busy}
            onclick={() => choose(() => onselection(key))}>
            {selectionLabel(key)}
          </button>
        {/each}
      {:else if menu === 'copy'}
        {#if !copyOn}
          <p>{tr('将自动读取允许应用中的复制内容，交给 {0}（{1}）或应用绑定的方案翻译。', service.name, service.scope)}</p>
          {#if /Mac/.test(navigator.platform)}
            <p>{tr('macOS 需要同时允许划词，且复制内容与前台选区一致。')}</p>
          {/if}
        {/if}
        <button class="btn" disabled={busy} onclick={() => choose(() => oncopy(!copyOn))}>
          {copyOn ? tr('关闭复制后翻译') : tr('启用复制后翻译')}
        </button>
      {:else if pending}
        {@const targetId = pending.id}
        {@const info = serviceSummary({ ...pending, desktop: d })}
        <p>{tr('切换到「{0}」后，后续使用此方案的文字会交给 {1}（{2}）翻译。', safeName(pending.name), info.name, info.scope)}</p>
        <button class="primary" disabled={busy} onclick={() => choose(() => onprofile(targetId))}>
          {tr('确认切换')}
        </button>
      {:else}
        {#each profileStore?.profiles ?? [] as profile (profile.id)}
          {@const info = serviceSummary({ ...profile, desktop: d })}
          {@const needsNetwork = blockedLocally(profile.provider, profile.api_base_url, profile.model)}
          <button class="btn" aria-pressed={profile.id === live.active_profile_id} disabled={busy || (d.local_only && needsNetwork)}
            onclick={() => {
              if (profile.id === live.active_profile_id) dialog.close();
              else if (needsNetwork) pendingProfile = profile.id;
              else choose(() => onprofile(profile.id));
            }}>
            <span class="cut">{safeName(profile.name)}</span><small>{info.name} · {info.scope}</small>
          </button>
        {/each}
        <button class="link" onclick={() => choose(() => onpage('profiles'))}>{tr('管理翻译方案')}{@render icon('chevron-right')}</button>
      {/if}
      <button onclick={() => dialog.close()}>{tr('取消')}</button>
    </div>
  {/if}
</dialog>
