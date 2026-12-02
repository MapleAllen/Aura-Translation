# UI Shell Module Description

## Module Name

UI Shell

## Purpose

The UI Shell is the desktop surface for Aura Translation. It now exposes two coordinated windows:

1. **Translation window**: a minimal floating bubble that appears near the cursor, streams translated text, can be pinned, resized, dragged, hidden, and recalled without losing the last result.
2. **Settings window**: a separate movable tool window opened from the tray, used to configure provider access, named translation profiles, default language pair, hotkey, Aura mode, and pinned-window behavior.

The shell remains tray-driven and daemon-backed, but it no longer treats Settings as an overlay inside the translation surface.

## Current Implementation

The shell is a single SvelteKit route (`ui/routes/+page.svelte`) that branches by the current Tauri window label:

- `translation` renders `TranslationWindowView.svelte`
- `settings` renders `SettingsWindowView.svelte`

Tauri creates both windows on demand. Each window calls `mark_ui_ready` after mounting its event
listeners. The backend waits for that window instance before handing off a request. Closing it
during initialization abandons the handoff and frees its reservation.

### Translation window behavior

- New translations are triggered by:
  - the global hotkey, in both automatic and manual modes
  - clipboard changes while automatic translation is on
- The hotkey outcome is decided once, in `interaction::decide_hotkey()`, for both modes: new text
  translates, the same text collapses a visible window or recalls a hidden one, an empty clipboard
  opens an editable empty state, and an incomplete configuration routes to Settings. Collapsing and
  recalling never issue a request.
- Reuse is keyed on the full request identity (text, language direction, provider, model, base URL,
  profile), so changing any translation setting makes the next press a new request.
- `Esc` collapses the window, un-pinning first if pinned, and is ignored while an IME composition is
  active.
- The close button and system close shortcut both stop a personal provider request and dismiss the
  window. The same editable source is available on recall. On Linux, closing the last visible
  window exits Aura when neither the tray nor a registered translation shortcut is available.
- The footer keeps **取消翻译** visible while a personal provider is waiting or streaming. Cancelling
  keeps the editable source and restores any earlier completed translation from the same editor.
- The bubble stays hidden between uses, but its last result remains mounted in memory until the next translation starts.
- The window auto-sizes to loading, streaming, result, and error states while unpinned.
- When unpinned, the backend repositions the bubble above the cursor and clamps it to the current monitor work area.
- When pinned, the bubble stops auto-hiding on blur and persists its dragged size and position.
- The source is editable whether or not the window is pinned; pinning only controls whether the
  window survives losing focus. The source editor keeps its submit action visible in the footer
  at any supported height. `Cmd/Ctrl+Enter` submits from the keyboard.
- Translation failures appear beside the current task and clear when the next request starts.
  A failed request in the compact window offers **编辑原文** and **重试** in the footer.
  In a short fixed-height editor, the title bar shows the failure and leaves space for the source.
  System notifications for background requests still follow the notification setting.
- After the user drags the window to a size they chose, auto-fitting stops until new text arrives,
  so content does not keep re-claiming the height. Starting a new draft from a result keeps the
  current manually adjusted height.
- The translation and its copy action are the visual subject. Language direction, provider, model,
  and token usage sit behind a `详情` toggle, and the source text behind `查看原文`.
- Result actions rely on explicit copy; source-app paste-back is no longer part of the UI shell.

### Settings window behavior

- Opened from the tray menu as an independent tool window.
- First open defaults to the bottom-right of the current work area.
- Later opens restore the last saved position and size, clamped back into a visible monitor region if display layout changes.
- Settings are loaded on open and saved through `save_config`.
- Incomplete setups open directly to Translation service. Enter an exact provider model ID and
  API base address, or use the supplied defaults. Connection tests use the current draft settings.
  Save and translate the example to verify access. After a successful example, **开始翻译** opens
  the source editor.
- When a provider is unconfigured and online guest trial is enabled, the header offers a return to
  the guest editor. Opening or switching windows leaves the draft available without submitting it.
- Settings also calls `get_system_capabilities` so features can be disabled or configured based on system/permission capabilities before the user saves preferences.
- Aura mode and global shortcut settings are disabled on Wayland. Once a provider is configured,
  the Settings header opens the translation window for manual paste or input on Wayland.

## Architecture

### Frontend

- `ui/routes/+page.svelte`
  - detects the current window label and renders the correct window view

- `ui/lib/TranslationWindowView.svelte`
  - owns translation request state, notifications, window auto-sizing, pin persistence, dismissal, and translation event listeners
  - persists pinned placement through `save_window_placement`
  - calls `realign_translation_window` after automatic size changes

- `ui/lib/SettingsWindowView.svelte`
  - owns settings-scoped notifications and window placement persistence
  - hides the settings window on close or `Esc`

- `ui/lib/TranslationPopup.svelte`
  - renders the floating translation bubble, with the translation and copy action as the primary
    content and context/source behind toggles
  - exposes pin, retry, copy, cancel, close, pinned-mode draft editing controls, and token usage badges when available

- `ui/lib/theme.ts`
  - semantic light/dark palettes, system-first font stacks, `prefersReducedMotion()`, and the mapping
    that replaces hardcoded light surfaces with semantic tokens
  - `theme.test.ts` asserts both appearances declare the same token set, that no dark token reuses
    its light value, and that no component still carries a literal white surface

- `ui/lib/windowBehavior.ts`
  - pure window decisions: blur dismissal, Escape dismissal, user-resize recording, auto-fit

- `ui/app.css`
  - declares the light palette in `@theme` and re-declares the same custom properties on `:root`
    inside `@media (prefers-color-scheme: dark)`
  - honours `prefers-reduced-motion` by removing looping and entrance animations

- `ui/lib/SettingsPanel.svelte`
  - renders a category bar and a scrollable settings form with a fixed save action
  - exposes four categories (General, Translation service, Profiles, and History)
  - General holds the language pair, the hotkey capture, Aura mode, Aura Guard, window pinning, and
    the background-notification toggle
  - Translation service holds the provider, model, API key, credential storage, the connection
    test, and a sample translation action for incomplete setups
  - calls `get_system_capabilities`, disables Aura mode on platforms where it is unsupported, and saves a platform-normalized config
  - uses `get_runtime_status` and `get_guest_trial_status` to choose the first-run tools and the
    translation action in the header

- `ui/lib/ProfileManager.svelte`
  - renders profile create, rename, activate, and delete controls inside Settings

- `ui/lib/translationProfiles.ts`
  - defines the typed profile store shape shared by the Settings shell and backend commands

- `ui/lib/HistoryList.svelte`
  - renders the recent translation history list inside Settings
  - exposes copy, retry, delete, clear, and token usage summaries for the latest 50 history entries

- `ui/lib/windowPlacement.ts`
  - converts current window physical geometry into logical coordinates and persists them through the backend

### Backend

- `src-tauri/src/lib.rs`
  - owns both window lifecycles, hotkey handling, cursor-anchored positioning, settings placement restore, and platform clipboard polling for Aura mode
  - persists window placement metadata into config
  - suppresses self-originated clipboard writes when the translation bubble copies its own result

- `src-tauri/src/config.rs`
  - stores `aura_mode_enabled`
  - stores `settings_window_placement`
  - stores `pinned_translation_placement`

## Integration Points

- `invoke('get_config')`
- `invoke('get_system_capabilities')`
- `invoke('get_runtime_status')`
- `invoke('get_guest_trial_status')`
- `invoke('probe_provider', { config })`
- `invoke('open_translation_editor')`
- `invoke('start_new_translation')` opens a blank source editor from a completed compact result
  with a configured provider. The new action and `Cmd/Ctrl+N` are available when there is no
  draft edit to preserve.
- `invoke('save_config', { config })`
- `invoke('save_window_placement', { kind, placement })`
- `invoke('realign_translation_window')`
- `invoke('copy_result_to_clipboard', { text })`
- `invoke('translate_text', { ..., dispatchId })` claims a reserved clipboard or current-settings
  history dispatch. Manual edits and original-settings history replay omit the reservation ID.
- `invoke('release_request_reservation', { dispatchId })` abandons a dispatch that never started.
- `invoke('cancel_translate', { requestId })`
- `invoke('get_translation_history')`
- `invoke('delete_translation_history_entry', { entryId })`
- `invoke('clear_translation_history')`
- `invoke('replay_translation_history_entry', { entryId })`
- `invoke('get_translation_profiles')`
- `invoke('create_translation_profile', { config, name })`
- `invoke('rename_translation_profile', { profileId, name })`
- `invoke('activate_translation_profile', { profileId })`
- `invoke('delete_translation_profile', { profileId })`
- `invoke('mark_ui_ready')`
- `listen('trigger-translate')` receives `{ text, dispatch_id }` after its window is ready.
- `listen('show-existing-translation')`
- `listen('translation-chunk')`
- `listen('translation-done')`
- `listen('translation-error')`
- `listen('window-blur')`
- `listen('config-updated')`
- `listen('hotkey-conflict')`
- `listen('hotkey-registered')`
- `listen('daemon-error')`

## Current Limitations

- X11 supports Aura mode and manual hotkeys. Wayland uses the translation window for explicit paste or input.
- Settings prevents users on unsupported platforms from enabling Aura mode, and normalizes their config accordingly.
- Clipboard auto-trigger intentionally ignores repeated copies of identical text until a different text arrives or the user uses the hotkey fallback.
- Dark appearance follows the system setting; there is no per-app override.
- The window radius, spacing, and focus rings are tuned for macOS and are not yet a per-platform design token set.
- The cursor-near bubble uses cursor position rather than exact cross-application text selection bounds.
- Translation history is currently managed from Settings only; the tray still does not expose recent entries directly.
- Translation profiles intentionally scope only translation provider and language defaults; hotkey and window placement stay global.
- Source-app paste-back has been removed from the UI shell; result actions now rely on explicit copy.

## Future Directions

- Add recent history access directly from the tray experience.
- Surface retry state inside the translation bubble instead of logging retries only.
