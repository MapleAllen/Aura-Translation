<script lang="ts">
  import '../app.css';
  import { invoke } from '@tauri-apps/api/core';
  let { children } = $props();

  // Never forward an Error, URL, rejection reason, or stack to the native log.
  let lastReport = -Infinity;
  function report(kind: 'error' | 'rejection') {
    const now = performance.now();
    if (now - lastReport < 1000) return;
    lastReport = now;
    void invoke('report_frontend_error', { kind }).catch(() => {});
  }
</script>

<svelte:window onerror={() => report('error')} onunhandledrejection={() => report('rejection')} />

{@render children()}
