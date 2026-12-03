<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { invoke } from '@tauri-apps/api/core';
  import { currentMonitor, getCurrentWindow, LogicalSize } from '@tauri-apps/api/window';
  import { onMount, tick } from 'svelte';
  import type { AppConfig } from './appConfig';
  import { cloneAppConfig, createDefaultAppConfig } from './appConfig';
  import type { SystemCapabilities } from './capabilities';
  import { LANGUAGES, languageTag } from './languages';
  import NotificationCenter from './NotificationCenter.svelte';
  import TranslationPopup from './TranslationPopup.svelte';
  import type { TranslationUsage } from './translationHistory';
  import {
    createAuraGuardNotification,
    createDaemonErrorNotification,
    formatTranslationError,
    type AppNotification,
    type AuraGuardBlockedPayload,
    type DaemonErrorPayload,
  } from './notifications';
  import {
    RESIZE_HANDLES,
    shouldAutoFit,
    shouldDismissOnBlur,
    shouldDismissOnEscape,
    shouldRecordUserResize,
    type ResizeDirection,
  } from './windowBehavior';
  import { persistCurrentWindowPlacement } from './windowPlacement';

  let appState: 'idle' | 'loading' | 'streaming' | 'result' | 'error' = $state('idle');
  let translatedText = $state('');
  let pendingStreamText = '';
  let streamFrame: number | null = null;
  let requestError = $state<{ message: string; configureProvider: boolean } | null>(null);
  const errorMessage = $derived(requestError?.message ?? '');
  let notifications = $state<AppNotification[]>([]);
  let currentRequestId = $state(0);
  let requestIsAutomatic = $state(false);
  let preparingDispatchId: number | undefined;
  let publishedAutomaticClipboardBlocked = false;
  let clipboardBlockRevision = 0;
  let placementSaveTimeoutId: ReturnType<typeof setTimeout> | null = null;
  let autoSizeTimeoutId: ReturnType<typeof setTimeout> | null = null;
  let visible = $state(false);
  let visibilityRevision = 0;
  let usesNativePaste = $state(false);
  let guestMode = $state(false);
  let guestAvailable = $state(true);
  let guestMaxCharacters = $state(500);
  let editorOpen = $state(false);
  let comparisonOpen = $state(false);
  let openingNewTranslation = false;
  let useCursorAnchor = true;
  let compactSize: LogicalSize | null = null;
  let collapsedDraft: {
    value: string;
    selectionStart: number;
    selectionEnd: number;
    selectionDirection: HTMLTextAreaElement['selectionDirection'];
    scrollTop: number;
    scrollLeft: number;
  } | null = null;
  let config: AppConfig = $state(createDefaultAppConfig());
  let pendingPinChange = Promise.resolve();
  let popupElement = $state<HTMLDivElement | null>(null);
  /** A height the user chose by dragging; non-null disables auto-fitting. */
  let userResizedHeight = $state<number | null>(null);
  let ignoreResizesUntil = 0;

  const TRANSLATION_MIN_HEIGHT = 156;
  const TRANSLATION_MAX_HEIGHT = 492;
  const COMPARISON_WIDTH = 672;
  const COMPARISON_HEIGHT = 416;
  const WINDOW_MARGIN = 24;
  let requestedHeight: number | null = null;

  type GuestTrialStatus = { available: boolean; max_characters: number };
  const guestTrialExample = 'Could you send me the updated draft before tomorrow’s meeting?';

  type TranslationChunkPayload = {
    request_id: number;
    content: string;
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
    automatic?: boolean;
  };

  type HistoryReplayPayload = {
    text: string;
    config: AppConfig;
  };

  let lastRequestConfig = $state<AppConfig | null>(null);
  let retryAttempt = $state<number | null>(null);
  let translationUsage = $state<TranslationUsage | null>(null);
  let draftSourceText = $state('');
  let translatedTextTriggerText = $state('');
  let previousTranslation = $state<{
    source: string;
    text: string;
    usage: TranslationUsage | null;
    config: AppConfig | null;
  } | null>(null);
  const previousTranslatedText = $derived.by(() =>
    appState === 'loading' || appState === 'error' ? previousTranslation?.text ?? '' : '',
  );
  const previousSourceText = $derived(previousTranslation?.source ?? translatedTextTriggerText);
  const requestConfig = $derived(lastRequestConfig ?? config);
  const draftUsesDifferentLanguages = $derived(!guestMode && lastRequestConfig !== null &&
    (lastRequestConfig.source_lang !== config.source_lang || lastRequestConfig.target_lang !== config.target_lang));
  const hasDraftChanges = $derived(draftSourceText.trim() !== previousSourceText.trim());
  const automaticClipboardBlocked = $derived.by(() =>
    (visible && editorOpen) ||
    (!guestMode && hasDraftChanges) ||
    (!requestIsAutomatic && (appState === 'loading' || appState === 'streaming')),
  );
  const canStartNew = $derived.by(() =>
    !guestMode && appState === 'result' && !comparisonOpen && !editorOpen && !hasDraftChanges,
  );

  function pushNotification(notification: AppNotification) {
    notifications = [notification, ...notifications.filter((item) => item.scope !== notification.scope)]
      .slice(0, 3);
  }

  function dismissNotification(id: string) {
    notifications = notifications.filter((item) => item.id !== id);
  }

  function languageLabel(code: string) {
    return LANGUAGES.find((language) => language.code === code)?.label ?? code;
  }

  function providerLabel(provider: AppConfig['provider']) {
    switch (provider) {
      case 'deepseek':
        return 'DeepSeek';
      case 'openrouter':
        return 'OpenRouter';
      case 'ollama':
        return 'Ollama';
    }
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
    } catch (e) {
      console.error('Failed to load config:', e);
      if (notifyOnFailure) {
        pushNotification(createDaemonErrorNotification({
          code: 'config-load-failed',
          message: '无法从桌面后端加载本地 Aura 配置。',
          recoverable: true,
        }));
      }
      return null;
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
      case 'too_long': return `试译最多支持 ${guestMaxCharacters} 个字符，请缩短原文。`;
      case 'invalid_input': return '请输入一段有效的原文。';
      case 'rate_limited': return '试译过于频繁，请稍后重试。';
      case 'budget_exhausted': return '今日试译额度已用完。你也可以使用自己的翻译服务。';
      case 'unavailable': return '试译服务暂不可用。你也可以使用自己的翻译服务。';
      case 'busy': return '试译服务繁忙，请稍后重试。';
      case 'timeout': return '试译超时，原文已保留。请重试。';
      case 'network': return '无法连接试译服务，请检查网络后重试。';
      default: return '试译暂未成功，原文已保留。请重试。';
    }
  }

  function rememberPreviousTranslation() {
    if (appState === 'result' && translatedText) {
      previousTranslation = {
        source: translatedTextTriggerText,
        text: translatedText,
        usage: translationUsage,
        config: lastRequestConfig,
      };
    }
  }

  async function revealFirstStreamedResult(requestId: number) {
    await tick();
    if (!visible || !editorOpen || !isCurrentRequest(requestId) || appState !== 'streaming') return;

    const result = popupElement?.querySelector<HTMLElement>('.translation-output');
    const viewport = result?.closest<HTMLElement>('.pane-scroll[data-translation-result-focus], [data-translation-scroll]');
    if (!result || !viewport) return;

    const resultTop = result.getBoundingClientRect().top;
    const bounds = viewport.getBoundingClientRect();
    if (resultTop >= bounds.bottom) viewport.scrollTop += resultTop - bounds.top;
  }

  function showCompletedTranslation() {
    const requestId = currentRequestId;
    const focused = document.activeElement;
    const restoreFocus = focused?.matches('textarea, [data-translation-cancel]') && popupElement?.contains(focused);
    previousTranslation = null;
    editorOpen = false;
    appState = 'result';
    if (restoreFocus) {
      void tick().then(() => {
        if (visible && isCurrentRequest(requestId) && !editorOpen) {
          const result = popupElement?.querySelector<HTMLElement>('[data-translation-result-focus]');
          if (result?.dataset.translationResultFocus === 'reveal') {
            result.scrollIntoView({ block: 'start' });
            result.focus({ preventScroll: true });
          } else {
            result?.focus();
          }
        }
      });
    }
  }

  function restoreInterruptedDraft() {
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
    editorOpen = true;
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
      editorOpen = true;
      appState = 'error';
    }
  }

  async function openEditor() {
    editorOpen = true;
    await tick();
    popupElement?.querySelector('textarea')?.focus();
  }

  async function openFreshEditor(asGuest = false, preservePosition = false) {
    void cancelCurrentTranslation();
    currentRequestId += 1;
    guestMode = asGuest;
    useCursorAnchor = !preservePosition;
    resetComparison();
    translatedTextTriggerText = '';
    draftSourceText = asGuest ? guestTrialExample : '';
    translatedText = '';
    previousTranslation = null;
    translationUsage = null;
    retryAttempt = null;
    requestError = null;
    lastRequestConfig = null;
    appState = 'idle';
    if (!preservePosition) userResizedHeight = null;
    requestedHeight = null;
    showBubble();
    await openEditor();
  }

  async function startNewTranslation() {
    if (!visible || !canStartNew || openingNewTranslation) return;
    openingNewTranslation = true;
    try {
      await invoke('start_new_translation');
    } catch {
      pushNotification(createDaemonErrorNotification({
        code: 'new-translation-failed',
        message: '无法打开新的翻译编辑区。请重试，或检查翻译服务设置。',
        recoverable: true,
      }));
    } finally {
      openingNewTranslation = false;
    }
  }

  function resetComparison() {
    comparisonOpen = false;
    compactSize = null;
    collapsedDraft = null;
  }

  async function resizePopup(size: LogicalSize) {
    // A native configure event can arrive after setSize resolves on GTK.
    ignoreResizesUntil = performance.now() + 300;
    await getCurrentWindow().setSize(size);
    if (!guestMode && useCursorAnchor) await invoke('realign_translation_window');
  }

  async function toggleComparison() {
    if (!popupElement) return;
    try {
      if (comparisonOpen) {
        const restoreSize = compactSize;
        const input = appState === 'result' && editorOpen && hasDraftChanges
          ? popupElement.querySelector('textarea')
          : null;
        resetComparison();
        if (input) {
          collapsedDraft = {
            value: input.value,
            selectionStart: input.selectionStart,
            selectionEnd: input.selectionEnd,
            selectionDirection: input.selectionDirection,
            scrollTop: input.scrollTop,
            scrollLeft: input.scrollLeft,
          };
        }
        if (appState === 'result') editorOpen = false;
        requestedHeight = null;
        if (restoreSize) await resizePopup(restoreSize);
        scheduleAutoSize();
        return;
      }

      const draft = collapsedDraft?.value === draftSourceText && hasDraftChanges ? collapsedDraft : null;
      collapsedDraft = null;
      const previous = new LogicalSize(popupElement.clientWidth, popupElement.clientHeight);
      compactSize = previous;
      comparisonOpen = true;
      if (draft) editorOpen = true;
      const monitor = await currentMonitor().catch(() => null);
      if (compactSize !== previous) return;
      const workArea = monitor?.workArea.size.toLogical(monitor.scaleFactor);
      const width = (workArea?.width || window.screen.availWidth) - WINDOW_MARGIN;
      const height = (workArea?.height || window.screen.availHeight) - WINDOW_MARGIN;
      await resizePopup(new LogicalSize(
        Math.max(previous.width, Math.min(COMPARISON_WIDTH, width)),
        Math.max(previous.height, Math.min(COMPARISON_HEIGHT, height)),
      ));
      if (!draft) return;
      await tick();
      if (!visible || compactSize !== previous || !editorOpen || draft.value !== draftSourceText) return;
      const input = popupElement?.querySelector('textarea');
      if (!input || input.readOnly) return;
      input.focus({ preventScroll: true });
      input.setSelectionRange(draft.selectionStart, draft.selectionEnd, draft.selectionDirection);
      input.scrollTop = draft.scrollTop;
      input.scrollLeft = draft.scrollLeft;
    } catch (error) {
      console.error('Failed to resize the comparison window:', error);
    }
  }

  async function openSettings() {
    if (!guestMode) editorOpen = true;
    try {
      await invoke('open_translation_settings', guestMode ? undefined : { resumeDraft: true });
    } catch {
      pushNotification(createDaemonErrorNotification({
        code: 'settings-open-failed',
        message: '暂时无法打开翻译服务设置。',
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
    collapsedDraft = null;
    requestIsAutomatic = automatic;
    translatedTextTriggerText = text;
    translatedText = '';
    translationUsage = null;
    requestError = null;
    retryAttempt = null;
    appState = 'loading';
    scheduleAutoSize();
  }

  async function startTranslation(
    requestConfig: AppConfig,
    requestText: string,
    requestId: number,
    dispatchId?: number,
  ) {
    lastRequestConfig = cloneAppConfig(requestConfig);
    if (requestConfig.provider !== 'ollama' && !requestConfig.api_key) {
      if (dispatchId !== undefined) void releaseReservation(dispatchId);
      showTranslationFailure('No API key configured.');
      return;
    }

    try {
      await invoke('translate_text', {
        text: requestText,
        sourceLang: requestConfig.source_lang,
        targetLang: requestConfig.target_lang,
        apiKey: requestConfig.api_key,
        model: requestConfig.model,
        requestId,
        apiBaseUrl: requestConfig.api_base_url,
        provider: requestConfig.provider,
        profileId: requestConfig.active_profile_id,
        dispatchId,
      });
    } catch (e) {
      if (dispatchId !== undefined) void releaseReservation(dispatchId);
      if (isCurrentRequest(requestId) && errorMessage === '') {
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
    if (guestMode) {
      await submitGuestTrial();
      return;
    }
    if (appState === 'loading' || appState === 'streaming') return;

    rememberPreviousTranslation();
    const retryConfig = intent === 'retry' && text === translatedTextTriggerText ? lastRequestConfig : null;
    void cancelCurrentTranslation();
    const requestId = ++currentRequestId;
    lastRequestConfig = retryConfig;
    showPendingTranslation(text);
    showBubble();
    if (editorOpen) popupElement?.querySelector('textarea')?.focus({ preventScroll: true });

    const requestConfig = retryConfig ?? await loadConfig({ notifyOnFailure: false, requestId });
    if (!isCurrentRequest(requestId)) return;
    if (!requestConfig) {
      editorOpen = true;
      showTranslationFailure('无法加载本次翻译的配置。');
      return;
    }
    await startTranslation(requestConfig, text, requestId);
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
        throw new Error('剪贴板里没有可粘贴的文字。');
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
            message: '无法更新窗口行为，请在设置中重试。',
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
          message: '无法将译文复制到剪贴板。',
          recoverable: true,
        }),
      );
      return false;
    }
  }

  function showBubble() {
    visibilityRevision += 1;
    ignoreResizesUntil = performance.now() + 300;
    visible = true;
  }

  async function dismiss() {
    if (!guestMode) {
      void cancelCurrentTranslation();
      currentRequestId += 1;
      if (appState === 'streaming' || appState === 'loading') {
        restoreInterruptedDraft();
      }
    }
    visible = false;
    try {
      await invoke('dismiss_translation_window');
    } catch (e) {
      console.error('Failed to hide translation window:', e);
    }
  }

  /**
   * Escape is a single, unconditional collapse. A pinned window is un-pinned first so that the
   * documented "one Escape closes it" contract also holds while pinned, instead of leaving a
   * window that immediately re-opens on the next focus change.
   */
  async function handleEscape() {
    await handlePinnedChange(false);
    await dismiss();
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (visible && canStartNew && !event.isComposing && (event.metaKey || event.ctrlKey) &&
        !event.altKey && !event.shiftKey && event.key.toLowerCase() === 'n') {
      event.preventDefault();
      if (!event.repeat) void startNewTranslation();
      return;
    }
    if (event.key !== 'Escape') return;
    // Never swallow Escape while an input method editor is composing, or typing Chinese would
    // close the window mid-word.
    if (!shouldDismissOnEscape(event.isComposing)) return;

    event.preventDefault();
    void handleEscape();
  }

  async function startResize(direction: ResizeDirection) {
    try {
      await getCurrentWindow().startResizeDragging(direction);
    } catch (e) {
      console.error('Failed to start resize drag:', e);
    }
  }

  function schedulePinnedPlacementSave() {
    if (!config.window_pinned) return;
    if (placementSaveTimeoutId !== null) {
      clearTimeout(placementSaveTimeoutId);
    }
    placementSaveTimeoutId = setTimeout(() => {
      void persistCurrentWindowPlacement('pinned_translation').catch((e) => {
        console.error('Failed to persist translation placement:', e);
      });
    }, 180);
  }

  async function applyAutoSize() {
    if (!visible || !popupElement || comparisonOpen) return;
    if (!shouldAutoFit(config.window_pinned, userResizedHeight)) return;

    await tick();

    const frame = popupElement.querySelector<HTMLElement>('[data-translation-frame]');
    const scroll = popupElement.querySelector<HTMLElement>('[data-translation-scroll]');
    const content = popupElement.querySelector<HTMLElement>('[data-translation-content]');
    if (!frame || !scroll || !content || !popupElement.clientWidth) return;
    const desiredHeight = Math.min(
      Math.max(frame.offsetHeight - scroll.offsetHeight + content.offsetHeight, TRANSLATION_MIN_HEIGHT),
      TRANSLATION_MAX_HEIGHT,
    );
    if (requestedHeight === desiredHeight) return;
    requestedHeight = desiredHeight;
    if (Math.abs(frame.offsetHeight - desiredHeight) <= 2) return;

    try {
      await resizePopup(new LogicalSize(popupElement.clientWidth, desiredHeight));
    } catch (e) {
      requestedHeight = null;
      console.error('Failed to auto-size translation window:', e);
    }
  }

  function noteUserResize(physicalHeight: number) {
    if (!visible || requestedHeight === null || comparisonOpen) return;
    const height = physicalHeight / window.devicePixelRatio;
    const programmatic = performance.now() < ignoreResizesUntil || Math.abs(height - requestedHeight) <= 2;
    if (shouldRecordUserResize(programmatic, config.window_pinned)) {
      userResizedHeight = height;
    }
  }

  function scheduleAutoSize() {
    if (!visible || autoSizeTimeoutId !== null) return;
    autoSizeTimeoutId = setTimeout(() => {
      autoSizeTimeoutId = null;
      void applyAutoSize();
    }, 50);
  }

  $effect(() => {
    const content = popupElement?.querySelector('[data-translation-content]');
    if (!content || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(scheduleAutoSize);
    observer.observe(content);
    return () => observer.disconnect();
  });

  $effect(() => {
    visible;
    appState;
    translatedText;
    errorMessage;
    editorOpen;
    comparisonOpen;
    config.window_pinned;
    scheduleAutoSize();
  });

  $effect(() => {
    const blocked = automaticClipboardBlocked;
    if (blocked === publishedAutomaticClipboardBlocked) return;
    publishedAutomaticClipboardBlocked = blocked;
    const revision = ++clipboardBlockRevision;
    void invoke('set_automatic_clipboard_blocked', { blocked, revision }).catch((error) => {
      console.error('Failed to update automatic clipboard protection:', error);
    });
  });

  onMount(() => {
    void loadConfig();
    void invoke<SystemCapabilities>('get_system_capabilities').then((capabilities) => {
      usesNativePaste = Boolean(
        capabilities?.manual_translation_in_settings && capabilities.global_shortcut === 'unsupported',
      );
    }).catch(() => {});

    const appWindow = getCurrentWindow();
    const unlisteners: Array<() => void> = [];

    const register = async () => {
      unlisteners.push(
        await listen<TranslationDispatchPayload>('trigger-translate', async ({ payload }) => {
          const dispatchId = payload.dispatch_id;
          const text = payload.text.trim();
          const automatic = payload.automatic === true;
          if (!text || (automatic && automaticClipboardBlocked)) {
            void releaseReservation(dispatchId);
            return;
          }
          void cancelCurrentTranslation();
          preparingDispatchId = dispatchId;
          const requestId = ++currentRequestId;
          guestMode = false;
          useCursorAnchor = true;
          editorOpen = false;
          previousTranslation = null;
          lastRequestConfig = null;
          if (!config.window_pinned) resetComparison();

          // New text: auto-fit may size the window for this content again.
          userResizedHeight = null;
          requestedHeight = null;
          draftSourceText = text;
          showPendingTranslation(text, automatic);
          showBubble();
          const loadedConfig = await loadConfig({ notifyOnFailure: false, requestId });
          // The cancellation or newer trigger already released this reservation.
          if (preparingDispatchId !== dispatchId) return;
          preparingDispatchId = undefined;
          if (!loadedConfig || !isCurrentRequest(requestId)) {
            void releaseReservation(dispatchId);
            if (isCurrentRequest(requestId)) {
              editorOpen = true;
              showTranslationFailure('无法加载本次翻译的配置。');
            }
            return;
          }
          await startTranslation(loadedConfig, text, requestId, dispatchId);
        }),
      );

      unlisteners.push(
        await listen<HistoryReplayPayload>('trigger-translate-with-override', async (event) => {
          const text = event.payload.text?.trim();
          if (!text || !event.payload.config) return;

          void cancelCurrentTranslation();
          const requestId = ++currentRequestId;
          guestMode = false;
          useCursorAnchor = true;
          editorOpen = false;
          previousTranslation = null;
          if (!config.window_pinned) resetComparison();
          userResizedHeight = null;
          requestedHeight = null;
          draftSourceText = text;
          showPendingTranslation(text);
          showBubble();
          await startTranslation(event.payload.config, text, requestId);
        }),
      );

      unlisteners.push(
        await listen('show-existing-translation', async () => {
          if (guestMode) await openFreshEditor();
          else {
            showBubble();
            if (editorOpen || appState === 'idle') await openEditor();
            scheduleAutoSize();
          }
        }),
      );

      unlisteners.push(
        await listen<GuestTrialStatus | undefined>('show-guest-trial', async (event) => {
          if (event.payload) {
            guestAvailable = event.payload.available;
            guestMaxCharacters = event.payload.max_characters;
          }
          if (!guestMode) {
            await openFreshEditor(true);
          } else {
            showBubble();
            if (editorOpen) await openEditor();
          }
        }),
      );

      unlisteners.push(
        await listen<{ preserve_position: boolean } | undefined>('show-empty-translation', ({ payload }) =>
          openFreshEditor(false, payload?.preserve_position),
        ),
      );

      unlisteners.push(
        await listen<TranslationChunkPayload>('translation-chunk', ({ payload }) => {
          const requestId = payload.request_id;
          if (!isCurrentRequest(requestId) || (appState !== 'loading' && appState !== 'streaming')) return;

          pendingStreamText += payload.content;
          if (appState === 'loading') {
            if (!payload.content.trim()) return;
            flushPendingStreamText();
            appState = 'streaming';
            retryAttempt = null;
            if (visible && editorOpen) void revealFirstStreamedResult(requestId);
          } else if (streamFrame === null) {
            streamFrame = requestAnimationFrame(() => {
              streamFrame = null;
              if (isCurrentRequest(requestId) && appState === 'streaming') flushPendingStreamText();
            });
          }
        }),
      );

      unlisteners.push(
        await listen<TranslationDonePayload>('translation-done', (event) => {
          if (!isCurrentRequest(event.payload.request_id)) return;

          retryAttempt = null;
          if (appState === 'loading' || appState === 'streaming') {
            flushPendingStreamText();
            if (translatedText.trim()) showCompletedTranslation();
            else showTranslationFailure('翻译服务未返回译文。请重试。');
            scheduleAutoSize();
          }
        }),
      );

      unlisteners.push(
        await listen<TranslationErrorPayload>('translation-error', (event) => {
          if (!isCurrentRequest(event.payload.request_id)) return;
          showTranslationFailure(event.payload.message, event.payload.http_status);
          scheduleAutoSize();
        }),
      );

      unlisteners.push(
        await listen<TranslationRetryPayload>('translation-retry', (event) => {
          if (!isCurrentRequest(event.payload.request_id)) return;
          retryAttempt = event.payload.attempt;
          scheduleAutoSize();
        }),
      );

      unlisteners.push(
        await listen<TranslationUsagePayload>('translation-usage', (event) => {
          if (!isCurrentRequest(event.payload.request_id)) return;
          translationUsage = event.payload.usage;
        }),
      );

      unlisteners.push(
        await listen<number>('window-blur', async ({ payload: generation }) => {
          if (guestMode || editorOpen || !shouldDismissOnBlur(false, config.window_pinned)) return;
          const revision = visibilityRevision;
          try {
            const hidden = await invoke<boolean>('hide_translation_on_blur', { generation });
            if (hidden && revision === visibilityRevision) visible = false;
          } catch (error) {
            console.error('Failed to hide the unfocused translation window:', error);
          }
        }),
      );

      unlisteners.push(
        await listen('translation-soft-collapsed', () => {
          visible = false;
        }),
      );

      unlisteners.push(
        await listen<DaemonErrorPayload>('daemon-error', (event) => {
          pushNotification(createDaemonErrorNotification(event.payload));
          console.error('Daemon error:', event.payload);
        }),
      );

      unlisteners.push(
        await listen<AuraGuardBlockedPayload>('aura-guard-blocked', (event) => {
          pushNotification(createAuraGuardNotification(event.payload.reason));
        }),
      );

      unlisteners.push(
        await listen<AppConfig>('config-updated', (event) => {
          config = cloneAppConfig(event.payload);
        }),
      );

      unlisteners.push(
        await appWindow.onMoved(() => {
          schedulePinnedPlacementSave();
        }),
      );

      unlisteners.push(
        await appWindow.onResized(({ payload }) => {
          if (config.window_pinned) {
            if (performance.now() >= ignoreResizesUntil) schedulePinnedPlacementSave();
            return;
          }
          noteUserResize(payload.height);
        }),
      );

      unlisteners.push(
        await appWindow.onCloseRequested((event) => {
          event.preventDefault();
          return dismiss();
        }),
      );
    };

    // Registration must complete before the backend is told the UI is ready. Reporting readiness
    // while listeners were still being attached let a trigger be emitted into a window with no
    // listener yet, which also left that request's reservation pending.
    void register()
      .then(() => invoke('mark_ui_ready'))
      .catch((e) => {
        console.error('Failed to prepare translation window:', e);
      });

    return () => {
      clearPendingStreamText();
      if (placementSaveTimeoutId !== null) clearTimeout(placementSaveTimeoutId);
      if (autoSizeTimeoutId !== null) clearTimeout(autoSizeTimeoutId);
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  });
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<div class="relative h-screen w-screen overflow-hidden">
  {#if config.window_pinned}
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
  {/if}

  <div class="aura-window-shell">
    <NotificationCenter {notifications} ondismiss={dismissNotification} />

    <div bind:this={popupElement} class="h-full w-full">
      <TranslationPopup
        viewState={appState}
        sourceText={translatedTextTriggerText}
        draftSourceText={draftSourceText}
        sourceLangLabel={guestMode ? '自动检测' : languageLabel(requestConfig.source_lang)}
        targetLangLabel={guestMode ? '简体中文' : languageLabel(requestConfig.target_lang)}
        draftDirection={guestMode ? undefined : `${languageLabel(config.source_lang)} → ${languageLabel(config.target_lang)}`}
        sourceLanguageTag={guestMode ? '' : languageTag(requestConfig.source_lang)}
        targetLanguageTag={guestMode ? 'zh-Hans' : languageTag(requestConfig.target_lang)}
        draftSourceLanguageTag={guestMode ? '' : languageTag(config.source_lang)}
        previousTargetLanguageTag={guestMode ? 'zh-Hans' : languageTag(previousTranslation?.config?.target_lang)}
        {draftUsesDifferentLanguages}
        providerLabel={lastRequestConfig ? providerLabel(lastRequestConfig.provider) : ''}
        modelLabel={lastRequestConfig?.model ?? ''}
        {retryAttempt}
        {translatedText}
        {previousTranslatedText}
        {errorMessage}
        showComposer={editorOpen}
        {comparisonOpen}
        {hasDraftChanges}
        usage={translationUsage}
        windowPinned={config.window_pinned}
        keepWindowHeight={config.window_pinned || userResizedHeight !== null || comparisonOpen}
        guest={guestMode}
        maxCharacters={guestMaxCharacters}
        canSubmit={!guestMode || guestAvailable}
        onpastesource={usesNativePaste ? pasteDraftSource : undefined}
        ondraftsourcechange={(value) => {
          draftSourceText = value;
        }}
        ontranslatedraft={() => submitTranslation('draft')}
        onresetdraft={resetDraftSource}
        onopeneditor={openEditor}
        onstartnew={canStartNew ? startNewTranslation : undefined}
        ontogglecomparison={toggleComparison}
        onopensettings={guestMode || requestError?.configureProvider ? openSettings : undefined}
        onTogglePinned={handlePinnedChange}
        onretry={() => submitTranslation('retry')}
        oncancel={handleCancel}
        ondismiss={dismiss}
        oncopy={copyResult}
      />
    </div>
  </div>
</div>
