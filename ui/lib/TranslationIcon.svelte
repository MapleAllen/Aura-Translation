<script lang="ts">
  const paths = {
    copy: 'M9 9h12v12H9z M15 6V3H3v12h3',
    check: 'm4 12 5 5L20 6',
    pin: 'm9 3 12 12m-2-2-6 3-2 5-8-8 5-2 3-6M8 16l-5 5',
    close: 'M6 6l12 12M6 18 18 6',
    retry: 'M21 11a9 9 0 1 0-2 7M21 4v7h-7',
    clear: 'M3 15 15 3l6 6L9 21H8zM8 10l7 7M8 21h13',
    history: 'M3 11a9 9 0 1 1 2 7M3 4v7h7m2-4v6l4 2',
    dashboard: 'M3 3h7v10H3z M14 3h7v6h-7z M3 17h7v4H3z M14 13h7v8h-7z',
    submit: 'M20 5v10H4m6-6-6 6 6 6',
    stop: 'M5 5h14v14H5z',
    info: 'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 11v5m0-9v.5',
  };
  let { name }: { name: keyof typeof paths } = $props();
</script>

<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"
  stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={paths[name]} /></svg>
