<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { tick, untrack } from 'svelte';
  import HistoryList from './HistoryList.svelte';
  import DashboardOverview from './DashboardOverview.svelte';
  import DashboardApps from './DashboardApps.svelte';
  import DashboardService from './DashboardService.svelte';
  import {
    asDraft,
    blockedLocally,
    destination,
    serviceApproved,
    validAddress,
    mergeDraft,
    pages,
    triggers,
    termError,
    type Draft,
    type Application,
    type Page as SettingsSection,
  } from './dashboard';
  import { icons } from './dashboardArt';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { applyAppearance } from './theme';
  import { version } from '../../package.json';
  import license from '../../LICENSE?raw';
  import lucide from '../../prototype/Lucide-LICENSE.txt?raw';
  import './dashboard.css';
  import ProfileManager from './ProfileManager.svelte';
  import type { AppConfig, Provider } from './appConfig';
  import { createDefaultAppConfig } from './appConfig';
  import { LANGUAGES, sameLanguage } from './languages';
  import { formatTranslationError } from './notifications';
  import type { ProviderProbeResult, RuntimeStatus } from './runtimeStatus';
  import { replayHistory, type TranslationHistoryEntry } from './translationHistory';
  import type { TranslationProfilesStore } from './translationProfiles';
  import type { SystemCapabilities } from './capabilities';

  type ProviderDefaults = {
    base_url: string;
    models: string[];
  };

  type SettingsSnapshot = {
    config: AppConfig;
    hotkey_registered: boolean;
    revision: number;
    profiles: TranslationProfilesStore;
    runtime_status: RuntimeStatus;
    credential_warning?: string | null;
  };

  const PROBE_FIELDS = ['active_profile_id', 'provider', 'api_base_url', 'model', 'api_key'] as const;
  const LANGUAGE_FIELDS = ['source_lang', 'target_lang'] as const;
  type Props = {
    visible: boolean;
    onclose: () => void;
    onsaved?: (config: AppConfig) => void;
    hotkeyConflictMessage?: string;
    selectionMessage?: string | null;
  };

  let { visible, onclose, onsaved, hotkeyConflictMessage = '', selectionMessage }: Props = $props();

  let config: Draft = $state(asDraft(createDefaultAppConfig()));
  let activeSection = $state<SettingsSection>('overview');
  let collapsed = $state(false);
  let sectionChosen = false;
  let resumeDraft = $state(false);
  let providerRouteRevision = 0;
  let configLoaded = $state(false);
  let guestAvailable = $state(false);
  let scrollArea = $state<HTMLElement | null>(null);

  let changingProvider = $state(false);
  let providerChangeId = 0;
  let probeId = 0;
  let saving = $state(false);
  let savingPreference = $state(false);
  let preferenceError = $state('');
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
  let historyVisit = 0;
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
  let draftBaseline = $state<Draft | null>(null);
  let overlappingChanges = $state(false);

  let trialRunning = $state(false);
  let trialFeedback = $state<TrialFeedback | null>(null);
  let continueButton = $state<HTMLButtonElement>();

  const profileStore = $derived(activeSettings?.profiles ?? null);
  const runtimeStatus = $derived(activeSettings?.runtime_status ?? null);
  const settingsMutation = $derived(saving || savingPreference || trialRunning || applyingProfile);
  const differentProfile = $derived(
    !!draftBaseline &&
      !!activeSettings &&
      draftBaseline.active_profile_id !== activeSettings.config.active_profile_id,
  );
  const settingsConflict = $derived(differentProfile || overlappingChanges || settingsRefreshFailed);
  const activeProfileName = $derived(profileName(profileStore, activeSettings?.config.active_profile_id));
  const draftProfileName = $derived(profileName(profileStore, draftBaseline?.active_profile_id));
  const draftProfileExists = $derived(
    profileStore?.profiles.some((profile) => profile.id === draftBaseline?.active_profile_id),
  );
  const showSetupContinue = $derived(
    !resumeDraft && !settingsConflict && activeSection === 'provider' && trialFeedback?.ok === true,
  );
  const showManualEntry = $derived(
    capabilities.manual_translation_in_settings && !!runtimeStatus?.can_translate_now && !showSetupContinue,
  );

  const globalShortcutReady = $derived(capabilities.global_shortcut === 'ready');
  const live = $derived(activeSettings ? asDraft(activeSettings.config) : config);
  const hotkeyUnregistered = $derived(
    globalShortcutReady && !!live.hotkey && activeSettings?.hotkey_registered === false,
  );
  const d = $derived(live.desktop);
  const showGuestEntry = $derived(
    !d.local_only && !activeSettings?.credential_warning && guestAvailable && runtimeStatus?.can_translate_now === false,
  );
  const needsServiceSetup = $derived(
    !resumeDraft && !showGuestEntry && runtimeStatus?.can_translate_now === false,
  );
  const r = $derived(config.recipe);
  const copyReady = $derived(capabilities.aura_mode === 'ready');
  const selectionReady = $derived(copyReady && !/Linux/.test(navigator.platform));
  const selectionOn = $derived(selectionReady && d.selection !== 'off');
  const copyOn = $derived(copyReady && live.aura_mode_enabled);
  // A conflicting profile draft only prevents publishing that draft. Pausing
  // and privacy controls operate on the active revision, even during review.
  const preferenceBusy = $derived(settingsMutation || settingsRefreshFailed);
  const editingProfile = $derived(activeSection === 'provider' || activeSection === 'profiles');
  const blocked = $derived(d.local_only && blockedLocally(config.provider, config.api_base_url, config.model));
  // A privacy block suspends the current endpoint. Unrelated edits can still be saved.
  const blockedForSave = $derived(
    blocked && (activeSection === 'provider' || !activeSettings ||
      !sameFields(config, activeSettings.config, PROBE_FIELDS)),
  );
  const approved = $derived(serviceApproved(config));
  const validation = $derived(
    termError(r.terms) ||
      (sameLanguage(config.source_lang, config.target_lang) ? '原文语言和首选语言必须不同。' : '') ||
      (r.second && sameLanguage(r.second, config.target_lang) ? '第二语言和首选语言必须不同。' : '') ||
      (!changingProvider && !validAddress(config)
        ? config.provider === 'mcp' && config.api_base_url.startsWith('stdio:')
          ? '请填写启动命令。'
          : '请填写有效的 HTTP 或 HTTPS 地址，勿包含凭据、查询参数或片段。'
        : '') ||
      (!changingProvider && approved && !config.model.trim()
        ? config.provider === 'mcp' ? '请选择翻译工具。' : '请填写模型 ID。'
        : ''),
  );
  const providerCanTest = $derived(
    !settingsConflict &&
      !applyingProfile &&
      !changingProvider &&
      !blocked &&
      approved &&
      !validation &&
      (!['deepseek', 'openrouter'].includes(config.provider) || !!config.api_key.trim()),
  );

  const hasUnsavedChanges = $derived(
    draftBaseline !== null && !sameEditableConfig(configForCurrentPlatform(config), draftBaseline),
  );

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
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((error) => {
        console.error('Failed to subscribe to settings changes:', error);
      })
      .finally(() => {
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
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((error) => {
        console.error('Failed to subscribe to history changes:', error);
      })
      .finally(() => {
        if (!disposed) void refreshHistory();
      });
    return () => {
      disposed = true;
      historyRequestId += 1;
      historyVisit += 1;
      historyEntries = [];
      historyLoaded = false;
      historyRefreshPending = false;
      unlisten?.();
    };
  });

  $effect(() => {
    if (
      (!differentProfile && !overlappingChanges) ||
      settingsRefreshFailed ||
      settingsMutation ||
      !draftBaseline ||
      !activeSettings
    )
      return;
    const draft = configForCurrentPlatform(config);
    const current = configForCurrentPlatform(activeSettings.config);
    if (
      differentProfile
        ? !sameEditableConfig(draft, draftBaseline)
        : hasOverlappingChanges(draftBaseline, draft, current)
    )
      return;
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
        activeSection =
          !snapshot.credential_warning && snapshot.config.setup_completed && snapshot.runtime_status.can_translate_now
            ? 'overview'
            : 'provider';
      }
      configLoaded = true;
      void synchronizeSettings();
    } catch (e) {
      panelErrorMessage = '无法从桌面后端加载设置和配置方案。';
      console.error('Failed to load config:', { error: e });
    }
  }

  export function openPage(page: string) {
    if (['overview', 'general', 'apps', 'history', 'system'].includes(page)) selectSection(page as SettingsSection);
  }
  function selectSection(section: SettingsSection) {
    cancelConfirmation();
    sectionChosen = true;
    activeSection = section;
    preferenceError = '';
    rangePreview = null;
    saveMessage = '';
    panelErrorMessage = '';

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
    return !mergeDraft(asDraft(left), asDraft(right), asDraft(left)).dirty;
  }
  function hasOverlappingChanges(base: Draft, draft: Draft, current: Draft) {
    return mergeDraft(base, draft, current).conflict;
  }

  function applySettingsSnapshot(
    snapshot: SettingsSnapshot,
    {
      discardDraft = false,
      submitted,
      createdProfile = false,
    }: {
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
    if (!previousActive || !sameFields(previousActive, next, [...PROBE_FIELDS, 'recipe'])) {
      clearProviderFeedback();

      saveMessage = '';
    } else if (!sameFields(previousActive, next, LANGUAGE_FIELDS)) {
      trialFeedback = null;
    }
    if (preserveDraft && !createdProfile && currentDraft.active_profile_id !== next.active_profile_id) return;

    const result = preserveDraft ? mergeDraft(asDraft(base), currentDraft, next, createdProfile) : null;
    if (!submitted && !createdProfile && result?.conflict) {
      overlappingChanges = true;
      return;
    }
    const merged = result?.merged ?? asDraft(next);
    if (
      createdProfile ||
      (!preserveDraft && (previousActive?.active_profile_id !== next.active_profile_id || discardDraft))
    ) {
      providerChangeId += 1;
      changingProvider = false;
    }
    config = merged;
    draftBaseline = next;
    overlappingChanges = false;
  }

  function configForCurrentPlatform(value: AppConfig): Draft {
    const next = asDraft(value);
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

    changingProvider = true;
    config.provider = newProvider;
    config.api_key = '';
    config.api_base_url = '';
    config.available_models = [];
    config.model = '';

    panelErrorMessage = '';
    saveErrorMessage = '';
    clearProviderFeedback();
    try {
      const defaults = await invoke<ProviderDefaults>('get_provider_defaults', { provider: newProvider });
      if (requestId !== providerChangeId) return;
      config.api_base_url = defaults.base_url;
      config.available_models = defaults.models;
      config.model = defaults.models.includes(previousModel) ? previousModel : (defaults.models[0] ?? '');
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
      : (credentialError(error) ?? '无法保存到本地 Aura 配置。');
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
    if (!visible || activeSection !== 'history') return;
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
      historyEntries = entries ?? [];
      historyLoaded = true;
    } catch {
      if (requestId !== historyRequestId) return;
      historyLoadFailed = true;
      historyLoaded = false;
      historyEntries = [];
    }
  }

  async function historyAction(action: () => Promise<unknown>, message: string) {
    const visit = historyVisit;
    panelErrorMessage = '';
    try {
      await action();
    } catch {
      if (visible && activeSection === 'history' && visit === historyVisit) panelErrorMessage = message;
    }
  }

  function copyHistoryResult(entryId: string) {
    return historyAction(
      () => invoke('copy_translation_history_entry', { entryId }),
      '无法复制保存的译文。',
    );
  }

  function retryHistoryEntry(entryId: string, retryWithOriginal: boolean) {
    return historyAction(
      () => replayHistory(entryId, retryWithOriginal, live),
      '无法重译，请检查原方案、启动参数和隐私设置。',
    );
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
    const visit = historyVisit;
    historyMutationsPending += 1;
    historyMutationQueue = historyMutationQueue.then(async () => {
      try {
        const entries = await mutate();
        if (visible && activeSection === 'history' && visit === historyVisit && historyLoaded) {
          historyEntries = entries;
          historyLoadFailed = false;
        }
      } catch {
        historyRefreshPending = true;
        if (visible && activeSection === 'history' && visit === historyVisit) panelErrorMessage = failureMessage;
      } finally {
        historyMutationsPending -= 1;
        if (
          historyMutationsPending === 0 &&
          historyRefreshPending &&
          visible &&
          activeSection === 'history'
        ) {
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

    if (!activeSettings || settingsConflict || changingProvider || blocked || !approved || validation) return;
    await applyProfileAction(
      () =>
        invoke<SettingsSnapshot>('create_translation_profile', {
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
      () =>
        invoke('rename_translation_profile', {
          profileId,
          name: profileDraftName.trim(),
        }),
      '无法重命名当前翻译配置方案。',
    );
  }

  async function activateProfile(profileId: string) {
    await applyProfileAction(
      () =>
        invoke('activate_translation_profile', {
          profileId,
        }),
      '无法切换翻译配置方案。未保存的更改仍在此处。',
    );
  }

  async function deleteProfile(profileId: string) {
    if (settingsConflict) return;
    if (Object.values(d.rules).some((rule) => rule.profile === profileId)) {
      panelErrorMessage = '请先在应用管理中更换绑定方案。';
      return;
    }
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
    if (e.key === 'Tab' || e.isComposing) return;
    e.preventDefault();
    e.stopImmediatePropagation();

    if (e.key === 'Escape') {
      (e.currentTarget as HTMLInputElement).blur();
      return;
    }

    if (e.key === 'Backspace' || e.key === 'Delete') {
      clearHotkey();
      return;
    }
    if (['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)) return;

    const parts: string[] = [];
    if (e.ctrlKey) parts.push('Ctrl');
    if (e.metaKey) parts.push(/Mac/.test(navigator.platform) ? 'Cmd' : 'Meta');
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
    hotkeyInputMessage = '';
    if (!e.repeat) void savePreference({ hotkey: parts.join('+') });
  }

  function clearHotkey() {
    hotkeyInputMessage = '';
    if (live.hotkey) void savePreference({ hotkey: '' });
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
    const stillCurrent = () =>
      id === probeId &&
      !settingsConflict &&
      sameFields(testedConfig, configForCurrentPlatform(config), [...PROBE_FIELDS, 'recipe', 'desktop']);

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

  type TrialFeedback = { ok: true; message: string } | { ok: false; message: string };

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

      const latest =
        result.config_changed || result.ok
          ? await reloadSettings().catch((error) => {
              settingsRefreshFailed = true;
              throw error;
            })
          : null;
      if (
        result.config_changed ||
        (latest && !sameFields(nextConfig, latest.config, [...PROBE_FIELDS, ...LANGUAGE_FIELDS]))
      ) {
        trialFeedback = { ok: false, message: '当前配置已切换，请用新配置重新试译。' };
      } else if (result.ok && latest) {
        trialFeedback = {
          ok: true,
          message: '示例试译成功',
        };
        onsaved?.(latest.config);
        trialRunning = false;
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
        if (String(e).startsWith('Hotkey save rejected:') && draftBaseline)
          config.hotkey = draftBaseline.hotkey;
        saveErrorMessage = describeSaveError(e);
      }
      console.error('Failed to run the trial translation:', { error: e });
    } finally {
      trialRunning = false;
      void synchronizeSettings();
    }
  }

  async function saveConfig() {
    if (
      !activeSettings ||
      settingsConflict ||
      settingsMutation ||
      changingProvider ||
      blockedForSave ||
      !approved ||
      validation
    )
      return;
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
      else {
        if (String(e).startsWith('Hotkey save rejected:') && draftBaseline)
          config.hotkey = draftBaseline.hotkey;
        saveErrorMessage = describeSaveError(e);
      }
      console.error('Failed to save config:', { error: e });
    } finally {
      saving = false;
      void synchronizeSettings();
    }
  }
  let apps = $state<Application[]>([]),
    appLoading = $state(false),
    appFailed = $state(false);
  let autoStart = $state<boolean | null>(null),
    autoBusy = $state(false),
    autoFailed = $state(false);
  let confirmDialog = $state<HTMLDialogElement>();
  type DesktopChange = Partial<Draft['desktop']>;
  type PreferenceChange = Partial<Pick<Draft,
    'hotkey' | 'aura_mode_enabled' | 'aura_guard_enabled' | 'notifications_enabled' | 'window_pinned'
  >> & { desktop?: DesktopChange };
  type RangeKey = 'delay' | 'font' | 'opacity';
  let rangePreview = $state<{ key: RangeKey; value: number } | null>(null);
  let confirmation = $state<{
    title: string;
    detail: string;
    action: string;
    change: DesktopChange | { install: string };
    revision: number;
  } | null>(null);
  let now = $state(Date.now() / 1000);
  const paused = $derived(live.desktop.paused_until > now);
  const pageList = Object.keys(pages) as SettingsSection[];
  $effect(() => {
    if (configLoaded) applyAppearance(live);
  });
  $effect(() => {
    if (!configLoaded) return;
    if (selectionReady && ['overview', 'apps'].includes(activeSection)) untrack(() => void refreshApps());
    if (activeSection === 'system') untrack(() => void autostart());
  });
  $effect(() => {
    if (!paused) return;
    const timer = setInterval(() => (now = Date.now() / 1000), 1000);
    return () => clearInterval(timer);
  });
  async function refreshApps() {
    if (appLoading) return;
    appLoading = true;
    appFailed = false;
    try {
      const items = await invoke<Application[]>('applications');
      if (!Array.isArray(items)) throw new Error();
      apps = [
        ...new Map(
          items.filter((item) => item.id && item.name && item.id !== 'self').map((a) => [a.id, a]),
        ).values(),
      ];
    } catch {
      appFailed = true;
    } finally {
      appLoading = false;
    }
  }
  async function autostart(enabled?: boolean) {
    if (autoBusy) return;
    autoBusy = true;
    autoFailed = false;
    try {
      if (enabled !== undefined) await invoke('set_autostart', { enabled });
      const value = await invoke<boolean>('get_autostart');
      if (typeof value !== 'boolean') throw new Error();
      autoStart = value;
      autoFailed = enabled !== undefined && value !== enabled;
    } catch {
      autoFailed = true;
    } finally {
      autoBusy = false;
    }
  }
  // Only submit the changed preference against the last committed revision.
  // Provider credentials, model and recipe may still be unfinished drafts.
  async function savePreference({ desktop, ...global }: PreferenceChange) {
    if (!activeSettings || preferenceBusy) return;
    const submitted = asDraft(activeSettings.config);
    Object.assign(submitted, global);
    Object.assign(submitted.desktop, desktop);
    if (!copyReady) submitted.aura_mode_enabled = false;
    const retryHotkey = hotkeyUnregistered && global.hotkey === live.hotkey;
    if (!retryHotkey && sameEditableConfig(live, submitted)) return;

    savingPreference = true;
    preferenceError = '';
    try {
      const snapshot = retryHotkey
        ? await invoke<SettingsSnapshot>('retry_saved_hotkey', { hotkey: live.hotkey })
        : await invoke<SettingsSnapshot>('save_config', {
            config: submitted,
            expectedRevision: activeSettings.revision,
          });
      if (retryHotkey && refreshingSettings) settingsRefreshPending = true;
      applySettingsSnapshot(snapshot);
      if (!retryHotkey && !sameEditableConfig(submitted, snapshot.config)) {
        preferenceError = '设置未完全生效，已显示实际配置。';
        return;
      }
      if (desktop?.local_only !== undefined) {
        clearProviderFeedback();
        if (!desktop.local_only) {
          const status = await invoke<{ available: boolean }>('get_guest_trial_status').catch(() => null);
          guestAvailable = status?.available === true;
        }
      }
      if (!hotkeyConflictMessage || global.hotkey !== undefined) onsaved?.(snapshot.config);
      if (desktop?.days !== undefined || desktop?.keep !== undefined || desktop?.history !== undefined)
        void refreshHistory();
    } catch (e) {
      if (e === 'settings_conflict') {
        await recoverStaleSettings();
        preferenceError = '设置已变更，本次操作未保存。请核对后重试。';
      } else {
        preferenceError = String(e).startsWith('Hotkey save rejected:')
          ? '快捷键未生效，请尝试其他组合。'
          : '无法保存设置，已保留原值。';
      }
    } finally {
      savingPreference = false;
      void synchronizeSettings();
    }
  }

  function saveDesktop(desktop: DesktopChange) {
    return savePreference({ desktop });
  }
  function pause(minutes: number) {
    now = Date.now() / 1000;
    void saveDesktop({
      paused_until: minutes < 0 ? Number.MAX_SAFE_INTEGER : minutes ? Math.floor(now) + 60 * minutes : 0,
    });
  }
  type UpdateState = {
    phase: 'idle' | 'checking' | 'available' | 'current' | 'installing' | 'failed';
    version?: string;
  };
  let update = $state<UpdateState>({ phase: 'idle' });
  let updateError = $state('');
  let requestingUpdate = $state(false);
  const installing = $derived(update.phase === 'installing');
  const canInstall = $derived(!preferenceBusy && !hasUnsavedChanges && !settingsConflict && !requestingUpdate);
  $effect(() => {
    if (!visible || !capabilities.updater) return;
    let stopped = false;
    let stop: (() => void) | undefined;
    let sequence = 0;
    void (async () => {
      const off = await listen<UpdateState>('update-status', ({ payload }) => {
        sequence++;
        if (!stopped) {
          update = payload;
          updateError = '';
        }
      });
      if (stopped) return off();
      stop = off;
      const initial = await invoke<UpdateState>('update_status');
      if (!stopped && sequence === 0) update = initial;
    })().catch(() => {
      if (!stopped) updateError = '无法读取更新状态。';
    });
    return () => {
      stopped = true;
      stop?.();
    };
  });

  async function requestUpdate(approvedVersion?: string) {
    if (requestingUpdate || installing) return;
    requestingUpdate = true;
    updateError = '';
    try {
      if (approvedVersion) await invoke('install_update', { version: approvedVersion });
      else await invoke('check_for_update');
    } catch {
      updateError = approvedVersion ? '更新未安装，请重试或查看发布页。' : '无法检查更新，请稍后重试。';
    } finally {
      requestingUpdate = false;
    }
  }

  function confirmChange(title: string, detail: string, action: string, change: DesktopChange | { install: string }) {
    if (preferenceBusy || !activeSettings) return;
    confirmation = { title, detail, action, change, revision: activeSettings.revision };
    void tick().then(() => {
      if (confirmation && !confirmDialog?.open) confirmDialog?.showModal();
    });
  }
  // Native close events are queued. A previous close must not clear a dialog
  // that has already been reopened for another choice.
  function cancelConfirmation() {
    confirmation = null;
    if (confirmDialog?.open) confirmDialog.close();
  }
  function handleConfirmationCancel(event: Event) {
    event.preventDefault();
    if (!savingPreference) cancelConfirmation();
  }
  async function acceptChange() {
    if (!confirmation || confirmation.revision !== activeSettings?.revision || preferenceBusy) return;
    const pending = confirmation;
    if ('install' in pending.change) {
      cancelConfirmation();
      if (canInstall && update.phase === 'available' && update.version === pending.change.install)
        await requestUpdate(pending.change.install);
      return;
    }
    await saveDesktop(pending.change);
    if (confirmation === pending) cancelConfirmation();
  }
  function toggleLocalOnly() {
    if (d.local_only) {
      confirmChange('允许联网翻译？', '已启用的自动翻译也可以使用联网服务。', '允许联网', { local_only: false });
    } else {
      confirmChange('仅在本机翻译？', '回环服务也可能自行转发文本。请确认你信任所选的本机服务。', '确认启用', { local_only: true });
    }
  }
  function chooseSelection(value: string) {
    if (!selectionReady) return;
    if (value !== 'off' && !selectionOn) {
      const action = value === 'instant' ? '松开鼠标后自动翻译，无需复制。'
        : value === 'modifier' ? '松开鼠标时需按住 ' + d.modifier + '。' : '点击选区旁的图标后才发送。';
      const permission = /Mac/.test(navigator.platform) ? '请允许 Aura 使用辅助功能。' : '';
      confirmChange('启用「' + triggers[value] + '」？',
        permission + action + 'Aura 会读取允许应用中的选区，发送到 ' + destination(live.api_base_url) + ' 或应用绑定的方案。',
        '启用划词', { selection: value });
      return;
    }
    void saveDesktop({ selection: value });
  }
  function choosePreference(
    select: HTMLSelectElement,
    key: 'selection' | 'modifier' | 'face' | 'history' | 'limit' | 'keep' | 'days',
  ) {
    const value = select.value;
    // Keep the select on the committed value during consent, and on failure.
    select.value = String(d[key]);
    if (key === 'selection') return chooseSelection(value);
    const change = { [key]: typeof d[key] === 'number' ? Number(value) : value };
    if (key === 'keep' || key === 'days' || (key === 'history' && d.history === 'none')) {
      const policy = { ...d, ...change };
      const cutoff = policy.days ? Date.now() - policy.days * 86400000 : 0;
      if (!historyLoaded || historyLoadFailed || historyEntries.length > policy.keep ||
          historyEntries.some((entry) => entry.created_at_ms < cutoff)) {
        confirmChange('更改保留规则？', '超出新条数或期限的历史记录会被永久删除。', '确认更改', change);
        return;
      }
    }
    void saveDesktop(change);
  }
  async function commitRange(key: RangeKey, value: number) {
    await saveDesktop({ [key]: value });
    rangePreview = null;
  }
  async function windowAction(action: 'minimize' | 'toggleMaximize') {
    try {
      await getCurrentWindow()[action]();
    } catch {
      panelErrorMessage = '无法调整窗口。';
    }
  }
</script>

{#snippet icon(id: string)}
  <svg class="ico" viewBox="0 0 24 24" aria-hidden="true">{@html icons[id]}</svg>
{/snippet}
{#snippet toggle(label: string, value: boolean, change: () => void, disabled = false, testId?: string)}
  <div class="row">
    <b>{label}</b><button
      class="switch"
      role="switch"
      aria-label={label}
      aria-checked={value}
      onclick={change}
      {disabled}
      data-testid={testId}
    ></button>
  </div>
{/snippet}
{#snippet range(
  label: string,
  key: 'delay' | 'font' | 'opacity',
  min: number,
  max: number,
  step: number,
  unit: string,
)}
  {@const value = rangePreview?.key === key ? rangePreview.value : d[key]}
  <label class="row">
    <b>{label}</b><span class="flex">
      <input
        type="range"
        aria-label={label}
        {min}
        {max}
        {step}
        {value}
        oninput={(e) => (rangePreview = { key, value: e.currentTarget.valueAsNumber })}
        onchange={(e) => commitRange(key, e.currentTarget.valueAsNumber)}
      /><output>{value}{unit}</output>
    </span>
  </label>
{/snippet}
{#snippet history()}
  {#if historyLoadFailed}<div>
      <p role="alert" class="danger">无法加载翻译历史。</p>
      <button class="link" onclick={refreshHistory}>重新加载历史</button>
    </div>{/if}
  {#if historyLoaded}
    <HistoryList
      entries={historyEntries}
      profiles={profileStore}
      current={live}
      oncopy={copyHistoryResult}
      onretry={retryHistoryEntry}
      ondelete={deleteHistoryEntry}
      onclear={clearHistoryEntries}
    />
  {:else if !historyLoadFailed}<p role="status">正在加载翻译历史…</p>{/if}
{/snippet}
{#if visible}
  <div class="dashboard" class:collapsed>
    <dialog bind:this={confirmDialog} aria-labelledby="preference-title" oncancel={handleConfirmationCancel}>
      {#if confirmation}
        <div class="form">
          <h2 id="preference-title">{confirmation.title}</h2>
          {#if !savingPreference && confirmation.revision !== activeSettings?.revision}
            <p role="alert">设置已变更，请取消后重新选择。</p>
          {:else}
            <p>{confirmation.detail}</p>
          {/if}
          <div class="flex">
            <button class="btn" disabled={savingPreference} onclick={cancelConfirmation}>取消</button>
            <button
              class="primary"
              disabled={preferenceBusy || confirmation.revision !== activeSettings?.revision}
              aria-busy={savingPreference}
              onclick={acceptChange}
            >
              {confirmation.action}
            </button>
          </div>
        </div>
      {/if}
    </dialog>
    <aside class="rail">
      <div class="lights">
        <button title="关闭设置" aria-label="关闭设置" onclick={onclose}></button>
        <button title="最小化" aria-label="最小化" onclick={() => windowAction('minimize')}></button>
        <button title="切换窗口大小" aria-label="切换窗口大小" onclick={() => windowAction('toggleMaximize')}
        ></button>
      </div>
      <div class="brand">
        <div class="wordmark" data-tauri-drag-region>
          <img src="/aura.svg" alt="" draggable="false" />
          <span>Aura<span class="brand-suffix">{' Translation'}</span></span>
        </div>
        <button
          class="icon rail-toggle"
          aria-label={collapsed ? '展开侧栏' : '收起侧栏'}
          aria-expanded={!collapsed}
          aria-controls="settings-nav"
          onclick={() => (collapsed = !collapsed)}
        >
          {@render icon('chevrons-left')}
        </button>
      </div>
      <nav id="settings-nav" aria-label="设置类别" data-testid="settings-nav">
        {#each pageList as page}
          {#if page === 'apps' || page === 'about'}<hr />{/if}
          <button
            data-testid={'settings-nav-' + page}
            aria-label={pages[page][0]}
            title={pages[page][0]}
            aria-pressed={activeSection === page}
            class:selected={activeSection === page}
            disabled={trialRunning || applyingProfile || installing}
            onclick={() => selectSection(page)}
          >
            {@render icon(pages[page][1])}<span>{pages[page][0]}</span>
            {#if page === 'about' && update.phase === 'available'}<i class="update-dot" title="有新版本" aria-hidden="true"></i>{/if}
          </button>
        {/each}
      </nav>
    </aside>
    <div class="workspace">
      <main class="content" bind:this={scrollArea} data-testid="settings-workspace">
        <div class="pagehead">
          <h1 class="grow" data-tauri-drag-region>{pages[activeSection][0]}</h1>
          {#if activeSection === 'overview' && needsServiceSetup}
            <button class="primary" onclick={() => selectSection('provider')}>
              {@render icon('server')}配置翻译服务
            </button>
          {:else if resumeDraft ||
            (activeSection === 'overview' && configLoaded) ||
            (activeSection === 'provider' && (showGuestEntry || showManualEntry)) ||
            (activeSection === 'general' && showManualEntry)}
            <button
              class="primary"
              onclick={openTranslationEditor}
              disabled={trialRunning || (resumeDraft && settingsMutation)}
            >
              {@render icon('arrow-up-right')}{resumeDraft
                ? '返回翻译'
                : showGuestEntry
                  ? '返回在线试译'
                  : '打开翻译'}
            </button>
          {/if}
        </div>
        {#if activeSettings?.credential_warning && (!editingProfile || activeSettings.credential_warning !== saveErrorMessage)}
          <p class="note danger" role="alert">{activeSettings.credential_warning}</p>
        {/if}
        {#if panelErrorMessage}<p class="note danger" role="alert" data-testid="settings-panel-error">
            {panelErrorMessage}
          </p>{/if}
        {#if hotkeyUnregistered && (activeSection === 'overview' || activeSection === 'general')}
          <p role="status" class="note danger">
            快捷键 {live.hotkey} 已保存但未注册，可能与其他应用冲突。
            <button class="link" disabled={preferenceBusy} onclick={() => savePreference({ hotkey: live.hotkey })}>
              重试注册
            </button>
          </p>
        {/if}
        {#if !configLoaded}
          {#if !panelErrorMessage}<p role="status">正在加载设置…</p>{:else}<button
              class="btn"
              onclick={loadConfig}
            >
              重新加载
            </button>{/if}
        {:else if activeSection === 'overview'}
          {#if selectionMessage}<p class="note danger" role="status">{selectionMessage}</p>{/if}
          <DashboardOverview
            {live}
            {profileStore}
            {activeProfileName}
            {apps}
            {appLoading}
            {appFailed}
            {selectionReady}
            {copyReady}
            {paused}
            ready={!!runtimeStatus?.can_translate_now}
            busy={preferenceBusy}
            revision={activeSettings?.revision}
            onpage={selectSection}
            onmode={(mode) => saveDesktop({ mode })}
            onselection={chooseSelection}
            oncopy={(enabled) => savePreference({ aura_mode_enabled: enabled })}
            onpause={pause}
            onprofile={activateProfile}
          />
        {:else if activeSection === 'general'}
          <fieldset disabled={preferenceBusy}>
            <div class="two">
              {#each ['aura', 'normal'] as mode}
                <button
                  class="option"
                  class:selected={d.mode === mode}
                  aria-pressed={d.mode === mode}
                  onclick={() => saveDesktop({ mode })}
                >
                  {@render icon(mode === 'aura' ? 'scan-text' : 'columns-2')}<b class="grow">
                    {mode === 'aura' ? 'Aura 模式' : '普通模式'}
                  </b>{@render icon(d.mode === mode ? 'circle-check' : 'circle')}
                </button>
              {/each}
            </div>
            <section>
              <h2>触发方式</h2>
              <div class="panel">
                <label class="row">
                  <b>划词翻译</b><select
                    value={selectionReady ? d.selection : 'off'}
                    onchange={(e) => choosePreference(e.currentTarget, 'selection')}
                    disabled={!selectionReady}
                  >
                    {#each Object.entries(triggers) as [id, label]}<option value={id}>{label}</option>{/each}
                  </select>
                </label>
                {#if selectionOn}
                  {#if d.selection === 'modifier' || Object.values(d.rules).some((rule) => rule.trigger === 'modifier' && (rule.enabled ?? d.default_on))}
                    <label class="row">
                      <b>划词时按住</b><select value={d.modifier} onchange={(e) => choosePreference(e.currentTarget, 'modifier')}>
                        {#each ['Alt', 'Ctrl', 'Shift'] as key}<option>{key}</option>{/each}
                      </select>
                    </label>
                  {/if}
                  {@render range('划词后等待', 'delay', 30, 2000, 10, ' ms')}
                {/if}
                {@render toggle(
                  '复制后翻译',
                  copyOn,
                  () => void savePreference({ aura_mode_enabled: !copyOn }),
                  !copyReady,
                )}
                <div class="row">
                  <b>全局翻译快捷键</b>
                  <div class="flex hotkey">
                    <input
                      aria-label="快捷键"
                      value={live.hotkey}
                      readonly
                      disabled={!globalShortcutReady}
                      onfocus={() => (isCapturingHotkey = true)}
                      onblur={() => (isCapturingHotkey = false)}
                      onkeydown={handleHotkeyKeydown}
                      placeholder={isCapturingHotkey ? '按下组合键…' : '未设置'}
                    />
                    {#if live.hotkey && globalShortcutReady}<button
                        class="icon"
                        aria-label="移除快捷键"
                        onclick={clearHotkey}
                      >
                        {@render icon('x')}
                      </button>{/if}
                  </div>
                </div>
              </div>
              {#if capabilities.aura_mode !== 'ready'}<p class="note" data-testid="aura-mode-platform-note">
                  当前桌面会话不支持自动翻译，请使用翻译窗口。
                </p>{:else if /Linux/.test(navigator.platform)}<p class="note">
                  当前系统不支持划词，请使用复制翻译。
                </p>{:else if copyOn && /Mac/.test(navigator.platform)}<p class="note">
                  macOS 无法确认剪贴板写入者。请同时允许划词，只有复制内容与前台应用选区一致时才自动翻译。也可打开翻译窗口手动粘贴。
                </p>{/if}
              {#if hotkeyInputMessage}<p role="status" class="note danger" data-testid="hotkey-input-message">
                  {hotkeyInputMessage}
                </p>{/if}
              {#if hotkeyConflictMessage}<p
                  role="status"
                  class="note danger"
                  data-testid="hotkey-conflict-inline"
                >
                  {hotkeyConflictMessage}
                </p>{/if}
              {#if (selectionOn || copyOn) && paused}
                <p class="note" role="status">
                  自动翻译已暂停。<button class="link" onclick={() => pause(0)}>恢复翻译</button>
                </p>
              {:else if (selectionOn || copyOn) && !runtimeStatus?.can_translate_now}
                <p class="note" role="status">
                  当前方案不可用。<button class="link" onclick={() => selectSection('provider')}>配置翻译服务</button>
                </p>
              {/if}
              {#if selectionReady}
                <button class="link" onclick={() => selectSection('apps')}>
                  {@render icon('panels-top-left')}{!d.default_on && !Object.values(d.rules).some((rule) => rule.enabled)
                    ? '尚未允许任何应用，前往设置' : '按应用设置'}
                </button>
              {/if}
            </section>
            <section>
              <h2>译文显示</h2>
              <div class="panel">
                {@render toggle('显示单词释义和音标', d.dictionary, () => void saveDesktop({ dictionary: !d.dictionary }))}
                {@render toggle('普通翻译窗口置顶', live.window_pinned, () => void savePreference({ window_pinned: !live.window_pinned }))}
                {@render range('译文字号', 'font', 13, 26, 1, ' px')}
                {@render range('Aura 浮窗不透明度', 'opacity', 70, 100, 1, '%')}
              </div>
            </section>
          </fieldset>
        {:else if activeSection === 'provider'}
          <fieldset disabled={trialRunning || applyingProfile}>
            {#if selectionMessage && (!live.setup_completed || !runtimeStatus?.can_translate_now)}
              <p class="note danger" role="status">{selectionMessage}</p>
            {/if}
            <DashboardService
              bind:config
              {approved}
              {blocked}
              busy={settingsConflict || settingsMutation || testingProvider}
              changing={changingProvider}
              reset={clearProviderFeedback}
              changeProvider={handleProviderChange}
            />
            {#if probeResult}<p
                class="note"
                class:danger={!probeResult.ok}
                role="status"
                data-testid="provider-probe-message"
              >
                {probeResult.message}
              </p>{/if}
            {#if trialFeedback}<p
                class="note"
                class:danger={!trialFeedback.ok}
                role="status"
                data-testid={trialFeedback.ok ? 'onboarding-success' : 'onboarding-trial-message'}
              >
                {trialFeedback.message}
              </p>{/if}
            <div class="flex wrap service-actions">
              <button
                class="btn"
                disabled={!providerCanTest || settingsMutation || testingProvider}
                data-testid="probe-provider-button"
                onclick={handleProviderProbe}
              >
                {@render icon('activity')}{testingProvider ? '测试中…' : '测试连接'}
              </button>
              {#if showSetupContinue}<button
                  class="primary"
                  bind:this={continueButton}
                  onclick={openTranslationEditor}
                >
                  开始翻译
                </button>
              {:else}<button
                  class="btn"
                  data-testid="onboarding-trial-button"
                  disabled={!providerCanTest || settingsMutation || testingProvider}
                  onclick={handleTrialTranslation}
                >
                  {@render icon('languages')}{trialRunning ? '试译中…' : '保存并试译示例'}
                </button>{/if}
            </div>
          </fieldset>
        {:else if activeSection === 'profiles'}
          <fieldset disabled={settingsMutation || settingsConflict}>
            <ProfileManager
              store={profileStore}
              draftName={profileDraftName}
              ondraftnamechange={(v) => (profileDraftName = v)}
              oncreate={changingProvider || blocked || !approved || validation ? undefined : createProfile}
              onrename={renameActiveProfile}
              onactivate={activateProfile}
              ondelete={deleteProfile}
              onservice={() => selectSection('provider')}
            />
            <section>
              <h2>语言与风格</h2>
              <div class="panel">
                <label class="row">
                  <b>首选语言</b><select bind:value={config.target_lang} onchange={clearProviderFeedback}>
                    {#each LANGUAGES.slice(1) as lang}<option value={lang.code}>{lang.label}</option>{/each}
                  </select>
                </label>
                {@render toggle('智能双向', !!r.second, () => {
                  r.second = r.second ? '' : config.target_lang === 'English' ? 'Chinese' : 'English';
                  config.source_lang = 'auto';
                  clearProviderFeedback();
                })}
                {#if r.second}
                  <label class="row">
                    <b>第二语言</b><select bind:value={r.second} onchange={clearProviderFeedback}>
                      {#each LANGUAGES.slice(1) as lang}<option value={lang.code}>{lang.label}</option>{/each}
                    </select>
                  </label>
                {:else}
                  <label class="row">
                    <b>原文语言</b><select bind:value={config.source_lang} onchange={clearProviderFeedback}>
                      {#each LANGUAGES as lang}<option value={lang.code}>{lang.label}</option>{/each}
                    </select>
                  </label>
                {/if}
                <div class="form">
                  <label class="field">
                    自定义提示词<textarea
                      rows="3"
                      placeholder="领域、风格与格式要求"
                      bind:value={r.prompt}
                      oninput={clearProviderFeedback}></textarea>
                  </label>
                  <label class="field">
                    个人术语库<textarea
                      rows="3"
                      placeholder="每行一组，如 robust = 稳健的"
                      bind:value={r.terms}
                      oninput={clearProviderFeedback}></textarea>
                  </label>
                </div>
              </div>
            </section>
          </fieldset>
        {:else if activeSection === 'history'}
          <fieldset class="panel" disabled={preferenceBusy} aria-label="历史设置">
            <label class="row">
              <b>保存范围</b><select value={d.history} onchange={(e) => choosePreference(e.currentTarget, 'history')}>
                <option value="manual">仅手动翻译</option>
                <option value="all">所有翻译</option>
                <option value="none">不保存</option>
              </select>
            </label>
            {#if d.history !== 'none'}
              <label class="row">
                <b>最多保留</b><select value={d.keep} onchange={(e) => choosePreference(e.currentTarget, 'keep')}>
                  {#each [20, 50, 100] as n}<option value={n}>最近 {n} 条</option>{/each}
                </select>
              </label>
              <label class="row">
                <b>保留时长</b><select value={d.days} onchange={(e) => choosePreference(e.currentTarget, 'days')}>
                  {#each [7, 30, 90] as n}<option value={n}>{n} 天</option>{/each}
                  <option value={0}>不限</option>
                </select>
              </label>
            {/if}
          </fieldset>
          {@render history()}
        {:else if activeSection === 'apps'}
          {#if selectionReady}
            <fieldset disabled={preferenceBusy}>
              <DashboardApps
                {apps}
                desktop={d}
                triggersOff={!selectionOn && !copyOn}
                store={profileStore}
                refresh={refreshApps}
                loading={appLoading}
                failed={appFailed}
                save={saveDesktop}
                openMode={() => selectSection('general')}
              />
            </fieldset>
          {:else}
            <p class="note" role="status">当前系统不支持按应用识别和设置自动翻译。</p>
          {/if}
        {:else if activeSection === 'privacy'}
          <fieldset class="panel" disabled={preferenceBusy}>
            {@render toggle('仅在本机翻译', d.local_only, toggleLocalOnly)}
            {@render toggle(
              '跳过疑似密码和密钥',
              live.aura_guard_enabled,
              () => void savePreference({ aura_guard_enabled: !live.aura_guard_enabled }),
            )}
            <label class="row">
              <b>自动翻译长度上限</b><select value={d.limit} onchange={(e) => choosePreference(e.currentTarget, 'limit')}>
                {#each [500, 2000, 5000] as n}<option value={n}>{n.toLocaleString()} 字符</option>{/each}
              </select>
            </label>
            {#if selectionReady}
              <div class="row">
                <b>允许自动翻译的应用</b><button class="link" onclick={() => selectSection('apps')}>应用管理 ›</button>
              </div>
            {/if}
          </fieldset>
        {:else if activeSection === 'system'}
          <fieldset disabled={preferenceBusy}>
            <section>
              <h2>外观</h2>
              <div class="panel">
                <div class="row">
                  <b>主题</b>
                  <div class="seg">
                    {#each [['light', '浅色', 'sun'], ['dark', '深色', 'moon'], ['system', '跟随系统', 'monitor']] as [id, name, symbol]}<button
                        class:selected={d.theme === id}
                        aria-pressed={d.theme === id}
                        onclick={() => saveDesktop({ theme: id })}
                      >
                        {@render icon(symbol)}{name}
                      </button>{/each}
                  </div>
                </div>
                <label class="row">
                  <b>字体</b><select value={d.face} onchange={(e) => choosePreference(e.currentTarget, 'face')}>
                    <option value="system">系统默认</option><option value="serif">宋体</option><option
                      value="mono"
                    >
                      等宽字体
                    </option>
                  </select>
                </label>
                {@render toggle('减少动态效果', d.reduced, () => void saveDesktop({ reduced: !d.reduced }))}
              </div>
            </section>
            <section>
              <h2>运行偏好</h2>
              <div class="panel">
                {@render toggle(
                  '开机启动',
                  !!autoStart,
                  () => void autostart(!autoStart),
                  autoBusy || autoStart === null,
                )}
                {#if autoFailed}<div class="row danger" role="alert">
                    开机启动设置不可用<button class="link" onclick={() => autostart()}>重试</button>
                  </div>{/if}
                {@render toggle(
                  '后台翻译通知',
                  live.notifications_enabled,
                  () => void savePreference({ notifications_enabled: !live.notifications_enabled }),
                  false,
                  'notifications-toggle',
                )}
                {@render toggle(
                  '关闭仪表盘时隐藏到托盘',
                  d.hide_on_close,
                  () => void saveDesktop({ hide_on_close: !d.hide_on_close }),
                )}
              </div>
            </section>
          </fieldset>
        {:else}
          <div class="panel about">
            <img src="/aura.svg" alt="" />
            <h2>Aura Translation</h2>
            <p>v{version}</p>
          </div>
          <section>
            <h2>应用信息</h2>
            <div class="panel">
              {#if capabilities.updater}
                <div class="row">
                  <div class="grow">
                    <b>自动检查更新</b>
                    <small>启动时及此后每 24 小时连接 GitHub，确认后才下载安装。</small>
                  </div>
                  <button class="switch" role="switch" aria-label="自动检查更新"
                    aria-checked={d.check_updates} disabled={preferenceBusy || installing}
                    onclick={() => saveDesktop({ check_updates: !d.check_updates })}></button>
                </div>
                <div class="row wrap">
                  <div class="grow" role="status">
                    <b>{update.version ? '新版本 v' + update.version : '版本更新'}</b>
                    {#if updateError}<small class="danger">{updateError}</small>
                    {:else if installing}<small>正在下载和验证，请留意退出提示。</small>
                    {:else if update.phase === 'failed'}<small>无法检查更新，请稍后重试。</small>
                    {:else if update.phase === 'current'}<small>已是最新版本</small>
                    {:else if update.phase === 'available' && hasUnsavedChanges}<small>请先保存服务或方案更改。</small>
                    {/if}
                  </div>
                  {#if update.phase === 'available' && update.version}
                    {@const offered = update.version}
                    <button class="primary" disabled={!canInstall} onclick={() => confirmChange(
                      '安装 Aura v' + offered + '？', '将从 GitHub 下载并验证安装包。安装时 Aura 会退出，请先保存工作。',
                      '确认安装', { install: offered })}>下载并安装</button>
                  {:else}
                    <button class="btn" disabled={requestingUpdate || installing || update.phase === 'checking'}
                      onclick={() => requestUpdate()}>{installing ? '正在更新…' : update.phase === 'checking' ? '正在检查…' : '检查更新'}</button>
                  {/if}
                </div>
              {/if}
              <div class="row">
                <b>{capabilities.updater ? '更新日志' : '版本更新'}</b><a
                  class="btn"
                  href="https://github.com/MapleAllen/Aura-Translation/releases"
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  查看发布版本 ↗
                </a>
              </div>
              <details class="licenses">
                <summary>开源许可 · MIT / Lucide</summary>
                <pre>{license}{'\n'}{lucide}</pre>
              </details>
            </div>
          </section>
        {/if}
      </main>
      {#if preferenceError}
        <p class="settings-footer danger" role="alert">{preferenceError}</p>
      {:else if savingPreference}
        <p class="sr-only" role="status">正在保存设置…</p>
      {/if}
      {#if settingsRefreshFailed || (editingProfile && (settingsConflict || saveStatusLabel || activeSection === 'provider' || validation))}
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
                  <button
                    class="btn"
                    type="button"
                    disabled={settingsMutation}
                    onclick={() => loadCurrentSettings()}
                  >
                    重新加载
                  </button>
                {:else}
                  {#if differentProfile && draftProfileExists}
                    <button
                      class="btn"
                      type="button"
                      data-testid="settings-resume-draft"
                      disabled={settingsMutation}
                      onclick={() => activateProfile(draftBaseline!.active_profile_id)}
                    >
                      切回并继续编辑
                    </button>
                  {:else if !differentProfile}
                    <button
                      class="btn"
                      type="button"
                      disabled={settingsMutation}
                      onclick={keepConflictingChanges}
                    >
                      保留我的更改
                    </button>
                  {/if}
                  <button
                    class="btn"
                    type="button"
                    data-testid="settings-load-current"
                    disabled={settingsMutation}
                    onclick={() => loadCurrentSettings(true)}
                  >
                    放弃更改并加载当前方案
                  </button>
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
            >
              {validation ||
                (blockedForSave ? '请先选择本机服务' : !approved ? '请先初始化 MCP 服务' : saveStatusLabel)}
            </p>
          {/if}
          <button
            class="btn primary"
            aria-label="保存设置"
            type="button"
            disabled={!configLoaded ||
              changingProvider ||
              settingsMutation ||
              settingsConflict ||
              blockedForSave ||
              !approved ||
              !!validation}
            onclick={saveConfig}
          >
            {saving ? '正在保存…' : activeSection === 'provider' ? '应用到当前方案' : '保存设置'}
          </button>
        </footer>{/if}
    </div>
  </div>
{/if}
