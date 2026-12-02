<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { tick, untrack } from 'svelte';
  import HistoryList from './HistoryList.svelte';
  import LanguageSelector from './LanguageSelector.svelte';
  import ProfileManager from './ProfileManager.svelte';
  import type { AppConfig, Provider } from './appConfig';
  import { cloneAppConfig, createDefaultAppConfig } from './appConfig';
  import { languageTag } from './languages';
  import {
    formatTranslationError,
    shouldShowPlaintextApiKeyWarning,
    usesSystemCredentialStorage,
  } from './notifications';
  import type { ProviderProbeResult, RuntimeStatus } from './runtimeStatus';
  import type { TranslationHistoryEntry } from './translationHistory';
  import type { TranslationProfilesStore } from './translationProfiles';
  import type { SystemCapabilities } from './capabilities';

  const PROVIDER_OPTIONS: { value: Provider; label: string }[] = [
    { value: 'deepseek', label: 'DeepSeek' },
    { value: 'openrouter', label: 'OpenRouter' },
    { value: 'ollama', label: 'Ollama（本地）' },
  ];

  type ProviderDefaults = {
    base_url: string;
    models: string[];
  };

  type SettingsSection = 'general' | 'provider' | 'profiles' | 'history';

  type SettingsSnapshot = {
    config: AppConfig;
    revision: number;
    profiles: TranslationProfilesStore;
    runtime_status: RuntimeStatus;
  };

  const PROBE_FIELDS = ['active_profile_id', 'provider', 'api_base_url', 'model', 'api_key'] as const;
  const LANGUAGE_FIELDS = ['source_lang', 'target_lang'] as const;
  const GLOBAL_EDITABLE_GROUPS: readonly (readonly (keyof AppConfig)[])[] = [
    ['hotkey'],
    ['aura_mode_enabled'],
    ['aura_guard_enabled'],
    ['window_pinned'],
    ['notifications_enabled'],
  ];
  const EDITABLE_GROUPS: readonly (readonly (keyof AppConfig)[])[] = [
    [...PROBE_FIELDS, 'api_key_storage', 'available_models'],
    LANGUAGE_FIELDS,
    ...GLOBAL_EDITABLE_GROUPS,
  ];

  const SETTINGS_SECTIONS: Array<{ id: SettingsSection; label: string }> = [
    { id: 'general', label: '通用' },
    { id: 'provider', label: '翻译服务' },
    { id: 'profiles', label: '配置方案' },
    { id: 'history', label: '历史记录' },
  ];

  type Props = {
    visible: boolean;
    onclose: () => void;
    onsaved?: (config: AppConfig) => void;
    hotkeyConflictMessage?: string;
  };

  let { visible, onclose, onsaved, hotkeyConflictMessage = '' }: Props = $props();

  let config: AppConfig = $state(createDefaultAppConfig());
  let activeSection = $state<SettingsSection>('general');
  let sectionChosen = false;
  let resumeDraft = $state(false);
  let providerRouteRevision = 0;
  let configLoaded = $state(false);
  let guestAvailable = $state(false);
  let scrollArea = $state<HTMLElement | null>(null);
  let showApiKey = $state(false);
  let changingProvider = $state(false);
  let providerChangeId = 0;
  let probeId = 0;
  let saving = $state(false);
  let applyingProfile = $state(false);
  let settingsRefreshPending = false;
  let refreshingSettings = false;
  let settingsRefreshFailed = $state(false);
  let testingProvider = $state(false);
  let saveMessage = $state('');
  let saveErrorMessage = $state('');
  let panelErrorMessage = $state('');
  let hotkeyInputMessage = $state('');
  let isCapturingHotkey = $state(false);
  let historyEntries = $state<TranslationHistoryEntry[]>([]);
  let historyLoaded = $state(false);
  let historyLoadFailed = $state(false);
  let historyRequestId = 0;
  let historyRefreshPending = false;
  let historyMutationsPending = 0;
  let historyMutationQueue = Promise.resolve();
  let profileDraftName = $state('');
  let capabilities = $state<SystemCapabilities>({
    aura_mode: 'unsupported',
    global_shortcut: 'unsupported',
    manual_translation_in_settings: false,
  });
  let probeResult = $state<ProviderProbeResult | null>(null);
  let activeSettings = $state<SettingsSnapshot | null>(null);
  let draftBaseline = $state<AppConfig | null>(null);
  let overlappingChanges = $state(false);

  let trialRunning = $state(false);
  let trialFeedback = $state<TrialFeedback | null>(null);
  let continueButton = $state<HTMLButtonElement>();

  const profileStore = $derived(activeSettings?.profiles ?? null);
  const runtimeStatus = $derived(activeSettings?.runtime_status ?? null);
  const settingsMutation = $derived(saving || trialRunning || applyingProfile);
  const differentProfile = $derived(
    !!draftBaseline && !!activeSettings && draftBaseline.active_profile_id !== activeSettings.config.active_profile_id,
  );
  const settingsConflict = $derived(differentProfile || overlappingChanges || settingsRefreshFailed);
  const activeProfileName = $derived(profileName(profileStore, activeSettings?.config.active_profile_id));
  const draftProfileName = $derived(profileName(profileStore, draftBaseline?.active_profile_id));
  const draftProfileExists = $derived(profileStore?.profiles.some((profile) => profile.id === draftBaseline?.active_profile_id));
  const showGuestEntry = $derived(guestAvailable && runtimeStatus?.can_translate_now === false);
  const showSetupContinue = $derived(!resumeDraft && !settingsConflict && activeSection === 'provider' && trialFeedback?.ok === true);
  const showManualEntry = $derived(
    capabilities.manual_translation_in_settings && !!runtimeStatus?.can_translate_now && !showSetupContinue,
  );
  const needsProviderSetup = $derived(!activeSettings?.config.setup_completed || runtimeStatus?.can_translate_now === false);
  const globalShortcutReady = $derived(capabilities.global_shortcut === 'ready');
  const providerCanTest = $derived(
    !settingsConflict && !applyingProfile && !changingProvider && !!config.api_base_url.trim() && !!config.model.trim() &&
      (config.provider === 'ollama' || !!config.api_key.trim()),
  );

  const hasUnsavedChanges = $derived(draftBaseline !== null && !sameEditableConfig(configForCurrentPlatform(config), draftBaseline));

  const saveStatusLabel = $derived.by(() => {
    if (saving) return '正在保存到本地配置...';
    if (saveErrorMessage) return saveErrorMessage;
    if (hasUnsavedChanges) return '有未保存的更改';
    return saveMessage;
  });

  $effect(() => {
    if (!visible) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<AppConfig>('config-updated', ({ payload }) => {
      if (activeSettings && payload && !sameFields(activeSettings.config, payload, PROBE_FIELDS)) {
        clearProviderFeedback();
      }
      requestSettingsRefresh();
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    }).catch((error) => {
      console.error('Failed to subscribe to settings changes:', error);
    }).finally(() => {
      if (!disposed) void loadConfig();
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  });

  $effect(() => {
    if (!visible || !configLoaded || activeSection !== 'history') return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    historyLoadFailed = false;
    void listen('translation-history-changed', () => {
      if (!disposed) void refreshHistory();
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    }).catch((error) => {
      console.error('Failed to subscribe to history changes:', error);
    }).finally(() => {
      if (!disposed) void refreshHistory();
    });
    return () => {
      disposed = true;
      historyRequestId += 1;
      unlisten?.();
    };
  });

  $effect(() => {
    if ((!differentProfile && !overlappingChanges) || settingsRefreshFailed ||
        settingsMutation || !draftBaseline || !activeSettings) return;
    const draft = configForCurrentPlatform(config);
    const current = configForCurrentPlatform(activeSettings.config);
    if (differentProfile ? !sameEditableConfig(draft, draftBaseline) : hasOverlappingChanges(draftBaseline, draft, current)) return;
    untrack(() => applySettingsSnapshot(activeSettings!));
  });

  async function loadConfig() {
    configLoaded = false;
    guestAvailable = false;
    changingProvider = false;
    providerChangeId += 1;
    panelErrorMessage = '';
    hotkeyInputMessage = '';
    saveMessage = '';
    saveErrorMessage = '';
    probeResult = null;
    showApiKey = false;
    trialFeedback = null;

    try {
      const [snapshot, nextCapabilities, guestStatus] = await Promise.all([
        invoke<SettingsSnapshot>('get_settings_snapshot'),
        invoke<SystemCapabilities>('get_system_capabilities'),
        invoke<{ available: boolean }>('get_guest_trial_status').catch(() => null),
      ]);
      capabilities = nextCapabilities;
      applySettingsSnapshot(snapshot, { discardDraft: true });
      guestAvailable = guestStatus?.available === true;
      if (!sectionChosen) {
        activeSection = snapshot.config.setup_completed && snapshot.runtime_status.can_translate_now ? 'general' : 'provider';
      }
      configLoaded = true;
      void synchronizeSettings();
    } catch (e) {
      panelErrorMessage = '无法从桌面后端加载设置和配置方案。';
      console.error('Failed to load config:', { error: e });
    }
  }

  function selectSection(section: SettingsSection) {
    sectionChosen = true;
    activeSection = section;
    panelErrorMessage = '';
    showApiKey = false;
    if (scrollArea) scrollArea.scrollTop = 0;
  }

  export function openProviderSettings(resumeTranslationDraft: boolean) {
    providerRouteRevision += 1;
    resumeDraft = resumeTranslationDraft;
    selectSection('provider');
  }

  function requestSettingsRefresh() {
    settingsRefreshPending = true;
    void synchronizeSettings();
  }

  async function synchronizeSettings() {
    if (!configLoaded || settingsMutation || refreshingSettings) return;
    refreshingSettings = true;
    try {
      while (settingsRefreshPending && visible && !settingsMutation) {
        settingsRefreshPending = false;
        const snapshot = await invoke<SettingsSnapshot>('get_settings_snapshot');
        if (settingsMutation) settingsRefreshPending = true;
        else if (!settingsRefreshPending && visible) applySettingsSnapshot(snapshot);
      }
    } catch (error) {
      settingsRefreshFailed = true;
      console.error('Failed to synchronize settings:', error);
    } finally {
      refreshingSettings = false;
    }
  }

  function profileName(store: TranslationProfilesStore | null, id: string | undefined) {
    return store?.profiles.find((profile) => profile.id === id)?.name ?? id ?? '';
  }

  function sameFields(left: AppConfig, right: AppConfig, fields: readonly (keyof AppConfig)[]) {
    return fields.every((field) => JSON.stringify(left[field]) === JSON.stringify(right[field]));
  }

  function sameEditableConfig(left: AppConfig, right: AppConfig) {
    return EDITABLE_GROUPS.every((fields) => sameFields(left, right, fields));
  }

  function hasOverlappingChanges(base: AppConfig, draft: AppConfig, current: AppConfig) {
    return EDITABLE_GROUPS.some((fields) =>
      !sameFields(base, draft, fields) && !sameFields(base, current, fields) && !sameFields(draft, current, fields),
    );
  }

  function applySettingsSnapshot(
    snapshot: SettingsSnapshot,
    { discardDraft = false, submitted, createdProfile = false }: {
      discardDraft?: boolean;
      submitted?: AppConfig;
      createdProfile?: boolean;
    } = {},
  ) {
    if (activeSettings && snapshot.revision < activeSettings.revision) return;
    const previousActive = activeSettings?.config;
    const nameWasEdited = profileDraftName !== activeProfileName;
    const next = configForCurrentPlatform(snapshot.config);
    const currentDraft = configForCurrentPlatform(config);
    const base = submitted ?? draftBaseline;
    const preserveDraft = !discardDraft && base && !sameEditableConfig(base, currentDraft);
    activeSettings = snapshot;
    settingsRefreshFailed = false;

    if (!nameWasEdited || discardDraft || previousActive?.active_profile_id !== next.active_profile_id) {
      profileDraftName = profileName(snapshot.profiles, next.active_profile_id);
    }
    if (!previousActive || !sameFields(previousActive, next, PROBE_FIELDS)) {
      clearProviderFeedback();
      showApiKey = false;
      saveMessage = '';
    } else if (!sameFields(previousActive, next, LANGUAGE_FIELDS)) {
      trialFeedback = null;
    }
    if (preserveDraft && !createdProfile && currentDraft.active_profile_id !== next.active_profile_id) return;

    const merged = cloneAppConfig(next);
    if (preserveDraft) {
      if (!submitted && !createdProfile && hasOverlappingChanges(base, currentDraft, next)) {
        overlappingChanges = true;
        return;
      }
      for (const fields of createdProfile ? GLOBAL_EDITABLE_GROUPS : EDITABLE_GROUPS) {
        if (sameFields(base, currentDraft, fields)) continue;
        for (const field of fields) Object.assign(merged, { [field]: config[field] });
      }
    }
    if (createdProfile || (!preserveDraft && (previousActive?.active_profile_id !== next.active_profile_id || discardDraft))) {
      providerChangeId += 1;
      changingProvider = false;
    }
    config = merged;
    draftBaseline = next;
    overlappingChanges = false;
  }

  function configForCurrentPlatform(value: AppConfig): AppConfig {
    const next = cloneAppConfig(value);
    next.api_base_url = next.api_base_url.trim();
    next.model = next.model.trim();
    next.api_key = next.api_key.trim();
    if (next.api_key_storage === 'legacy_plaintext') next.api_key_storage = 'plaintext_fallback';
    if (capabilities.aura_mode !== 'ready') {
      next.aura_mode_enabled = false;
    }
    return next;
  }

  async function handleProviderChange(newProvider: Provider) {
    const requestId = ++providerChangeId;
    const previousModel = config.model;
    const profileId = config.active_profile_id;
    changingProvider = true;
    config.provider = newProvider;
    config.api_key = '';
    config.api_base_url = '';
    config.available_models = [];
    config.model = '';
    showApiKey = false;
    panelErrorMessage = '';
    saveErrorMessage = '';
    clearProviderFeedback();
    try {
      const defaults = await invoke<ProviderDefaults>('get_provider_defaults', { provider: newProvider });
      if (requestId !== providerChangeId) return;
      config.api_base_url = defaults.base_url;
      config.available_models = defaults.models;
      config.model = defaults.models.includes(previousModel) ? previousModel : defaults.models[0] ?? '';

      if (newProvider !== 'ollama' && config.api_key_storage === 'system') {
        try {
          const storedApiKey = await invoke<string>('load_provider_api_key', { provider: newProvider, profileId });
          if (requestId === providerChangeId && config.api_key_storage === 'system' && !config.api_key) {
            config.api_key = storedApiKey;
          }
        } catch (e) {
          if (requestId === providerChangeId) {
            panelErrorMessage = credentialError(e) ?? '无法读取该服务商的系统凭据。';
          }
        }
      }
    } catch (e) {
      if (requestId === providerChangeId) {
        panelErrorMessage = '无法加载服务商配置，请重新选择服务商。';
        console.error('Failed to fetch provider defaults:', e);
      }
    } finally {
      if (requestId === providerChangeId) changingProvider = false;
    }
  }

  function credentialError(error: unknown): string | undefined {
    return typeof error === 'string' && error.startsWith('系统凭据库') ? error : undefined;
  }

  function describeSaveError(error: unknown) {
    return String(error ?? '').startsWith('Hotkey save rejected:')
      ? '无法保存设置，请修正快捷键后重试。'
      : credentialError(error) ?? '无法保存到本地 Aura 配置。';
  }

  function clearProviderFeedback() {
    probeId += 1;
    testingProvider = false;
    probeResult = null;
    trialFeedback = null;
  }

  async function openTranslationEditor() {
    const failureMessage = '无法打开翻译窗口。';
    if (panelErrorMessage === failureMessage) panelErrorMessage = '';
    try {
      if (resumeDraft) {
        const revision = providerRouteRevision;
        await invoke('open_translation_editor', { resumeExisting: true });
        if (revision === providerRouteRevision) resumeDraft = false;
      } else {
        await invoke('open_translation_editor');
      }
    } catch (e) {
      panelErrorMessage = failureMessage;
      console.error('Failed to open translation editor:', e);
    }
  }

  async function refreshHistory() {
    if (historyMutationsPending > 0) {
      historyRefreshPending = true;
      return;
    }

    historyRefreshPending = false;
    const requestId = ++historyRequestId;
    historyLoadFailed = false;
    try {
      const entries = await invoke<TranslationHistoryEntry[]>('get_translation_history');
      if (requestId !== historyRequestId) return;
      historyEntries = entries;
      historyLoaded = true;
    } catch (error) {
      if (requestId !== historyRequestId) return;
      historyLoadFailed = true;
      console.error('Failed to load translation history:', error);
    }
  }

  async function copyHistoryResult(translatedText: string) {
    try {
      await invoke('copy_result_to_clipboard', { text: translatedText });
    } catch (e) {
      panelErrorMessage = '无法复制保存的译文。';
      console.error('Failed to copy history result:', { error: e });
    }
  }

  async function retryHistoryEntry(entryId: string, retryWithOriginal: boolean) {
    try {
      await invoke('replay_translation_history_entry', { entryId, retryWithOriginal });
    } catch (e) {
      panelErrorMessage = '无法重试选中的历史记录。';
      console.error('Failed to replay history entry:', { error: e });
    }
  }

  function deleteHistoryEntry(entryId: string) {
    return mutateHistory(
      () => invoke<TranslationHistoryEntry[]>('delete_translation_history_entry', { entryId }),
      '无法删除选中的历史记录。',
    );
  }

  function clearHistoryEntries() {
    return mutateHistory(
      () => invoke<TranslationHistoryEntry[]>('clear_translation_history'),
      '无法清空翻译历史。',
    );
  }

  function mutateHistory(mutate: () => Promise<TranslationHistoryEntry[]>, failureMessage: string) {
    historyRequestId += 1;
    historyMutationsPending += 1;
    historyMutationQueue = historyMutationQueue.then(async () => {
      try {
        historyEntries = await mutate();
        historyLoadFailed = false;
      } catch (error) {
        historyRefreshPending = true;
        if (visible && activeSection === 'history') panelErrorMessage = failureMessage;
        console.error('Failed to update translation history:', error);
      } finally {
        historyMutationsPending -= 1;
        if (historyMutationsPending === 0 && historyRefreshPending && visible && activeSection === 'history') {
          void refreshHistory();
        }
      }
    });
    return historyMutationQueue;
  }

  async function createProfile() {
    if (!profileDraftName.trim()) {
      panelErrorMessage = '请先输入配置方案名称，再保存新方案。';
      return;
    }

    if (!activeSettings || settingsConflict || changingProvider) return;
    await applyProfileAction(
      () => invoke<SettingsSnapshot>('create_translation_profile', {
        config: configForCurrentPlatform(config),
        name: profileDraftName.trim(),
        expectedRevision: activeSettings?.revision,
      }),
      '无法创建翻译配置方案。',
      (snapshot) => applySettingsSnapshot(snapshot, { createdProfile: true }),
    );
  }

  async function renameActiveProfile(profileId: string) {
    if (!profileDraftName.trim()) {
      panelErrorMessage = '请先输入配置方案名称，再重命名当前方案。';
      return;
    }

    if (settingsConflict) return;
    await applyProfileAction(
      () => invoke('rename_translation_profile', {
        profileId,
        name: profileDraftName.trim(),
      }),
      '无法重命名当前翻译配置方案。',
    );
  }

  async function activateProfile(profileId: string) {
    await applyProfileAction(
      () => invoke('activate_translation_profile', {
        profileId,
      }),
      '无法切换翻译配置方案。未保存的更改仍在此处。',
    );
  }

  async function deleteProfile(profileId: string) {
    if (settingsConflict) return;
    await applyProfileAction(
      () => invoke('delete_translation_profile', { profileId }),
      '无法删除选中的翻译配置方案。',
    );
  }

  async function applyProfileAction<T>(
    action: () => Promise<T>,
    message: string,
    applyResult?: (result: T) => void,
  ) {
    if (settingsMutation) return;
    applyingProfile = true;
    panelErrorMessage = '';
    try {
      const result = await action();
      if (applyResult) applyResult(result);
      else await reloadSettings();
      profileDraftName = activeProfileName;
    } catch (e) {
      if (e === 'settings_conflict') await recoverStaleSettings();
      else panelErrorMessage = message;
      console.error('Failed to update translation profiles:', { error: e });
    } finally {
      applyingProfile = false;
      void synchronizeSettings();
    }
  }

  async function reloadSettings(discardDraft = false) {
    const snapshot = await invoke<SettingsSnapshot>('get_settings_snapshot');
    applySettingsSnapshot(snapshot, { discardDraft });
    return snapshot;
  }

  async function loadCurrentSettings(discardDraft = false) {
    if (settingsMutation) return;
    applyingProfile = true;
    try {
      await reloadSettings(discardDraft);
    } catch (e) {
      settingsRefreshFailed = true;
      console.error('Failed to reload current settings:', { error: e });
    } finally {
      applyingProfile = false;
      void synchronizeSettings();
    }
  }

  function keepConflictingChanges() {
    if (activeSettings && draftBaseline && !settingsMutation) {
      applySettingsSnapshot(activeSettings, { submitted: draftBaseline });
    }
  }

  function handleHotkeyKeydown(e: KeyboardEvent) {
    if (e.key === 'Tab') return;
    e.preventDefault();
    e.stopImmediatePropagation();

    if (e.key === 'Escape') {
      (e.currentTarget as HTMLInputElement).blur();
      return;
    }

    if (['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)) return;

    const parts: string[] = [];
    if (e.ctrlKey || e.metaKey) parts.push('CmdOrCtrl');
    if (e.altKey) parts.push('Alt');
    if (e.shiftKey) parts.push('Shift');

    if (parts.length === 0) {
      hotkeyInputMessage = '快捷键至少需要包含一个修饰键。';
      return;
    }

    const key = e.key.length === 1 && /^[a-z0-9]$/i.test(e.key) ? e.key.toUpperCase() : null;
    if (!key) {
      hotkeyInputMessage = '请使用字母或数字键，并至少搭配一个修饰键。';
      return;
    }

    parts.push(key);
    config.hotkey = parts.join('+');
    hotkeyInputMessage = '';
  }

  async function recoverStaleSettings() {
    try {
      await reloadSettings();
      if (!settingsConflict) saveMessage = '设置已更新，请再试一次。';
    } catch (e) {
      settingsRefreshFailed = true;
      console.error('Failed to recover from a settings conflict:', { error: e });
    }
  }

  async function handleProviderProbe() {
    if (!providerCanTest || settingsMutation || testingProvider) return;
    const id = ++probeId;
    testingProvider = true;
    probeResult = null;
    const testedConfig = configForCurrentPlatform(config);
    const stillCurrent = () => id === probeId && !settingsConflict &&
      sameFields(testedConfig, configForCurrentPlatform(config), PROBE_FIELDS);

    try {
      const result = await invoke<ProviderProbeResult>('probe_provider', {
        config: testedConfig,
      });
      if (stillCurrent()) probeResult = result;
    } catch (e) {
      if (stillCurrent()) {
        probeResult = { ok: false, message: credentialError(e) ?? '无法从桌面后端运行服务商测试。' };
      }
      console.error('Failed to probe provider:', { error: e });
    } finally {
      if (id === probeId) testingProvider = false;
    }
  }

  type TrialTranslationResult = {
    ok: boolean;
    message: string;
    translated_text: string | null;
    config_changed: boolean;
  };

  type TrialFeedback =
    | { ok: true; message: string; translationLanguage: string | undefined }
    | { ok: false; message: string };

  async function persistDraft(expectedRevision: number) {
    const submitted = configForCurrentPlatform(config);
    const snapshot = await invoke<SettingsSnapshot>('save_config', { config: submitted, expectedRevision });
    applySettingsSnapshot(snapshot, { submitted });
    return snapshot.config;
  }

  async function handleTrialTranslation(event: MouseEvent) {
    if (!activeSettings || !providerCanTest || settingsMutation || testingProvider) return;
    const revision = activeSettings.revision;
    const trialButton = event.currentTarget;
    trialRunning = true;
    clearProviderFeedback();
    panelErrorMessage = '';
    saveErrorMessage = '';
    let saved = false;

    try {
      const nextConfig = await persistDraft(revision);
      saved = true;

      const result = await invoke<TrialTranslationResult>('trial_translate', {
        config: nextConfig,
      });

      const latest = result.config_changed || result.ok ? await reloadSettings().catch((error) => {
        settingsRefreshFailed = true;
        throw error;
      }) : null;
      if (result.config_changed || (latest && !sameFields(nextConfig, latest.config, [...PROBE_FIELDS, ...LANGUAGE_FIELDS]))) {
        trialFeedback = { ok: false, message: '当前配置已切换，请用新配置重新试译。' };
      } else if (result.ok && latest) {
        trialFeedback = {
          ok: true,
          message: result.translated_text || result.message,
          translationLanguage: result.translated_text ? languageTag(nextConfig.target_lang) : undefined,
        };
        onsaved?.(latest.config);
        await tick();
        if (visible && (document.activeElement === trialButton || document.activeElement === document.body)) {
          continueButton?.focus();
        }
      } else {
        trialFeedback = { ok: false, message: formatTranslationError(result.message) };
      }
    } catch (e) {
      if (e === 'settings_conflict') {
        await recoverStaleSettings();
      } else if (saved) {
        trialFeedback = {
          ok: false,
          message: credentialError(e) ?? '试译流程未完成。请重试。',
        };
      } else {
        saveErrorMessage = describeSaveError(e);
      }
      console.error('Failed to run the trial translation:', { error: e });
    } finally {
      trialRunning = false;
      void synchronizeSettings();
    }
  }

  async function saveConfig() {
    if (!activeSettings || settingsConflict || settingsMutation || changingProvider) return;
    const revision = activeSettings.revision;
    saving = true;
    saveMessage = '';
    saveErrorMessage = '';
    panelErrorMessage = '';

    try {
      const nextConfig = await persistDraft(revision);
      saveMessage = '设置已保存';
      onsaved?.(nextConfig);
      hotkeyInputMessage = '';
    } catch (e) {
      if (e === 'settings_conflict') await recoverStaleSettings();
      else saveErrorMessage = describeSaveError(e);
      console.error('Failed to save config:', { error: e });
    } finally {
      saving = false;
      void synchronizeSettings();
    }
  }
</script>

{#snippet settingSwitch(label: string, checked: boolean, toggle: () => void, disabled = false, testId?: string)}
  <button
    class="aura-console-switch"
    class:is-on={checked}
    role="switch"
    aria-checked={checked}
    aria-label={label}
    type="button"
    {disabled}
    data-testid={testId}
    onclick={toggle}
  >
    <span class="aura-console-switch-thumb"></span>
  </button>
{/snippet}

{#if visible}
  <div class="aura-glass-panel settings-shell">
    <header class="settings-header">
      <div class="settings-title" data-tauri-drag-region title="拖动窗口">
        <h1 data-tauri-drag-region>设置</h1>
      </div>
      {#if resumeDraft || showGuestEntry || showManualEntry}
        <button class="aura-console-button window-action" type="button" onclick={openTranslationEditor}
          disabled={trialRunning || (resumeDraft && settingsMutation)}>
          {resumeDraft ? '返回翻译' : showGuestEntry ? '返回在线试译' : '打开翻译'}
        </button>
      {/if}
      <button class="close-button" type="button" aria-label="关闭设置" onclick={onclose}>
        <svg aria-hidden="true" width="16" height="16" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.8">
          <path stroke-linecap="round" d="m6 6 12 12M18 6 6 18" />
        </svg>
      </button>
    </header>

    <nav class="settings-nav" aria-label="设置类别" data-testid="settings-nav">
      {#each SETTINGS_SECTIONS as section (section.id)}
        <button
          type="button"
          data-testid={`settings-nav-${section.id}`}
          aria-pressed={activeSection === section.id}
          disabled={trialRunning || applyingProfile}
          onclick={() => selectSection(section.id)}
        >
          {section.label}
        </button>
      {/each}
    </nav>

    <main class="settings-content" bind:this={scrollArea} data-testid="settings-workspace">
      {#if panelErrorMessage}
        <p class="message error-message" role="alert" data-testid="settings-panel-error">{panelErrorMessage}</p>
      {/if}
      {#if !configLoaded}
        {#if !panelErrorMessage}
          <p class="description" role="status">正在加载设置…</p>
        {/if}
      {:else if activeSection === 'provider'}
        <section class="provider-section" aria-labelledby="connection-heading">
          <div class="section-intro">
            <h2 id="connection-heading">连接设置</h2>
            {#if needsProviderSetup}
              <p class="description">
                {config.provider === 'ollama' ? '启动本地 Ollama，填写已安装的模型名称。' : '选择服务商，填写模型 ID 和 API Key。'}
              </p>
            {/if}
          </div>

          <div class="provider-fields">
            <label class="field">
              <span>服务商</span>
              <select
                value={config.provider}
                onchange={(event) => handleProviderChange(event.currentTarget.value as Provider)}
                disabled={trialRunning}
                class="aura-console-select"
              >
                {#each PROVIDER_OPTIONS as option (option.value)}
                  <option value={option.value}>{option.label}</option>
                {/each}
              </select>
            </label>
            <label class="field">
              <span>模型</span>
              <input
                type="text"
                bind:value={config.model}
                oninput={clearProviderFeedback}
                list="provider-models"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                disabled={changingProvider || trialRunning}
                class="aura-console-input"
              />
              <datalist id="provider-models">
                {#each config.available_models as model (model)}
                  <option value={model}></option>
                {/each}
              </datalist>
            </label>
            <label class="field full-field">
              <span>API 地址</span>
              <input
                type="url"
                bind:value={config.api_base_url}
                oninput={clearProviderFeedback}
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                disabled={changingProvider || trialRunning}
                class="aura-console-input"
              />
            </label>

            {#if config.provider !== 'ollama'}
              <div class="field full-field">
                <label for="api-key">API Key</label>
                <div class="credential-input">
                  <input
                    id="api-key"
                    type={showApiKey ? 'text' : 'password'}
                    bind:value={config.api_key}
                    oninput={clearProviderFeedback}
                    placeholder="sk-..."
                    autocomplete="off"
                    spellcheck="false"
                    disabled={trialRunning}
                    class="aura-console-input"
                  />
                  <button
                    type="button"
                    class="reveal-button"
                    aria-controls="api-key"
                    aria-label={showApiKey ? '隐藏 API Key' : '显示 API Key'}
                    onclick={() => (showApiKey = !showApiKey)}
                  >
                    <svg aria-hidden="true" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7">
                      {#if showApiKey}
                        <path stroke-linecap="round" d="m3 3 18 18M10.6 10.6a2 2 0 0 0 2.8 2.8M6.1 6.1A12.7 12.7 0 0 0 3 12s3.4 6 9 6c1.3 0 2.5-.3 3.6-.8M10 6.2a9 9 0 0 1 2-.2c5.6 0 9 6 9 6a12.8 12.8 0 0 1-2.1 2.6" />
                      {:else}
                        <path stroke-linecap="round" stroke-linejoin="round" d="M3 12s3.4-6 9-6 9 6 9 6-3.4 6-9 6-9-6-9-6Z" />
                        <circle cx="12" cy="12" r="2.5" />
                      {/if}
                    </svg>
                  </button>
                </div>
              </div>
            {/if}
          </div>

          <div class="provider-actions">
            {#if showSetupContinue}
              <button class="aura-console-button" data-variant="primary" type="button"
                bind:this={continueButton} onclick={openTranslationEditor}>开始翻译</button>
            {:else if needsProviderSetup || trialRunning || trialFeedback}
              <button
                class="aura-console-button"
                data-variant="primary"
                type="button"
                disabled={!providerCanTest || trialRunning || saving || testingProvider}
                data-testid="onboarding-trial-button"
                onclick={handleTrialTranslation}
              >
                {trialRunning ? '试译中…' : '保存并试译示例'}
              </button>
            {/if}
            <button
              class="aura-console-button"
              type="button"
              disabled={!providerCanTest || testingProvider || trialRunning || saving}
              data-testid="probe-provider-button"
              onclick={handleProviderProbe}
            >
              {testingProvider ? '测试中…' : '测试连接'}
            </button>
          </div>

          {#if probeResult}
            <p
              class="message"
              class:success-message={probeResult.ok}
              class:error-message={!probeResult.ok}
              role="status"
              data-testid="provider-probe-message"
            >
              {probeResult.message}
            </p>
          {/if}
          {#if trialFeedback}
            <p
              class="message"
              class:success-message={trialFeedback.ok}
              class:error-message={!trialFeedback.ok}
              role="status"
              data-testid={trialFeedback.ok ? 'onboarding-success' : 'onboarding-trial-message'}
            >
              <strong>{trialFeedback.ok ? '示例试译成功' : '示例试译失败'}</strong>
              {#if trialFeedback.ok && trialFeedback.translationLanguage !== undefined}
                <span class="aura-passage" lang={trialFeedback.translationLanguage} dir="auto">{trialFeedback.message}</span>
              {:else}
                <span>{trialFeedback.message}</span>
              {/if}
            </p>
          {/if}

          {#if config.provider !== 'ollama'}
            <section class="storage-section" aria-labelledby="storage-heading">
              <h3 id="storage-heading"><label for="api-key-storage">API Key 存储</label></h3>
              <select
                id="api-key-storage"
                bind:value={config.api_key_storage}
                disabled={trialRunning}
                class="aura-console-select"
              >
                <option value="system">系统凭据库（推荐）</option>
                <option value="plaintext_fallback">本机配置文件（明文）</option>
              </select>
              {#if shouldShowPlaintextApiKeyWarning(config.provider, config.api_key_storage)}
                <p class="message warning-message" data-testid="plaintext-api-key-warning">
                  明文模式会把 API Key 写入本机 Aura 配置。请使用低权限密钥。
                </p>
              {:else if usesSystemCredentialStorage(config.api_key_storage)}
                <p class="description" data-testid="system-api-key-storage-note">API Key 将存入操作系统的凭据库。</p>
              {/if}
            </section>
          {/if}
        </section>
      {:else if activeSection === 'general'}
        <section class="general-section" aria-labelledby="language-heading">
          <h2 id="language-heading">默认翻译语言</h2>
          <div class="settings-languages">
            <LanguageSelector
              sourceLang={config.source_lang}
              targetLang={config.target_lang}
              onchange={(source, target) => {
                config.source_lang = source;
                config.target_lang = target;
              }}
            />
          </div>
        </section>

        <section class="general-section" aria-labelledby="actions-heading">
          <h2 id="actions-heading">触发方式</h2>
          <div class="hotkey-field">
            <label for="hotkey-capture">快捷键</label>
            <div class="hotkey-control">
              <input
                id="hotkey-capture"
                class="aura-console-input"
                type="text"
                value={config.hotkey}
                readonly
                disabled={!globalShortcutReady}
                aria-describedby="hotkey-instructions"
                onfocus={() => (isCapturingHotkey = true)}
                onblur={() => (isCapturingHotkey = false)}
                onkeydown={handleHotkeyKeydown}
              />
              <span aria-hidden="true">
                {globalShortcutReady ? (isCapturingHotkey ? '请按下组合键' : '点击修改') : '当前不可用'}
              </span>
            </div>
            <p class="description" id="hotkey-instructions">
              {#if globalShortcutReady}
                翻译剪贴板文字，再按一次收起或召回译文。
              {:else}
                当前桌面会话不支持全局快捷键。可在翻译窗口粘贴或输入原文。
              {/if}
            </p>
            {#if hotkeyInputMessage}
              <p class="message warning-message" role="status" data-testid="hotkey-input-message">{hotkeyInputMessage}</p>
            {/if}
            {#if hotkeyConflictMessage}
              <p class="message warning-message" role="status" data-testid="hotkey-conflict-inline">{hotkeyConflictMessage}</p>
            {/if}
          </div>

          <div class="preference-row">
            <div>
              <p class="preference-label">Aura 模式</p>
              {#if capabilities.aura_mode === 'ready'}
                <p class="description">复制文字后自动翻译。</p>
              {:else}
                <p class="description" data-testid="aura-mode-platform-note">当前桌面会话不支持自动剪贴板翻译。</p>
              {/if}
            </div>
            {@render settingSwitch('Aura 模式', config.aura_mode_enabled, () => {
              if (capabilities.aura_mode === 'ready') config.aura_mode_enabled = !config.aura_mode_enabled;
            }, capabilities.aura_mode !== 'ready')}
          </div>
          <div class="preference-row">
            <div>
              <p class="preference-label">敏感剪贴板保护</p>
              <p class="description">Aura 模式会跳过疑似密码、令牌和长凭据。</p>
            </div>
            {@render settingSwitch('敏感剪贴板保护', config.aura_guard_enabled, () => {
              config.aura_guard_enabled = !config.aura_guard_enabled;
            })}
          </div>
        </section>

        <section class="general-section" aria-labelledby="window-heading">
          <h2 id="window-heading">窗口与通知</h2>
          <div class="preference-row">
            <div>
              <p class="preference-label">固定窗口</p>
              <p class="description">保持译文窗口可见并置顶，记住位置与大小。</p>
            </div>
            {@render settingSwitch('固定窗口', config.window_pinned, () => {
              config.window_pinned = !config.window_pinned;
            })}
          </div>
          <div class="preference-row">
            <div>
              <p class="preference-label">后台翻译通知</p>
              <p class="description">翻译窗隐藏时通知结果。关闭后仍会提示关键错误。</p>
            </div>
            {@render settingSwitch('后台翻译通知', config.notifications_enabled, () => {
              config.notifications_enabled = !config.notifications_enabled;
            }, false, 'notifications-toggle')}
          </div>
        </section>
      {:else if activeSection === 'profiles'}
        <fieldset class="profiles-fields" disabled={settingsMutation || settingsConflict}>
          <ProfileManager
            store={profileStore}
            draftName={profileDraftName}
            ondraftnamechange={(value) => (profileDraftName = value)}
            oncreate={changingProvider ? undefined : createProfile}
            onrename={renameActiveProfile}
            onactivate={activateProfile}
            ondelete={deleteProfile}
          />
        </fieldset>
      {:else}
        {#if historyLoadFailed}
          <div class="mb-4">
            <p class="message error-message" role="alert">无法加载翻译历史。</p>
            <button class="aura-console-button" type="button" onclick={refreshHistory}>重新加载历史</button>
          </div>
        {/if}
        {#if historyLoaded}
          <HistoryList
            entries={historyEntries}
            oncopy={copyHistoryResult}
            onretry={retryHistoryEntry}
            ondelete={deleteHistoryEntry}
            onclear={clearHistoryEntries}
          />
        {:else if !historyLoadFailed}
          <p class="description" role="status">正在加载翻译历史…</p>
        {/if}
      {/if}
    </main>

    <footer class="settings-footer" class:has-conflict={settingsConflict}>
      {#if settingsConflict}
        <div class="settings-conflict" data-testid="settings-profile-conflict">
          <p class="save-status" role="status">
            {#if settingsRefreshFailed}
              无法刷新当前设置。未保存的更改仍在此处。
            {:else if differentProfile}
              当前使用「{activeProfileName}」。此处保留「{draftProfileName}」的未保存更改。
            {:else}
              当前设置已更新。此处保留你的未保存更改。
            {/if}
          </p>
          <div class="conflict-actions">
            {#if settingsRefreshFailed}
              <button class="aura-console-button" type="button" disabled={settingsMutation}
                onclick={() => loadCurrentSettings()}>重新加载</button>
            {:else}
              {#if differentProfile && draftProfileExists}
                <button class="aura-console-button" type="button" data-testid="settings-resume-draft"
                  disabled={settingsMutation} onclick={() => activateProfile(draftBaseline!.active_profile_id)}>
                  切回并继续编辑
                </button>
              {:else if !differentProfile}
                <button class="aura-console-button" type="button" disabled={settingsMutation}
                  onclick={keepConflictingChanges}>保留我的更改</button>
              {/if}
              <button class="aura-console-button" type="button" data-testid="settings-load-current"
                disabled={settingsMutation} onclick={() => loadCurrentSettings(true)}>放弃更改并加载当前方案</button>
            {/if}
          </div>
        </div>
      {:else}
        <p
        class="save-status"
        class:error-text={!!saveErrorMessage}
        class:changed-text={!saveErrorMessage && hasUnsavedChanges}
        data-testid={saveErrorMessage ? 'save-error-message' : undefined}
        role="status"
        >{saveStatusLabel}</p>
      {/if}
      <button
        class="aura-console-button"
        data-variant={activeSection === 'provider' && (needsProviderSetup || showSetupContinue) ? undefined : 'primary'}
        type="button"
        disabled={!configLoaded || changingProvider || settingsMutation || settingsConflict}
        onclick={saveConfig}
      >
        {saving ? '正在保存…' : '保存设置'}
      </button>
    </footer>
  </div>
{/if}

<style>
  .settings-shell {
    --settings-gutter: clamp(1.125rem, 4.8vw, 1.75rem);
    color-scheme: light dark;
    display: grid;
    grid-template-rows: auto auto minmax(0, 1fr) auto;
    background: var(--color-aura-glass);
    font-size: 0.875rem;
  }

  .settings-header {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    min-height: 3.75rem;
    padding: 0.45rem var(--settings-gutter);
  }

  .settings-title {
    display: flex;
    flex: 1;
    align-items: center;
    align-self: stretch;
  }

  .settings-title h1 {
    font-size: 1.0625rem;
    font-weight: 640;
    line-height: 1.25;
  }

  .window-action {
    min-height: 2rem;
    white-space: nowrap;
  }

  .close-button, .reveal-button {
    display: grid;
    width: 2rem;
    height: 2rem;
    flex: 0 0 auto;
    place-items: center;
    border-radius: 0.375rem;
    color: var(--color-aura-text-dim);
  }

  .close-button:hover, .reveal-button:hover {
    background: var(--color-aura-surface-soft);
    color: var(--color-aura-text);
  }

  .settings-nav {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 0.25rem;
    padding: 0 var(--settings-gutter);
    border-bottom: 1px solid var(--color-aura-border);
  }

  .settings-nav button {
    position: relative;
    min-height: 2.5rem;
    padding: 0.375rem 0.125rem;
    border-radius: 0.375rem 0.375rem 0 0;
    color: var(--color-aura-text-dim);
    white-space: nowrap;
  }

  .settings-nav button:hover {
    background: var(--color-aura-surface-soft);
    color: var(--color-aura-text);
  }

  .settings-nav button[aria-pressed='true'] {
    color: var(--color-aura-text);
    font-weight: 640;
  }

  .settings-nav button[aria-pressed='true']::after {
    position: absolute;
    right: 14%;
    bottom: -1px;
    left: 14%;
    height: 2px;
    border-radius: 2px;
    background: var(--color-aura-accent);
    content: '';
  }

  .settings-nav button:focus-visible, .close-button:focus-visible, .reveal-button:focus-visible,
  .preference-row :global(.aura-console-switch:focus-visible) {
    outline: 2px solid var(--color-aura-accent);
    outline-offset: -2px;
  }

  .settings-content {
    min-width: 0;
    overflow: auto;
    overscroll-behavior: contain;
    padding: 1.125rem var(--settings-gutter) 1.5rem;
    scrollbar-color: var(--color-aura-border-accent) transparent;
    scrollbar-width: thin;
  }

  .settings-content h2, .settings-content h3 {
    color: var(--color-aura-text);
    font-family: var(--font-display);
    font-weight: 640;
  }

  .settings-content h2 {
    font-size: 1.0625rem;
    line-height: 1.4;
  }

  .settings-content h3 {
    font-size: 0.9375rem;
    line-height: 1.4;
  }

  .section-intro {
    display: grid;
    gap: 0.375rem;
    margin-bottom: 1rem;
  }

  .description {
    color: var(--color-aura-text-dim);
    font-size: 0.8125rem;
    line-height: 1.5;
  }

  .provider-fields {
    display: grid;
    grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr);
    gap: 0.875rem;
  }

  .field {
    display: grid;
    min-width: 0;
    gap: 0.3rem;
    font-size: 0.8125rem;
    font-weight: 590;
  }

  .field :is(input, select) {
    min-width: 0;
    font-weight: 450;
  }

  .full-field {
    grid-column: 1 / -1;
  }

  .credential-input, .hotkey-control {
    position: relative;
  }

  .credential-input input {
    padding-right: 2.65rem;
  }

  .reveal-button, .hotkey-control span {
    position: absolute;
    top: 50%;
    right: 0.25rem;
    transform: translateY(-50%);
  }

  .provider-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-top: 0.875rem;
  }

  .storage-section {
    display: grid;
    gap: 0.625rem;
    margin-top: 1.5rem;
    padding-top: 1rem;
    border-top: 1px solid var(--color-aura-border);
  }

  .general-section + .general-section {
    margin-top: 1.125rem;
  }

  .general-section h2 {
    margin-bottom: 0.625rem;
  }

  .settings-languages > :global(div) {
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: end;
  }

  .settings-languages :global(.aura-console-icon-button) {
    align-self: end;
    width: 2.1rem;
    height: 2.6rem;
  }

  .settings-languages :global(.aura-section-title) {
    color: var(--color-aura-text);
    font-family: inherit;
    font-size: 0.8125rem;
    font-weight: 590;
    letter-spacing: normal;
  }

  .hotkey-field {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(11.75rem, 53%);
    align-items: center;
    gap: 0.4rem 0.75rem;
    padding-bottom: 0.75rem;
  }

  .hotkey-field label, .preference-label {
    color: var(--color-aura-text);
    font-weight: 590;
  }

  .preference-row .description {
    margin-top: 0.2rem;
  }

  .hotkey-field .description, .hotkey-field .message {
    grid-column: 1 / -1;
  }

  .hotkey-control input {
    padding-right: 6.5rem;
  }

  .hotkey-control span {
    right: 0.75rem;
    color: var(--color-aura-text-dim);
    font-size: 0.75rem;
    pointer-events: none;
  }

  .hotkey-control:focus-within span {
    color: var(--color-aura-text);
  }

  .preference-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 1rem;
    min-height: 3.35rem;
    padding: 0.45rem 0;
    border-top: 1px solid var(--color-aura-border);
  }

  .preference-row :global(.aura-console-switch:not(.is-on)) {
    background: var(--color-aura-surface-soft);
    border-color: var(--color-aura-border-accent);
  }

  .preference-row :global(.aura-console-switch:not(.is-on) .aura-console-switch-thumb) {
    background: var(--color-aura-text-muted);
  }

  .preference-row :global(.aura-console-switch:disabled) {
    opacity: 0.55;
  }

  .message {
    display: grid;
    gap: 0.25rem;
    margin: 0.625rem 0;
    padding: 0.5rem 0.625rem;
    border: 1px solid var(--color-aura-border);
    border-radius: 0.375rem;
    background: var(--color-aura-surface-soft);
    font-size: 0.8125rem;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .settings-content > .message:first-child, .storage-section .message {
    margin-top: 0;
  }

  .error-message {
    color: var(--color-aura-text);
    background: var(--color-aura-danger-surface);
  }

  .warning-message {
    color: var(--color-aura-warning);
    border-color: var(--color-aura-warning-border);
    background: var(--color-aura-warning-surface);
  }

  .success-message {
    color: var(--color-aura-text);
    border-color: var(--color-aura-success);
  }

  .settings-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    min-height: 3.625rem;
    padding: 0.55rem var(--settings-gutter);
    border-top: 1px solid var(--color-aura-border);
    background: var(--color-aura-surface-soft);
  }

  .settings-footer button {
    flex: 0 0 auto;
  }

  .settings-footer.has-conflict {
    align-items: flex-end;
  }

  .settings-conflict {
    display: grid;
    min-width: 0;
    gap: 0.375rem;
  }

  .conflict-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
  }

  .profiles-fields {
    min-width: 0;
  }

  .save-status {
    color: var(--color-aura-text-dim);
    font-size: 0.8125rem;
    overflow-wrap: anywhere;
  }

  .save-status.changed-text {
    color: var(--color-aura-warning);
  }

  .save-status.error-text {
    color: var(--color-aura-text);
    font-weight: 640;
  }
</style>
