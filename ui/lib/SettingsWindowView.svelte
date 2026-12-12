<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { onMount } from 'svelte';
  import type { AppConfig } from './appConfig';
  import NotificationCenter from './NotificationCenter.svelte';
  import SettingsPanel from './SettingsPanel.svelte';
  import {
    createAuraGuardNotification,
    createDaemonErrorNotification,
    createHotkeyConflictNotification,
    type AppNotification,
    type AuraGuardBlockedPayload,
    type DaemonErrorPayload,
    type HotkeyConflictPayload,
  } from './notifications';
  import { persistCurrentWindowPlacement } from './windowPlacement';

  let notifications = $state<AppNotification[]>([]);
  type SelectionStatus = { revision: number; message: string | null };
  let selectionStatus = $state<SelectionStatus>({ revision: 0, message: null });
  let hotkeyConflictMessage = $state('');
  let placementSaveTimeoutId: ReturnType<typeof setTimeout> | null = null;
  let settingsPanel = $state<{
    openProviderSettings: (resumeDraft: boolean) => void;
    openPage: (page: string) => void;
  }>();

  function pushNotification(notification: AppNotification) {
    notifications = [
      notification,
      ...notifications.filter((item) => item.scope !== notification.scope),
    ].slice(0, 3);
  }

  function dismissNotification(id: string) {
    notifications = notifications.filter((item) => item.id !== id);
  }

  function clearSettingsWarnings() {
    hotkeyConflictMessage = '';
    notifications = notifications.filter((item) => item.scope !== 'settings');
  }

  function schedulePlacementSave() {
    if (placementSaveTimeoutId !== null) {
      clearTimeout(placementSaveTimeoutId);
    }
    placementSaveTimeoutId = setTimeout(() => {
      void persistCurrentWindowPlacement('settings').catch((e) => {
        console.error('Failed to persist settings placement:', e);
      });
    }, 180);
  }

  async function closeWindow() {
    void persistCurrentWindowPlacement('settings').catch((e) => {
      console.error('Failed to persist settings placement on close:', e);
    });

    try {
      await getCurrentWindow().close();
    } catch (e) {
      console.error('Failed to close settings window:', e);
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (
      e.key === 'Escape' &&
      !e.isComposing &&
      !e.defaultPrevented &&
      !document.querySelector('dialog[open]')
    ) {
      void closeWindow();
    }
  }

  onMount(() => {
    const appWindow = getCurrentWindow();
    const unlisteners: Array<() => void> = [];

    const register = async () => {
      unlisteners.push(
        await listen<boolean>('show-provider-settings', ({ payload }) => {
          settingsPanel?.openProviderSettings(payload);
        }),
      );

      unlisteners.push(
        await listen<string>('dashboard-page', ({ payload }) => settingsPanel?.openPage(payload)),
      );
      unlisteners.push(
        await listen<HotkeyConflictPayload>('hotkey-conflict', (event) => {
          const notification = createHotkeyConflictNotification(event.payload);
          hotkeyConflictMessage = notification.message;
          pushNotification(notification);
        }),
      );

      unlisteners.push(
        await listen('hotkey-registered', () => {
          clearSettingsWarnings();
        }),
      );

      unlisteners.push(
        await listen<SelectionStatus>('selection-status', ({ payload }) => {
          if (payload.revision > selectionStatus.revision) selectionStatus = payload;
        }),
        await listen('selection-readable', () => {
          notifications = notifications.filter(item => !item.transientSelection);
        }),
        await listen<DaemonErrorPayload>('daemon-error', (event) => {
          if (event.payload.code === 'selection-unavailable' &&
              notifications.some(item => item.scope === 'global' && !item.transientSelection)) return;
          pushNotification(createDaemonErrorNotification(event.payload));
        }, { target: { kind: 'WebviewWindow', label: 'settings' } }),
      );

      unlisteners.push(
        await listen<AuraGuardBlockedPayload>('aura-guard-blocked', (event) => {
          pushNotification(createAuraGuardNotification(event.payload.reason));
        }),
      );

      unlisteners.push(
        await appWindow.onMoved(() => {
          schedulePlacementSave();
        }),
      );

      unlisteners.push(
        await appWindow.onResized(() => {
          schedulePlacementSave();
        }),
      );
    };

    void register()
      .then(() => invoke('mark_ui_ready'))
      .catch((e) => {
        console.error('Failed to mark settings UI as ready:', e);
      });

    return () => {
      if (placementSaveTimeoutId !== null) clearTimeout(placementSaveTimeoutId);
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  });
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="aura-window-shell">
  <NotificationCenter {notifications} ondismiss={dismissNotification} />

  <SettingsPanel
    bind:this={settingsPanel}
    visible={true}
    onclose={() => {
      void closeWindow();
    }}
    onsaved={(_config: AppConfig) => {
      clearSettingsWarnings();
    }}
    {hotkeyConflictMessage}
    selectionMessage={selectionStatus.message}
  />
</div>
