<script lang="ts">
  import { guestTrialEnabled } from './buildFeatures';
  import { systemMessage, tr } from './i18n.svelte';
  import { listen, type EventCallback } from '@tauri-apps/api/event';
  import { applyAppearance } from './theme';

  // Request IDs are local to each window, so request events must be scoped too.
  function listenEditor<T>(name: string, callback: EventCallback<T>) {
    return listen<T>(name, callback, { target: {kind: 'WebviewWindow', label: 'translation'} });
  }
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { onMount, tick } from 'svelte';
  import type { AppConfig, AutomaticTranslation } from './appConfig';
  import { cloneAppConfig, createDefaultAppConfig } from './appConfig';
  import type { SystemCapabilities } from './capabilities';
  import { translateText, type WindowTranslationConfig } from './windowTranslation';
  import NotificationCenter from './NotificationCenter.svelte';
  import TranslationPopup from './TranslationPopup.svelte';
  import HistoryReplayDialog from './HistoryReplayDialog.svelte';
  import {
    matchesDestination, replayBlocked, replayHistory, stdioBinding, stdioLaunch,
    type ReplayDestination, type TranslationHistoryEntry, type TranslationUsage,
  } from './translationHistory';
  import type { TranslationProfilesStore } from './translationProfiles';
  import {
    createAuraGuardNotification,
    createDaemonErrorNotification,
    formatTranslationError,
    type AppNotification,
    type AuraGuardBlockedPayload,
    type DaemonErrorPayload,
  } from './notifications';
  import { RESIZE_HANDLES, type ResizeDirection } from './windowBehavior';
  import { persistCurrentWindowPlacement } from './windowPlacement';

  let appState: 'idle' | 'loading' | 'streaming' | 'result' | 'error' = $state('idle');
  let translatedText = $state('');
  let translatedTargetLang = $state<string>();
  let pendingStreamText = '';
  let streamFrame: number | null = null;
  let requestError = $state<{
    message: string;
    configureProvider: boolean;
    unconfirmedProfile?: string;
  } | null>(null);
  let notifications = $state<AppNotification[]>([]);
  let currentRequestId = $state(0);
  const currentNotifications = $derived(notifications.filter(
    item => item.requestId === undefined || item.requestId === currentRequestId,
  ));
  let requestIsAutomatic = $state(false);
  let automaticToken: number | undefined;
  let preparingDispatchId: number | undefined;
  let publishedAutomaticClipboardBlocked = false;
  let clipboardBlockRevision = 0;
  let placementSaveTimeoutId: ReturnType<typeof setTimeout> | null = null;
  let visible = $state(false);

  let usesNativePaste = $state(false);
  let guestMode = $state(false);
  let guestAvailable = $state(true);
  let guestMaxCharacters = $state(500);
  // The source pane is always visible. Only deliberate editing blocks passive updates.
  let editing = $state(false);

  let openingNewTranslation = false;
  let confirmedDraft: string | undefined;
  let exitDialog: HTMLDialogElement;
  let exitRequest: number | undefined;
  let config: AppConfig = $state(createDefaultAppConfig());
  $effect(() => applyAppearance(config));
  let languages = $state<Pick<AppConfig, 'source_lang' | 'target_lang'> | null>(null);
  let taskConfig = $state<AppConfig | null>(null);
  const draftConfig = $derived(taskConfig ?? config);
  const pair = $derived(languages ?? draftConfig);
  let profileStore: TranslationProfilesStore | null = $state(null);
  let switchingProfile = $state(false);
  const profileBlocked = $derived(switchingProfile || !!requestError?.unconfirmedProfile);
  let recentEntries: TranslationHistoryEntry[] = $state([]);
  let recentLoading = $state(false);
  let recentError = $state('');
  let replay: HistoryReplayDialog;
  let recentOpen = $state(false);
  let recentRequest = 0;
  let pendingPinChange = Promise.resolve();
  let popupElement = $state<HTMLDivElement | null>(null);
  type GuestTrialStatus = { available: boolean; max_characters: number };
  const guestTrialExample = guestTrialEnabled ? 'Could you send me the updated draft before tomorrow’s meeting?' : '';

  type TranslationChunkPayload = {
    request_id: number;
    content: string;
    target_lang?: string;
  };

  type TranslationDonePayload = {
    request_id: number;
  };

  type TranslationErrorPayload = {
    request_id: number;
    message: string;
    http_status?: number;
  };

  type TranslationRetryPayload = {
    request_id: number;
    attempt: number;
  };

  type TranslationUsagePayload = {
    request_id: number;
    usage: TranslationUsage;
  };

  type TranslationDispatchPayload = {
    text: string;
    dispatch_id: number;
    approved_current?: ReplayDestination;
    original_config?: AppConfig;
    automatic?: boolean;
  };

  let lastRequestConfig = $state<AppConfig | null>(null);
  let retryAttempt = $state<number | null>(null);
  let translationUsage = $state<TranslationUsage | null>(null);
  let draftSourceText = $state('');
  let translatedTextTriggerText = $state('');
  let previousTranslation = $state<{
    source: string;
    text: string;
    targetLang?: string;
    usage: TranslationUsage | null;
    config: AppConfig | null;
  } | null>(null);
  const previousTranslatedText = $derived.by(() =>
    appState === 'loading' || appState === 'error' ? previousTranslation?.text ?? '' : '',
  );
  const previousSourceText = $derived(previousTranslation?.source ?? translatedTextTriggerText);
  const displayedPrevious = $derived(previousTranslatedText ? previousTranslation : null);
  const resultConfig = $derived.by(() => {
    const snapshot = displayedPrevious?.config ?? lastRequestConfig ?? config;
    const target = displayedPrevious ? displayedPrevious.targetLang : translatedTargetLang;
    return target ? { ...snapshot, target_lang: target } : snapshot;
  });
  const changedDirection = $derived(lastRequestConfig !== null && (
    pair.source_lang !== lastRequestConfig.source_lang || pair.target_lang !== lastRequestConfig.target_lang ||
    draftConfig.active_profile_id !== lastRequestConfig.active_profile_id || draftConfig.model !== lastRequestConfig.model
  ));
  const originalRetry = $derived(requestError && !requestError.configureProvider && !requestError.unconfirmedProfile &&
    draftSourceText.trim() === translatedTextTriggerText && !languages ? lastRequestConfig : null);
  const errorMessage = $derived.by(() => {
    if (!requestError) return '';
    if (requestError.unconfirmedProfile) return tr('无法确认选中的翻译方案，请重新选择或检查服务设置。');
    if (!originalRetry || (originalRetry.active_profile_id === draftConfig.active_profile_id &&
        originalRetry.provider === draftConfig.provider && originalRetry.api_base_url === draftConfig.api_base_url)) {
      return systemMessage(requestError.message);
    }
    const name = profileStore?.profiles.find(p => p.id === originalRetry.active_profile_id)?.name ?? tr('原方案');
    const address = originalRetry.api_base_url;
    let origin = tr('地址无效');
    if (address.startsWith('stdio:')) origin = tr('MCP 外部程序');
    else if (URL.canParse(address)) origin = new URL(address).origin;
    return tr('重试将使用「{0}」 · {1}。{2}', name, origin, systemMessage(requestError.message));
  });
  const hasDraftChanges = $derived(draftSourceText.trim() !== previousSourceText.trim());
  const hasUnsubmittedDraft = $derived(hasDraftChanges && (!guestMode || draftSourceText !== guestTrialExample));
  const automaticClipboardBlocked = $derived.by(() =>
    (visible && editing) ||
    hasUnsubmittedDraft ||
    (!requestIsAutomatic && (appState === 'loading' || appState === 'streaming')),
  );
  const canStartNew = $derived.by(() =>
    !guestMode && appState !== 'loading' && appState !== 'streaming' && Boolean(draftSourceText || translatedText),
  );

  function pushNotification(notification: AppNotification) {
    notifications = [notification, ...notifications.filter((item) => item.scope !== notification.scope)]
      .slice(0, 3);
  }

  function dismissNotification(id: string) {
    notifications = notifications.filter((item) => item.id !== id);
  }

  async function loadConfig({ notifyOnFailure = true, requestId }: {
    notifyOnFailure?: boolean;
    requestId?: number;
  } = {}) {
    const priorConfig = config;
    try {
      const loaded = await invoke<AppConfig>('get_config');
      if (requestId !== undefined && !isCurrentRequest(requestId)) return null;
      // A newer config-updated event may arrive while this particular request reads its snapshot.
      if (config === priorConfig) config = cloneAppConfig(loaded);
      return loaded;
    } catch {
      // An update already supplied the window settings. Keep request reads
      // separate so a failed translation lookup still stops that request.
      if (requestId === undefined && config !== priorConfig) return config;
      if (notifyOnFailure) {
        pushNotification(createDaemonErrorNotification({
          code: 'config-load-failed',
          message: tr('无法从桌面后端加载本地 Aura 配置。'),
          recoverable: true,
        }));
      }
      return null;
    }
  }

  async function loadProfileStore() {
    try {
      profileStore = await invoke<TranslationProfilesStore>('get_translation_profiles');
    } catch (e) {
      console.error('Failed to load translation profiles:', e);
      pushNotification(
        createDaemonErrorNotification({
          code: 'profiles-load-failed',
          message: tr('无法加载翻译配置方案。'),
          recoverable: true,
        }),
      );
    }
  }

  $effect(() => {
    if (recentOpen) void loadRecentHistory();
    return () => {
      recentRequest++;
      recentEntries = [];
    };
  });

  async function loadRecentHistory() {
    const request = ++recentRequest;
    recentEntries = [];
    recentLoading = true;
    recentError = '';
    try {
      const entries = await invoke<TranslationHistoryEntry[]>('get_translation_history');
      if (request === recentRequest) recentEntries = entries.slice(0, 5);
    } catch {
      if (request === recentRequest) recentError = tr('无法加载近期翻译记录。');
    } finally {
      if (request === recentRequest) recentLoading = false;
    }
  }

  function acceptProfile(selected: AppConfig) {
    if (requestError) {
      requestError.unconfirmedProfile = undefined;
      lastRequestConfig = null;
      taskConfig = cloneAppConfig(selected);
    } else {
      taskConfig = null;
    }
    languages = null;
  }

  async function activateProfile(profileId: string) {
    if (guestMode || switchingProfile || !profileId || profileId === draftConfig.active_profile_id) return;

    if (appState === 'loading' || appState === 'streaming') return;
    switchingProfile = true;
    const requestId = currentRequestId;
    const beforeSwitch = config;
    try {
      profileStore = await invoke<TranslationProfilesStore>('activate_translation_profile', { profileId });
      if (!isCurrentRequest(requestId)) return;
      const selected = await loadConfig({ requestId, notifyOnFailure: false }) ??
        (config !== beforeSwitch ? config : null);
      if (!isCurrentRequest(requestId)) return;
      if (selected?.active_profile_id !== profileId) {
        if (requestError) {
          requestError.unconfirmedProfile = profileId;
          return;
        }
        throw new Error(tr('无法确认选中的翻译方案。'));
      }
      acceptProfile(selected);
    } catch (e) {
      console.error('Failed to activate translation profile:', e);
      pushNotification(
        createDaemonErrorNotification({
          code: 'profile-activate-failed',
          message: tr('无法切换翻译配置方案，请在设置中重试。'),
          recoverable: true,
        }),
      );
    } finally {
      switchingProfile = false;
    }
  }

  async function copyRecentResult(entryId: string) {
    if (!recentEntries.some((e) => e.id === entryId)) return;
    try {
      await invoke('copy_translation_history_entry', { entryId });
    } catch {
      pushNotification(
        createDaemonErrorNotification({
          code: 'clipboard-copy-failed',
          message: tr('无法将译文复制到剪贴板。'),
          recoverable: true,
        }),
      );
    }
  }

  async function retryRecentEntry(entryId: string) {
    try {
      await replayHistory(entryId, true, config);
      recentOpen = false;
    } catch {
      pushNotification(
        createDaemonErrorNotification({
          code: 'history-retry-failed',
          message: tr('无法按原方案重译，请检查方案、启动参数和隐私设置。'),
          recoverable: true,
        }),
      );
    }
  }

  function isCurrentRequest(requestId: number) {
    return requestId === currentRequestId;
  }

  function clearPendingStreamText() {
    pendingStreamText = '';
    if (streamFrame === null) return;
    cancelAnimationFrame(streamFrame);
    streamFrame = null;
  }

  function flushPendingStreamText() {
    translatedText += pendingStreamText;
    clearPendingStreamText();
  }

  function showTranslationFailure(rawMessage: unknown, httpStatus?: number) {
    clearPendingStreamText();
    retryAttempt = null;
    translatedText = '';
    translationUsage = null;
    appState = 'error';
    requestError = {
      message: formatTranslationError(rawMessage),
      configureProvider: (httpStatus !== undefined && [400, 401, 403, 404, 422].includes(httpStatus)) ||
        /^(No API key configured|Invalid API key header:|API Key 请求头无效：)/.test(String(rawMessage)),
    };
  }

  function guestError(error: unknown) {
    const code = typeof error === 'object' && error !== null && 'code' in error ? error.code : null;
    switch (code) {
      case 'too_long': return tr('试译最多支持 {0} 个字符，请缩短原文。', guestMaxCharacters);
      case 'invalid_input': return tr('请输入一段有效的原文。');
      case 'rate_limited': return tr('试译过于频繁，请稍后重试。');
      case 'budget_exhausted': return tr('今日试译额度已用完。你也可以使用自己的翻译服务。');
      case 'unavailable': return tr('试译服务暂不可用。你也可以使用自己的翻译服务。');
      case 'busy': return tr('试译服务繁忙，请稍后重试。');
      case 'timeout': return tr('试译超时，原文已保留。请重试。');
      case 'network': return tr('无法连接试译服务，请检查网络后重试。');
      default: return tr('试译暂未成功，原文已保留。请重试。');
    }
  }

  function rememberPreviousTranslation() {
    if (appState === 'result' && translatedText) {
      previousTranslation = {
        source: translatedTextTriggerText,
        text: translatedText,
        targetLang: translatedTargetLang,
        usage: translationUsage,
        config: lastRequestConfig,
      };
    }
  }

  function showCompletedTranslation() {
    previousTranslation = null;
    editing = false;
    appState = 'result';
  }

  function restoreInterruptedDraft() {
    translatedTargetLang = previousTranslation?.targetLang;
    if (previousTranslation) {
      translatedTextTriggerText = previousTranslation.source;
      translatedText = previousTranslation.text;
      translationUsage = previousTranslation.usage;
      lastRequestConfig = previousTranslation.config;
      previousTranslation = null;
    } else {
      translatedTextTriggerText = '';
      translatedText = '';
      translationUsage = null;
      lastRequestConfig = null;
    }
    retryAttempt = null;
    editing = true;
    appState = translatedText ? 'result' : 'idle';
  }

  async function submitGuestTrial() {
    const text = draftSourceText.trim();
    if (!guestAvailable || appState === 'loading' || !text || Array.from(text).length > guestMaxCharacters) return;

    rememberPreviousTranslation();
    const requestId = ++currentRequestId;
    requestIsAutomatic = false;
    translatedText = '';
    requestError = null;
    appState = 'loading';
    try {
      const result = await invoke<{ translated_text: string }>('guest_trial_translate', {
        text,
        sourceLang: 'auto',
        targetLang: 'Chinese',
      });
      if (!isCurrentRequest(requestId)) return;
      translatedTextTriggerText = text;
      translatedText = result.translated_text;
      showCompletedTranslation();
    } catch (error) {
      if (!isCurrentRequest(requestId)) return;
      requestError = { message: guestError(error), configureProvider: false };
      editing = true;
      appState = 'error';
    }
  }

  async function openEditor() {
    editing = true;
    await tick();
    popupElement?.querySelector('textarea')?.focus();
  }

  function allowReplace() {
    if (!hasUnsubmittedDraft) return true;
    return window.confirm(tr('放弃未提交的草稿？'));
  }

  async function openFreshEditor(asGuest = false, confirmed = false) {
    if (!confirmed && !allowReplace()) return;
    languages = null;
    taskConfig = null;
    void cancelCurrentTranslation();
    currentRequestId += 1;
    guestMode = guestTrialEnabled && asGuest;

    translatedTextTriggerText = '';
    draftSourceText = guestTrialEnabled && asGuest ? guestTrialExample : '';
    translatedText = '';
    translatedTargetLang = undefined;
    previousTranslation = null;
    translationUsage = null;
    retryAttempt = null;
    requestError = null;
    lastRequestConfig = null;
    appState = 'idle';

    showWindow();
    await openEditor();
  }

  async function startNewTranslation() {
    if (!visible || !canStartNew || openingNewTranslation || !allowReplace()) return;
    confirmedDraft = draftSourceText;
    openingNewTranslation = true;
    try {
      await invoke('start_new_translation');
    } catch {
      confirmedDraft = undefined;
      pushNotification(createDaemonErrorNotification({
        code: 'new-translation-failed',
        message: tr('无法打开新的翻译编辑区。请重试，或检查翻译服务设置。'),
        recoverable: true,
      }));
    } finally {
      openingNewTranslation = false;
    }
  }

  function changeLanguages(source_lang: string, target_lang: string, swap = false) {
    languages = { source_lang, target_lang };
    editing = true;
    if (swap && translatedText && appState === 'result') {
      const source = draftSourceText;
      draftSourceText = translatedText;
      translatedText = source;
      translatedTargetLang = target_lang;
      translatedTextTriggerText = '';
      lastRequestConfig = { ...draftConfig, source_lang, target_lang };
      translationUsage = null;
    }
  }

  async function openSettings() {
    if (!guestMode) {
      editing = true;
      if (!requestIsAutomatic) taskConfig = null;
    }
    try {
      await invoke('open_translation_settings', guestMode ? undefined : { resumeDraft: true });
    } catch {
      pushNotification(createDaemonErrorNotification({
        code: 'settings-open-failed',
        message: tr('暂时无法打开翻译服务设置。'),
        recoverable: true,
      }));
    }
  }

  /**
   * Releases a backend request reservation for a dispatch this window decided not to perform.
   *
   * A successful emit only proves the event reached the webview; the request is not real until
   * `translate_text` runs. A failure before that point must hand the reservation back, or the next
   * press for this text collapses instead of translating.
   */
  async function releaseReservation(dispatchId: number) {
    try {
      await invoke('release_request_reservation', { dispatchId });
    } catch (e) {
      console.error('Failed to release the request reservation:', e);
    }
  }

  async function cancelCurrentTranslation() {
    clearPendingStreamText();
    if (preparingDispatchId !== undefined) {
      const dispatchId = preparingDispatchId;
      preparingDispatchId = undefined;
      await releaseReservation(dispatchId);
      return;
    }
    if (!guestMode && (appState === 'loading' || appState === 'streaming')) {
      try {
        await invoke('cancel_translate', { requestId: currentRequestId });
      } catch (e) {
        console.error('Failed to cancel translation:', e);
      }
    }
  }

  function showPendingTranslation(text: string, automatic = false) {
    requestIsAutomatic = automatic;
    translatedTextTriggerText = text;
    translatedText = '';
    translatedTargetLang = undefined;
    translationUsage = null;
    requestError = null;
    retryAttempt = null;
    appState = 'loading';
  }

  async function startTranslation(
    requestConfig: AppConfig,
    requestText: string,
    requestId: number,
    dispatchId?: number,
    automaticToken?: number,
  ) {
    lastRequestConfig = cloneAppConfig(requestConfig);
    if (['deepseek', 'openrouter'].includes(requestConfig.provider) && !requestConfig.credential_ref && !requestConfig.api_key) {
      if (dispatchId !== undefined) void releaseReservation(dispatchId);
      showTranslationFailure('No API key configured.');
      return;
    }

    try {
      await translateText(requestConfig, requestText, requestId, {
        dispatchId,
        ...(requestIsAutomatic ? { automatic: true, automaticToken } : {}),
      });
    } catch (e) {
      if (dispatchId !== undefined) void releaseReservation(dispatchId);
      if (isCurrentRequest(requestId) && (appState === 'loading' || appState === 'streaming')) {
        showTranslationFailure(e);
      }
    }
  }

  function handleCancel() {
    void cancelCurrentTranslation();
    currentRequestId += 1;
    restoreInterruptedDraft();
    void openEditor();
  }

  async function submitTranslation(intent: 'draft' | 'retry') {
    const text = draftSourceText.trim();
    if (!text) return;
    if (guestTrialEnabled && guestMode) {
      await submitGuestTrial();
      return;
    }
    if (appState === 'loading' || appState === 'streaming' || profileBlocked) return;

    rememberPreviousTranslation();
    const retryConfig = intent === 'retry' ? originalRetry : null;
    const refreshTask = requestIsAutomatic && taskConfig !== null && appState === 'error' && !retryConfig;
    void cancelCurrentTranslation();
    const requestId = ++currentRequestId;
    lastRequestConfig = retryConfig;
    showPendingTranslation(text);
    showWindow();
    if (editing) popupElement?.querySelector('textarea')?.focus({ preventScroll: true });

    const snapshot = retryConfig ?? (refreshTask ? null : taskConfig);
    const requestConfig = snapshot ?? await loadConfig({ notifyOnFailure: false, requestId });
    if (!isCurrentRequest(requestId)) return;
    if (!requestConfig) {
      editing = true;
      showTranslationFailure(tr('无法加载本次翻译的配置。'));
      return;
    }
    const submitted = refreshTask ? refreshAutomaticTask(requestConfig) : requestConfig;
    await startTranslation({ ...submitted, ...languages }, text, requestId);
  }

  function resetDraftSource() {
    draftSourceText = previousSourceText;
    popupElement?.querySelector('textarea')?.focus({ preventScroll: true });
  }

  async function pasteDraftSource() {
    const input = popupElement?.querySelector('textarea');
    if (!input || input.readOnly) return;

    try {
      const text = await invoke<string | null>('read_translation_clipboard');
      if (!input.isConnected || input.readOnly) return;
      if (!text) {
        throw new Error(tr('剪贴板里没有可粘贴的文字。'));
      }
      input.setRangeText(text, input.selectionStart, input.selectionEnd, 'end');
      draftSourceText = input.value;
      input.focus();
    } catch (error) {
      pushNotification(
        createDaemonErrorNotification({
          code: 'clipboard-paste-failed',
          message: error instanceof Error ? error.message : String(error),
          recoverable: true,
        }),
      );
    }
  }

  function handlePinnedChange(nextPinned: boolean) {
    // Escape may arrive while a pin request is still saving. Apply the two intents in order.
    pendingPinChange = pendingPinChange.then(async () => {
      if (config.window_pinned === nextPinned) return;
      const previousConfig = config;
      try {
        await invoke('set_window_pinned', { pinned: nextPinned });
        if (config === previousConfig) config.window_pinned = nextPinned;
      } catch (e) {
        console.error('Failed to save window pin state:', e);
        pushNotification(
          createDaemonErrorNotification({
            code: 'window-pin-save-failed',
            message: tr('无法更新窗口行为，请在设置中重试。'),
            recoverable: true,
          }),
        );
        return;
      }

      if (nextPinned) {
        void persistCurrentWindowPlacement('pinned_translation').catch((error) => {
          console.error('Failed to persist pinned translation placement:', error);
        });
      }
    });
    return pendingPinChange;
  }

  async function copyResult() {
    const text = appState === 'result' ? translatedText : previousTranslatedText;
    if (!text) return false;
    try {
      await invoke('copy_result_to_clipboard', { text });
      return true;
    } catch (e) {
      console.error('Failed to copy:', e);
      pushNotification(
        createDaemonErrorNotification({
          code: 'clipboard-copy-failed',
          message: tr('无法将译文复制到剪贴板。'),
          recoverable: true,
        }),
      );
      return false;
    }
  }

  function showWindow() {
    visible = true;
  }

  async function respondToExit(requestId: number, decision: 'prompt' | 'cancel' | 'exit') {
    try {
      await invoke('respond_to_exit', { requestId, decision });
    } catch {
      pushNotification(createDaemonErrorNotification({
        code: 'exit-failed',
        message: tr('无法确认退出，请重试。草稿仍保留在窗口中。'),
        recoverable: true,
      }));
    }
  }

  function requestExit(requestId: number) {
    if (!hasUnsubmittedDraft) {
      return respondToExit(requestId, 'exit');
    }
    exitRequest = requestId;
    showWindow();
    if (!exitDialog.open) exitDialog.showModal();
    return respondToExit(requestId, 'prompt');
  }

  function finishExit(decision: 'cancel' | 'exit') {
    if (exitRequest === undefined) return;
    const requestId = exitRequest;
    exitRequest = undefined;
    exitDialog.close();
    if (decision === 'cancel') void openEditor();
    return respondToExit(requestId, decision);
  }

  async function dismiss() {
    if (exitDialog.open) return finishExit('cancel');
    if (!guestMode) {
      void cancelCurrentTranslation();
      currentRequestId += 1;
      if (appState === 'streaming' || appState === 'loading') {
        restoreInterruptedDraft();
      }
    }
    await hideWindow();
  }

  async function hideWindow() {
    visible = false;
    try {
      await invoke('dismiss_translation_window');
    } catch (e) {
      console.error('Failed to hide translation window:', e);
    }
  }

  async function handleEscape() {
    if (exitDialog.open) return finishExit('cancel');
    await handlePinnedChange(false);
    await hideWindow();
  }

  async function startResize(direction: ResizeDirection) {
    try {
      await getCurrentWindow().startResizeDragging(direction);
    } catch (e) {
      console.error('Failed to start resize drag:', e);
    }
  }

  function schedulePlacementSave() {
    if (!visible) return;
    if (placementSaveTimeoutId !== null) {
      clearTimeout(placementSaveTimeoutId);
    }
    placementSaveTimeoutId = setTimeout(() => {
      void persistCurrentWindowPlacement('pinned_translation').catch((e) => {
        console.error('Failed to persist translation placement:', e);
      });
    }, 180);
  }

  $effect(() => {
    const blocked = automaticClipboardBlocked;
    if (blocked === publishedAutomaticClipboardBlocked) return;
    publishedAutomaticClipboardBlocked = blocked;
    const revision = ++clipboardBlockRevision;
    void invoke('set_automatic_clipboard_blocked', { blocked, revision }).catch((error) => {
      console.error('Failed to update automatic clipboard protection:', error);
    });
  });

  function showDispatchedTranslation(text: string, automatic?: boolean) {
    guestMode = false;
    editing = false;
    taskConfig = null;
    languages = null;
    previousTranslation = null;
    draftSourceText = text;
    showPendingTranslation(text, automatic);
    showWindow();
  }

  let checkingReplayId: number | undefined;

  async function handleTranslationDispatch(payload: TranslationDispatchPayload) {
    const dispatchId = payload.dispatch_id;
    const text = payload.text.trim();
    const automatic = payload.automatic === true;
    if (!text || (payload.original_config && !payload.approved_current) ||
        (automatic ? automaticClipboardBlocked : !allowReplace())) {
      void releaseReservation(dispatchId);
      return;
    }

    let verifiedConfig: WindowTranslationConfig | undefined;
    const approval = payload.approved_current;
    if (approval) {
      const draft = draftSourceText;
      const previous = currentRequestId;
      checkingReplayId = dispatchId;
      const loaded = await loadConfig({ notifyOnFailure: false, requestId: previous });
      const launch = loaded && stdioLaunch(loaded);
      const binding = launch ? await stdioBinding(launch).catch(() => null) : undefined;
      const original = payload.original_config && stdioLaunch(payload.original_config);
      const targetBinding = original ? await stdioBinding(original).catch(() => null)
        : payload.original_config ? undefined : approval.stdio_binding;
      if (checkingReplayId !== dispatchId || !isCurrentRequest(previous)) {
        void releaseReservation(dispatchId);
        return;
      }
      checkingReplayId = undefined;
      const target = payload.original_config ?? loaded;
      if (!loaded || !target || draftSourceText !== draft || !matchesDestination(approval, loaded) ||
          !matchesDestination(approval, config) || launch !== stdioLaunch(config) ||
          binding !== approval.stdio_binding || targetBinding === null || replayBlocked(config, target)) {
        void releaseReservation(dispatchId);
        showWindow();
        pushNotification(createDaemonErrorNotification({
          code: 'history-replay-blocked',
          message: tr('重译已停止，请从历史记录中重新确认发送目的地。'),
          recoverable: true,
        }));
        return;
      }
      verifiedConfig = targetBinding ? { ...target, historyStdioBinding: targetBinding } : target;
    }

    void cancelCurrentTranslation();
    preparingDispatchId = dispatchId;
    const requestId = ++currentRequestId;
    lastRequestConfig = null;
    showDispatchedTranslation(text, automatic);

    const loadedConfig = verifiedConfig ?? await loadConfig({ notifyOnFailure: false, requestId });
    // The cancellation or newer trigger already released this reservation.
    if (preparingDispatchId !== dispatchId) return;
    preparingDispatchId = undefined;
    if (!loadedConfig || !isCurrentRequest(requestId)) {
      void releaseReservation(dispatchId);
      if (isCurrentRequest(requestId)) {
        editing = true;
        showTranslationFailure(tr('无法加载本次翻译的配置。'));
      }
      return;
    }
    if (payload.original_config || verifiedConfig?.historyStdioBinding) taskConfig = cloneAppConfig(loadedConfig);
    await startTranslation(loadedConfig, text, requestId, dispatchId);
  }

  function handleTranslationChunk(payload: TranslationChunkPayload) {
    const requestId = payload.request_id;
    if (!isCurrentRequest(requestId) || (appState !== 'loading' && appState !== 'streaming')) return;

    if (payload.target_lang) translatedTargetLang = payload.target_lang;
    pendingStreamText += payload.content;
    if (appState === 'loading') {
      if (!payload.content.trim()) return;
      flushPendingStreamText();
      appState = 'streaming';
      retryAttempt = null;
    } else if (streamFrame === null) {
      streamFrame = requestAnimationFrame(() => {
        streamFrame = null;
        if (isCurrentRequest(requestId) && appState === 'streaming') flushPendingStreamText();
      });
    }
  }

  function handleTranslationDone(payload: TranslationDonePayload) {
    if (!isCurrentRequest(payload.request_id)) return;

    retryAttempt = null;
    if (appState === 'loading' || appState === 'streaming') {
      flushPendingStreamText();
      if (translatedText.trim()) showCompletedTranslation();
      else showTranslationFailure(tr('翻译服务未返回译文。请重试。'));
    }
  }

  function handleTranslationError(payload: TranslationErrorPayload) {
    if (!isCurrentRequest(payload.request_id) || (appState !== 'loading' && appState !== 'streaming')) return;
    showTranslationFailure(payload.message, payload.http_status);
  }

  function refreshAutomaticTask(saved: AppConfig) {
    if (taskConfig && taskConfig.active_profile_id === saved.active_profile_id &&
        taskConfig.provider === saved.provider && taskConfig.api_base_url === saved.api_base_url) {
      taskConfig = cloneAppConfig(saved);
    }
    return taskConfig ?? saved;
  }

  function automatic(payload: AutomaticTranslation) {
    if (payload.icon || automaticClipboardBlocked || !payload.text.trim()) return;
    void cancelCurrentTranslation();
    const requestId = ++currentRequestId;
    automaticToken = payload.token;
    showDispatchedTranslation(payload.text, true);
    taskConfig = cloneAppConfig(payload.config);
    void startTranslation(payload.config, payload.text, requestId, undefined, payload.token);
  }

  function invalidateAutomatic(token: number) {
    if (token !== automaticToken) return;
    if (!requestIsAutomatic || (appState !== 'loading' && appState !== 'streaming')) return;
    void cancelCurrentTranslation();
    currentRequestId++;
    translatedText = '';
    retryAttempt = null;
    appState = 'idle';
  }

  onMount(() => {
    void loadProfileStore();
    void invoke<SystemCapabilities>('get_system_capabilities').then((capabilities) => {
      usesNativePaste = Boolean(
        capabilities?.manual_translation_in_settings && capabilities.global_shortcut === 'unsupported',
      );
    }).catch(() => {});

    const appWindow = getCurrentWindow();
    const unlisteners: Array<() => void> = [];
    let disposed = false;
    function removeListeners() {
      for (const unlisten of unlisteners.splice(0)) unlisten();
    }

    const register = async () => {
      // Subscribe before reading the initial snapshot so saves during startup
      // cannot fall between get_config and the first update listener.
      unlisteners.push(
        await listenEditor<AppConfig>('config-updated', (event) => {
          if (disposed) return;
          config = cloneAppConfig(event.payload);
          if (requestError?.unconfirmedProfile === config.active_profile_id) acceptProfile(config);
          else if (requestIsAutomatic && appState === 'error') refreshAutomaticTask(config);
          void loadProfileStore();
        }),
      );
      if (disposed) return;
      const initialConfig = loadConfig();

      unlisteners.push(
        await listenEditor('translation-history-changed', () => {
          if (!disposed && recentOpen) void loadRecentHistory();
        }),
      );

      unlisteners.push(
        await listenEditor<TranslationDispatchPayload>('trigger-translate', ({ payload }) =>
          handleTranslationDispatch(payload),
        ),
      );

      unlisteners.push(
        await listenEditor('show-existing-translation', async () => {
          if (guestMode) await openFreshEditor();
          else {
            showWindow();
            await openEditor();
          }
        }),
      );

      if (guestTrialEnabled) unlisteners.push(
        await listenEditor<GuestTrialStatus | undefined>('show-guest-trial', async (event) => {
          if (event.payload) {
            guestAvailable = event.payload.available;
            guestMaxCharacters = event.payload.max_characters;
          }
          if (!guestMode) {
            await openFreshEditor(true);
          } else {
            showWindow();
            if (editing) await openEditor();
          }
        }),
      );

      unlisteners.push(
        await listenEditor<{ preserve_position?: boolean } | undefined>('show-empty-translation', ({ payload }) => {
          const confirmed = payload?.preserve_position && confirmedDraft === draftSourceText;
          confirmedDraft = undefined;
          return openFreshEditor(false, confirmed);
        }),
        await listenEditor<AutomaticTranslation>('automatic-translation', ({ payload }) => automatic(payload)),
        await listenEditor<number>('automatic-invalidated', ({ payload }) => invalidateAutomatic(payload)),
      );

      unlisteners.push(
        await listenEditor<TranslationChunkPayload>('translation-chunk', ({ payload }) =>
          handleTranslationChunk(payload),
        ),
      );

      unlisteners.push(
        await listenEditor<TranslationDonePayload>('translation-done', ({ payload }) =>
          handleTranslationDone(payload),
        ),
      );

      unlisteners.push(
        await listenEditor<TranslationErrorPayload>('translation-error', ({ payload }) =>
          handleTranslationError(payload),
        ),
      );

      unlisteners.push(
        await listenEditor<TranslationRetryPayload>('translation-retry', (event) => {
          if (!isCurrentRequest(event.payload.request_id)) return;
          retryAttempt = event.payload.attempt;
        }),
      );

      unlisteners.push(
        await listenEditor<TranslationUsagePayload>('translation-usage', (event) => {
          if (!isCurrentRequest(event.payload.request_id)) return;
          translationUsage = event.payload.usage;
        }),
      );

      unlisteners.push(
        await listenEditor<number>('translation-exit-requested', ({ payload }) => requestExit(payload)),
        await listenEditor('translation-soft-collapsed', () => {
          visible = false;
        }),
      );

      unlisteners.push(
        await listen('selection-readable', () => {
          notifications = notifications.filter(item => !item.transientSelection);
        }),
        await listenEditor<DaemonErrorPayload>('daemon-error', (event) => {
          if (event.payload.code === 'history-write-failed' && event.payload.request_id !== currentRequestId) return;
          if (event.payload.code === 'selection-unavailable' &&
              currentNotifications.some(item => item.scope === 'global' && !item.transientSelection)) return;
          pushNotification(createDaemonErrorNotification(event.payload));
        }),
      );

      unlisteners.push(
        await listen<AuraGuardBlockedPayload>('aura-guard-blocked', (event) => {
          pushNotification(createAuraGuardNotification(event.payload.reason));
        }),
      );

      unlisteners.push(
        await appWindow.onMoved(schedulePlacementSave),
        await appWindow.onResized(schedulePlacementSave),
      );

      unlisteners.push(
        await appWindow.onCloseRequested((event) => {
          event.preventDefault();
          return dismiss();
        }),
      );
      if (disposed) return;
      await initialConfig;
      await tick();
    };

    // Registration must complete before the backend is told the UI is ready. Reporting readiness
    // while listeners were still being attached let a trigger be emitted into a window with no
    // listener yet, which also left that request's reservation pending.
    void register()
      .then(() => {
        if (!disposed) return invoke('mark_ui_ready');
      })
      .catch(() => {
        if (!disposed) console.error('Failed to prepare translation window');
      })
      .finally(() => {
        // A registration may have completed after the synchronous cleanup.
        if (disposed) removeListeners();
      });

    return () => {
      disposed = true;
      clearPendingStreamText();
      if (placementSaveTimeoutId !== null) clearTimeout(placementSaveTimeoutId);
      removeListeners();
    };
  });
</script>

<div class="relative h-screen w-screen overflow-hidden">
  <div class="pointer-events-none absolute inset-0 z-[80]">
    {#each RESIZE_HANDLES as handle}
      <button
        class={`pointer-events-auto absolute ${handle.className}`}
        style={`cursor: ${handle.cursor};`}
        onmousedown={(event) => {
          event.preventDefault();
          void startResize(handle.direction);
        }}
        aria-hidden="true"
        tabindex="-1"
        type="button"
      ></button>
    {/each}
  </div>

  <div class="aura-window-shell">
    <HistoryReplayDialog bind:this={replay} current={config} entries={recentEntries} onretry={retryRecentEntry} />
    <NotificationCenter notifications={currentNotifications} ondismiss={dismissNotification} />

    <div bind:this={popupElement} class="h-full w-full">
      <TranslationPopup
        viewState={appState}
        sourceText={translatedTextTriggerText}
        draftSourceText={draftSourceText}
        sourceLang={guestMode ? 'auto' : pair.source_lang}
        targetLang={guestMode ? 'Chinese' : pair.target_lang}
        onlanguages={changeLanguages}
        {changedDirection}
        {resultConfig}
        modelLabel={draftConfig.model}
        {retryAttempt}
        {translatedText}
        {previousTranslatedText}
        {errorMessage}
        {hasDraftChanges}
        usage={displayedPrevious ? displayedPrevious.usage : translationUsage}
        windowPinned={config.window_pinned}
        profiles={profileStore?.profiles ?? []}
        activeProfileId={draftConfig.active_profile_id}
        onprofilechange={activateProfile}
        recentEntries={recentEntries}
        recentConfig={config}
        recentLoading={recentLoading}
        recentError={recentError}
        bind:recent={recentOpen}
        oncopyrecent={copyRecentResult}
        onretryrecent={(id) => replay.request(id, true)}
        guest={guestMode}
        maxCharacters={guestMaxCharacters}
        {switchingProfile}
        canSubmit={guestMode ? guestAvailable : !profileBlocked}
        onpastesource={usesNativePaste ? pasteDraftSource : undefined}
        ondraftsourcechange={(value) => {
          editing = true;
          draftSourceText = value;
        }}
        ontranslatedraft={() => submitTranslation('draft')}
        onresetdraft={resetDraftSource}
        onstartnew={canStartNew ? startNewTranslation : undefined}
        onopensettings={guestMode || requestError?.configureProvider || requestError?.unconfirmedProfile ? openSettings : undefined}
        onTogglePinned={handlePinnedChange}
        onretry={() => submitTranslation('retry')}
        oncancel={handleCancel}
        ondismiss={dismiss}
        onescape={handleEscape}
        oncopy={copyResult}
      />
    </div>
  </div>
</div>

<dialog
  bind:this={exitDialog}
  class="m-auto max-w-[92vw] rounded-xl border border-aura-border bg-aura-glass p-5 text-aura-text shadow-lg backdrop:bg-black/35"
  aria-labelledby="exit-title"
  oncancel={(event) => { event.preventDefault(); void finishExit('cancel'); }}
>
  <h2 id="exit-title" class="font-semibold">{tr('有未提交的原文，确定退出？')}</h2>
  <p class="mt-2 text-sm text-aura-text-dim">{tr('退出后无法恢复这份草稿。')}</p>
  <div class="mt-5 flex flex-wrap justify-end gap-2 text-sm">
    <button class="rounded-lg bg-aura-action px-3 py-2 text-white hover:bg-aura-action-hover" onclick={() => finishExit('cancel')}>{tr('取消退出')}</button>
    <button class="rounded-lg border border-aura-border px-3 py-2 text-aura-error hover:bg-aura-danger-surface" onclick={() => finishExit('exit')}>{tr('放弃草稿并退出')}</button>
  </div>
</dialog>
