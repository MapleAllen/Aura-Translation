<script lang="ts">
  import { tr } from './i18n.svelte';
  import { icons } from './dashboardArt';
  import { languageLabel } from './languages';
  import type { TranslationProfilesStore } from './translationProfiles';

  type Props = {
    store: TranslationProfilesStore | null;
    draftName: string;
    ondraftnamechange?: (value: string) => void;
    onservice?: () => void;
    oncreate?: () => void;
    onrename?: (profileId: string) => void;
    onactivate?: (profileId: string) => void;
    ondelete?: (profileId: string) => void;
  };

  let { store, draftName, ondraftnamechange, onservice, oncreate, onrename, onactivate, ondelete }: Props =
    $props();

  const activeProfile = $derived(
    store?.profiles.find((profile) => profile.id === store.active_profile_id) ?? null,
  );

  const DELETE_CONFIRM_TIMEOUT_MS = 5000;
  let confirmingDeleteId = $state<string | null>(null);
  let deleteConfirmTimer: ReturnType<typeof setTimeout> | null = null;

  function clearDeleteConfirmTimer() {
    if (deleteConfirmTimer !== null) {
      clearTimeout(deleteConfirmTimer);
      deleteConfirmTimer = null;
    }
  }

  function enterDeleteConfirm(profileId: string) {
    clearDeleteConfirmTimer();
    confirmingDeleteId = profileId;
    deleteConfirmTimer = setTimeout(() => {
      confirmingDeleteId = null;
      deleteConfirmTimer = null;
    }, DELETE_CONFIRM_TIMEOUT_MS);
  }

  function cancelDeleteConfirm() {
    clearDeleteConfirmTimer();
    confirmingDeleteId = null;
  }

  function commitDelete(profileId: string) {
    clearDeleteConfirmTimer();
    confirmingDeleteId = null;
    ondelete?.(profileId);
  }

  function providerLabel(provider: string) {
    switch (provider) {
      case 'compatible':
        return tr('兼容接口');
      case 'mcp':
        return 'MCP';
      case 'deepseek':
        return 'DeepSeek';
      case 'dsh':
        return 'DeepSeek Harness';
      case 'openrouter':
        return 'OpenRouter';
      case 'ollama':
        return 'Ollama';
      default:
        return provider;
    }
  }


  $effect(() => {
    return () => clearDeleteConfirmTimer();
  });
</script>

<section class="space-y-4">
  <div class="grid gap-2.5 md:grid-cols-[minmax(0,1fr)_auto_auto]">
    <input
      value={draftName}
      oninput={(event) => ondraftnamechange?.((event.currentTarget as HTMLInputElement).value)}
      placeholder={tr('配置方案名称')}
      aria-label={tr('配置方案名称')}
    />
    <button class="primary" type="button" onclick={oncreate} disabled={!oncreate}> {tr('另存为新方案')} </button>
    <button
      class="btn"
      type="button"
      onclick={() => activeProfile && onrename?.(activeProfile.id)}
      disabled={!activeProfile}
    >
      {tr('重命名当前方案')}
    </button>
  </div>

  {#if !store || store.profiles.length === 0}
    <div
      class="rounded-lg border border-dashed border-aura-border bg-aura-surface-soft px-3.5 py-3 text-xs leading-relaxed text-aura-text-dim"
    >
      {tr('暂无翻译方案')}
    </div>
  {:else}
    <div class="panel" data-testid="profile-list">
      {#each store.profiles as profile (profile.id)}
        <div class="row wrap" data-testid="profile-row">
          <span class="tile" class:blue={profile.id !== store.active_profile_id}>
            <svg class="ico" viewBox="0 0 24 24" aria-hidden="true">{@html icons.layers}</svg>
          </span>
          <div class="grow">
            <div class="flex flex-wrap items-center gap-2">
              <p class="truncate text-sm font-medium text-aura-text">{profile.name}</p>
              {#if profile.id === store.active_profile_id}
                <span
                  class="rounded-full border border-aura-border-accent bg-aura-accent-soft px-2.5 py-0.5 text-xs font-medium text-aura-accent"
                >
                  {tr('当前')}
                </span>
              {/if}
            </div>
            <p class="cut mt-1 text-xs text-aura-text-dim">
              {providerLabel(profile.provider)} · {profile.model} · {languageLabel(profile.source_lang)} → {languageLabel(
                profile.target_lang,
              )}
            </p>
          </div>

          <div class="flex wrap justify-end">
            {#if profile.id !== store.active_profile_id}
              <button class="btn" type="button" onclick={() => onactivate?.(profile.id)}> {tr('启用')} </button>
            {:else if onservice}<button class="link" onclick={onservice}>{tr('配置服务')}</button>{/if}

            {#if confirmingDeleteId === profile.id}
              <div class="flex flex-wrap items-center gap-2" data-testid="delete-confirm-group">
                <span>{tr('同时移除此方案保存的系统凭据。')}</span>
                <button
                  class="btn"
                  data-variant="primary"
                  type="button"
                  data-testid="delete-confirm-commit"
                  onclick={() => commitDelete(profile.id)}
                >
                  {tr('确认删除')}
                </button>
                <button
                  class="btn"
                  type="button"
                  data-testid="delete-confirm-cancel"
                  onclick={cancelDeleteConfirm}
                >
                  {tr('取消')}
                </button>
              </div>
            {:else}
              <button
                class="btn"
                type="button"
                aria-label={tr('删除配置方案 {0}', profile.name)}
                data-testid="delete-profile-button"
                onclick={() => enterDeleteConfirm(profile.id)}
                disabled={store.profiles.length <= 1}
              >
                {tr('删除')}
              </button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}
</section>
