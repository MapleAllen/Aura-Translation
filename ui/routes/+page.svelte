<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { onMount } from 'svelte';
  import SettingsWindowView from '$lib/SettingsWindowView.svelte';
  import TranslationWindowView from '$lib/TranslationWindowView.svelte';
  import SelectionIcon from '$lib/SelectionIcon.svelte';
  import AuraBubble from '$lib/AuraBubble.svelte';

  type AuraWindowLabel = 'translation' | 'settings' | 'aura' | 'selection-icon';

  let windowLabel = $state<AuraWindowLabel | null>(null);

  function resolveWindowLabel(label: string): AuraWindowLabel {
    return label === 'settings' || label === 'aura' || label === 'selection-icon' ? label : 'translation';
  }

  onMount(() => {
    try {
      windowLabel = resolveWindowLabel(getCurrentWindow().label);
    } catch (e) {
      console.error('Failed to resolve Aura window label:', e);
      windowLabel = 'translation';
    }
  });
</script>

{#if windowLabel === 'settings'}
  <SettingsWindowView />
{:else if windowLabel === 'selection-icon'}
  <SelectionIcon />
{:else if windowLabel === 'aura'}
  <AuraBubble />
{:else if windowLabel === 'translation'}
  <TranslationWindowView />
{/if}
