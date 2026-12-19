<script lang="ts">
  import { tr } from './i18n.svelte';
  import type { ProxyPreference } from './appConfig';

  let { current, save, busy }: {
    current: ProxyPreference;
    save: (proxy: ProxyPreference) => Promise<void>;
    busy: boolean;
  } = $props();
  let mode = $state<ProxyPreference['mode']>('system');
  let address = $state('');
  let error = $state('');
  const saved = $derived(current.mode === 'custom' ? current.url : '');
  $effect(() => {
    mode = current.mode;
    address = saved;
    error = '';
  });
  const dirty = $derived(mode !== current.mode || (mode === 'custom' && address.trim() !== saved));

  function submit() {
    error = '';
    if (mode !== 'custom') {
      void save({ mode });
      return;
    }
    const url = address.trim();
    try {
      const parsed = new URL(url);
      if (!/^(https?|socks5h?):\/\/[^\s\\@/?#]+\/?$/i.test(url) || !parsed.hostname ||
          parsed.port === '0' || (parsed.protocol.startsWith('socks') && !parsed.port)) throw new Error();
      void save({ mode, url });
    } catch {
      error = tr('请填写有效的 HTTP、HTTPS 或 SOCKS5 地址，不含账号、密码和路径。');
    }
  }
</script>

<section>
  <h2>{tr('网络代理')}</h2>
  <div class="panel">
    <label class="row">
      <span class="grow">
        <b>{tr('连接方式')}</b>
        <small>{tr('用于联网翻译和版本更新。本机回环地址始终直连。')}</small>
      </span>
      <select aria-label={tr('代理模式')} bind:value={mode} onchange={() => (error = '')}>
        <option value="system">{tr('跟随系统')}</option>
        <option value="direct">{tr('不使用代理')}</option>
        <option value="custom">{tr('自定义代理')}</option>
      </select>
    </label>
    {#if mode === 'custom'}
      <label class="row wrap">
        <b>{tr('代理地址')}</b>
        <input aria-label={tr('代理地址')} type="url" class="grow" autocomplete="off" spellcheck="false"
          maxlength="512" placeholder="socks5://127.0.0.1:1080" bind:value={address}
          oninput={() => (error = '')} />
      </label>
    {/if}
    {#if error || dirty || mode === 'custom'}
      <div class="row wrap">
        <small class="grow" class:danger={!!error} role="status">
          {error || (mode === 'custom' ? tr('请仅使用可信代理。地址保存在本机，不支持在地址中填写凭据。') : tr('保存后对新请求生效。'))}
        </small>
        <button class="btn" onclick={submit} disabled={!dirty || busy}>{tr('保存代理')}</button>
      </div>
    {/if}
  </div>
</section>
