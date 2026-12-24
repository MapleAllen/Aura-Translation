<script lang="ts">
  import { tr } from './i18n.svelte';
  import type { TranslationProfilesStore } from './translationProfiles';
  import { blockedLocally, triggers, type Application } from './dashboard';
  import type { ApplicationRule, DesktopPreferences } from './appConfig';
  import { icons } from './dashboardArt';
  let {
    apps,
    desktop: d,
    triggersOff,
    openMode,
    store,
    refresh,
    failed,
    loading,
    save,
  }: {
    apps: Application[];
    desktop: DesktopPreferences;
    triggersOff: boolean;
    openMode: () => void;
    store: TranslationProfilesStore | null;
    refresh: () => void;
    failed: boolean;
    loading: boolean;
    save: (change: Partial<DesktopPreferences>) => void;
  } = $props();
  let query = $state(''),
    filter = $state('all'),
    expanded = $state('');
  const selectionOn = $derived(d.selection !== 'off');
  const enabled = (id: string) => d.rules[id]?.enabled ?? d.default_on;
  const search = $derived(query.trim().toLowerCase());
  function matches(app: Application, text: string) {
    if (app.name.toLowerCase().includes(text)) return true;
    // Keep localized apps searchable by their executable name without exposing directories.
    const file = app.id.split(/[\\/]/).pop()?.toLowerCase();
    return file?.endsWith('.exe') && file.slice(0, -4).includes(text);
  }
  const results = $derived(
    apps.filter(
      (a) =>
        matches(a, search) &&
        (filter === 'all' || enabled(a.id) === (filter === 'on')),
    ),
  );
  function update(app: Application, change: Partial<ApplicationRule>) {
    const rule = {
      ...(d.rules[app.id] ?? { enabled: null, trigger: '', profile: '' }),
      name: app.name,
      ...change,
    };
    const rules = { ...d.rules };
    if (rule.enabled === null && !rule.trigger && !rule.profile) delete rules[app.id];
    else rules[app.id] = rule;
    save({ rules });
  }
  function changeRule(app: Application, select: HTMLSelectElement, key: 'trigger' | 'profile') {
    const value = select.value;
    select.value = d.rules[app.id]?.[key] ?? '';
    update(app, { [key]: value });
  }
</script>

<div class="panel">
  <div class="row">
    <b>{tr('自动翻译权限')}</b>
    <div class="seg">
      {#each [true, false] as value}<button
          aria-pressed={d.default_on === value}
          class:selected={d.default_on === value}
          onclick={() => save({ default_on: value })}
        >
          {value ? tr('默认开启') : tr('默认关闭')}
        </button>{/each}
    </div>
  </div>
</div>
{#if triggersOff}
  <p class="note" role="status">
    {tr('划词和复制翻译均已关闭。')}<button class="link" onclick={openMode}>{tr('前往触发与显示')}</button>
  </p>
{/if}
<section>
  <div class="flex wrap space sectionhead">
    <label class="flex grow">
      <svg class="ico" viewBox="0 0 24 24" aria-hidden="true">{@html icons.search}</svg><input
        class="grow"
        type="search"
        aria-label={tr('搜索应用')}
        placeholder={tr('搜索应用')}
        bind:value={query}
      />
    </label>
    <button class="icon" aria-label={tr('刷新应用')} onclick={refresh} disabled={loading}>
      <svg class="ico" viewBox="0 0 24 24" aria-hidden="true">{@html icons['refresh-cw']}</svg>
    </button>
    <div class="seg">
      {#each Object.entries({ all: tr('全部'), on: tr('已开启'), off: tr('已关闭') }) as [id, name]}<button
          class:selected={filter === id}
          aria-pressed={filter === id}
          onclick={() => (filter = id)}
        >
          {name}
        </button>{/each}
    </div>
  </div>
  {#if failed}<p role="alert">{tr('无法识别应用')}</p>{/if}
  <div class="panel">
    {#each results as app (app.id)}
      {@const rule = d.rules[app.id]}
      {@const on = enabled(app.id)}
      <div class="row">
        {#if app.icon?.startsWith('data:image/')}<img class="tile" src={app.icon} alt="" />{:else}<span
            class="tile"
          >
            {app.name.slice(0, 1)}
          </span>{/if}
        <b class="grow cut" title={app.name}>{app.name}</b>
        {#if on}
          <button
            class="app-rule"
            aria-label={tr('设置 ') + app.name}
            aria-expanded={expanded === app.id}
            onclick={() => (expanded = expanded === app.id ? '' : app.id)}
          >
            <span class="cut">
              {selectionOn && rule?.trigger ? (rule.trigger === 'off' ? tr('不划词') : tr(triggers[rule.trigger])) : tr('跟随全局')}
              {#if rule?.profile}
                · {store?.profiles.find((p) => p.id === rule?.profile)?.name ?? tr('方案已移除')}
              {/if}
            </span> ›
          </button>
        {/if}
        <button
          class="switch"
          role="switch"
          aria-label={app.name + tr(' 自动翻译')}
          aria-checked={on}
          onclick={() => update(app, { enabled: !on === d.default_on ? null : !on })}
        ></button>
      </div>
      {#if on && expanded === app.id}
        <div class="row wrap">
          {#if selectionOn}
            <label>
              {tr('划词方式')}
              <select
                aria-label={tr('应用划词方式')}
                value={rule?.trigger ?? ''}
                onchange={(e) => changeRule(app, e.currentTarget, 'trigger')}
              >
                <option value="">{tr('跟随全局')}</option>
                {#each Object.entries(triggers) as [id, label]}
                  <option value={id}>{id === 'modifier' ? tr('按住 {0} 划词', d.modifier) : tr(label)}</option>
                {/each}
              </select>
            </label>
          {:else if !triggersOff}
            <button class="link" onclick={openMode}>{tr('划词已关闭，前往触发与显示')}</button>
          {/if}
          <label>
            {tr('翻译方案')}
            <select
              aria-label={tr('应用翻译方案')}
              value={rule?.profile ?? ''}
              onchange={(e) => changeRule(app, e.currentTarget, 'profile')}
            >
              <option value="">{tr('跟随当前方案')}</option>
              {#each store?.profiles ?? [] as p}
                {@const blocked = d.local_only && blockedLocally(p.provider, p.api_base_url, p.model)}
                <option value={p.id} disabled={blocked}>{p.name}{blocked ? tr('（仅本机策略已阻止）') : ''}</option>
              {/each}
            </select>
          </label>
        </div>
      {/if}
    {:else}<p class="empty">
        {loading ? tr('正在识别应用…') : apps.length ? tr('没有匹配的应用') : tr('暂无可识别的应用')}
      </p>{/each}
  </div>
</section>
