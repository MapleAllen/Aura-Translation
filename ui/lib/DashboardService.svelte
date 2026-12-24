<script lang="ts">
  import { tr } from './i18n.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { icons } from './dashboardArt';
  import { destination, endpoint, isLocal, validAddress, type Draft } from './dashboard';
  import type { Provider } from './appConfig';

  let {
    config = $bindable(),
    approved,
    blocked,
    busy,
    changing,
    reset,
    changeProvider,
  }: {
    config: Draft;
    approved: boolean;
    blocked: boolean;
    busy: boolean;
    changing: boolean;
    reset: () => void;
    changeProvider: (p: Provider) => void;
  } = $props();
  const groups = [
    ['本地推理', 'hard-drive'],
    ['云端 API', 'cloud'],
    ['MCP', 'plug'],
  ];
  const presets = [
    { id: 'ollama', label: 'Ollama', group: 0 },
    { id: 'lm', label: 'LM Studio', group: 0, url: 'http://127.0.0.1:1234/v1' },
    { id: 'llama', label: 'llama.cpp', group: 0, url: 'http://127.0.0.1:8080/v1' },
    { id: 'vllm', label: 'vLLM', group: 0, url: 'http://127.0.0.1:8000/v1' },
    { id: 'compatible', label: '自定义兼容接口', group: 0, url: 'http://127.0.0.1:8080/v1' },
    { id: 'deepseek', label: 'DeepSeek', group: 1 },
    { id: 'openrouter', label: 'OpenRouter', group: 1 },
    { id: 'cloud', label: '自定义云端', group: 1, url: 'https://' },
    { id: 'http', label: 'HTTP', group: 2, url: 'http://127.0.0.1:8000/mcp' },
    { id: 'stdio', label: 'stdio', group: 2, url: 'stdio:' },
  ];
  const r = $derived(config.recipe);
  const mcp = $derived(config.provider === 'mcp');
  const addressReady = $derived(validAddress(config));
  const addressToConfirm = $derived(config.api_base_url.trim());
  const stdio = $derived(mcp && addressToConfirm.startsWith('stdio:'));
  const preset = $derived(
    mcp
      ? stdio
        ? 'stdio'
        : 'http'
      : config.provider === 'compatible'
        ? (presets.find((p) => p.label === r.preset)?.id ??
          (isLocal(config.api_base_url) ? 'compatible' : 'cloud'))
        : config.provider,
  );
  const group = $derived(presets.find((p) => p.id === preset)!.group);
  $effect(() => {
    config.active_profile_id;
    config.api_base_url;
    revealed = false;
    message = '';
  });
  let revealed = $state(false),
    discovering = $state(false),
    message = $state('');
  let confirmDialog: HTMLDialogElement;
  let approval = $state('');
  let revision = 0;
  function clear() {
    revision++;
    discovering = false;
    message = '';
    reset();
  }
  function invalidateApproval() {
    clear();
    approval = '';
    r.approved = '';
    delete r.stdio_approval;
    config.available_models = [];
    revealed = false;
    if (mcp) config.model = '';
  }
  function invalidateDestination() {
    invalidateApproval();
    config.api_key = '';
  }
  function select(id: string) {
    const p = presets.find((p) => p.id === id)!;
    invalidateDestination();
    r.args = [];
    r.env_name = '';
    r.preset = '';
    if (!p.url) {
      changeProvider(id as Provider);
      return;
    }
    config.provider = p.group === 2 ? 'mcp' : 'compatible';
    config.api_base_url = p.url;
    config.model = '';
    r.preset = p.label;
  }
  function address(value: string) {
    invalidateDestination();
    config.api_base_url = stdio ? 'stdio:' + value : value;
  }
  const staleApproval = $derived(!!r.stdio_approval && !approved);
  const useApiKey = $derived(!staleApproval && !!config.api_key.trim());
  const fingerprint = $derived(
    JSON.stringify([config.active_profile_id, config.api_base_url, r.args, r.env_name, useApiKey]),
  );
  function requestDiscovery() {
    if (mcp && !approved) {
      approval = fingerprint;
      confirmDialog.showModal();
      return;
    }
    void discover();
  }
  function approve() {
    confirmDialog.close();
    if (approval !== fingerprint || approved || blocked || busy || changing || !mcp || !addressReady) return;
    if (staleApproval) invalidateDestination();
    config.api_base_url = addressToConfirm;
    r.approved = config.api_base_url;
    if (stdio) {
      r.stdio_approval = {
        command: config.api_base_url,
        args: [...r.args],
        env_name: r.env_name,
        use_api_key: useApiKey,
      };
    }
    void discover();
  }
  async function discover() {
    if (blocked || busy || changing || discovering || !addressReady) return;
    clear();
    discovering = true;
    const id = revision;
    const sent = JSON.stringify(config);
    try {
      const list = await invoke<string[]>('discover_models', { config: JSON.parse(sent) });
      if (id !== revision || sent !== JSON.stringify(config)) return;
      config.available_models = [...new Set(list)];
      if (mcp && !list.includes(config.model)) config.model = '';
      message = list.length
        ? tr(mcp ? '已发现 {0} 个工具' : '已发现 {0} 个模型', list.length)
        : mcp
          ? tr('未发现翻译工具')
          : tr('未发现模型，可手动填写');
    } catch (e) {
      if (id !== revision || sent !== JSON.stringify(config)) return;
      const error = String(e);
      if (/认证失败|账号权限/.test(error)) message = tr('认证失败，请检查 API Key 和访问权限。');
      else if (/超时|timed out/.test(error)) message = tr('服务请求超时。');
      else if (/无法连接|无法启动/.test(error)) message = tr('无法连接服务，请检查地址或启动命令。');
      else if (/握手失败|协议版本/.test(error)) message = tr('MCP 握手失败，请检查协议和工具能力。');
      else if (/重新确认 MCP/.test(error)) {
        invalidateDestination();
        message = tr('请核对启动参数和凭据来源，再次初始化并确认授权。');
      } else if (/重新配置对应的凭据/.test(error)) message = tr('服务或环境变量名已更改，请为新目标配置不同的凭据。');
      else if (/环境变量/.test(error)) message = tr('请检查环境变量名和凭据。');
      else if (/参数兼容/.test(error)) message = tr('未发现兼容的翻译工具，请检查语言、text 和必填字段。');
      else message = mcp ? tr('工具发现失败，请检查服务和授权。') : tr('获取模型失败，可手动填写。');
    } finally {
      if (id === revision) discovering = false;
    }
  }
</script>

<div class="seg">
  {#each groups as [label, icon], i}
    <button
      class:selected={group === i}
      aria-pressed={group === i}
      onclick={() => group !== i && select(presets.find((p) => p.group === i)!.id)}
      disabled={changing}
    >
      <svg class="ico" aria-hidden="true" viewBox="0 0 24 24">{@html icons[icon]}</svg>{tr(label)}
    </button>
  {/each}
</div>
<section class="panel form">
  <div class="flex space">
    <h2>{tr(groups[group][0])}{tr('配置')}</h2>
    {#if blocked}<span class="danger">{tr('仅在本机翻译已阻止此服务')}</span>{:else if !mcp && addressReady}<span class="tag">
        {isLocal(config.api_base_url) ? tr('本机') : tr('联网')}
      </span>{/if}
  </div>
  <label class="field">
    {mcp ? tr('传输方式') : tr('服务类型')}
    <select
      aria-label={tr('服务商')}
      value={preset}
      disabled={changing}
      onchange={(e) => select(e.currentTarget.value)}
    >
      {#each presets.filter((p) => p.group === group) as p}<option value={p.id}>{tr(p.label)}</option>{/each}
    </select>
  </label>
  <label class="field">
    {stdio ? tr('启动命令') : mcp ? tr('MCP 服务地址') : tr('服务地址')}
    <input
      aria-label={stdio ? tr('启动命令') : tr('API 地址')}
      disabled={changing}
      autocomplete="off"
      spellcheck="false"
      value={stdio ? config.api_base_url.trimStart().slice(6) : config.api_base_url}
      oninput={(e) => address(e.currentTarget.value)}
    />
  </label>
  {#if stdio}
    <div class="two">
      <label class="field">
        {tr('参数')}<textarea
          rows="2"
          placeholder={tr('每行一个参数')}
          value={r.args.join('\n')}
          oninput={(e) => {
            invalidateDestination();
            r.args = e.currentTarget.value ? e.currentTarget.value.split('\n') : [];
          }}></textarea>
      </label>
      <label class="field">
        {tr('环境变量名')}<input
          placeholder="TOKEN"
          value={r.env_name}
          oninput={(e) => {
            invalidateDestination();
            r.env_name = e.currentTarget.value;
          }}
        />
      </label>
    </div>
  {/if}
  {#if config.provider !== 'ollama' && (!stdio || r.env_name)}
    <div class="field">
      <label for="api-key">API Key</label>
      <div class="flex">
        <input
          class="grow"
          id="api-key"
          type={revealed ? 'text' : 'password'}
          placeholder="sk-..."
          bind:value={config.api_key}
          oninput={stdio ? invalidateApproval : clear}
          autocomplete="off"
          spellcheck="false"
          disabled={changing}
        />
        <button
          class="link"
          aria-label={revealed ? tr('隐藏 API Key') : tr('显示 API Key')}
          onclick={() => (revealed = !revealed)}
        >
          {revealed ? tr('隐藏') : tr('显示')}
        </button>
      </div>
    </div>
  {/if}
  {#if stdio && r.env_name && !approved && !useApiKey}
    <p class="note">{tr('如需传递密钥，请重新输入 API Key。留空时将读取指定的系统环境变量。')}</p>
  {/if}
  <div class="flex wrap aligned">
    {#if mcp}
      <label class="field grow">
        {tr('翻译工具')}<select bind:value={config.model} onchange={clear}>
          <option value="">
            {tr('选择工具')}
          </option>{#each [...new Set([...config.available_models, config.model].filter(Boolean))] as item}<option>
              {item}
            </option>{/each}
        </select>
      </label>
    {:else}
      <label class="field grow">
        {tr('模型 ID')}<input
          aria-label={tr('模型')}
          list="provider-models"
          autocomplete="off"
          spellcheck="false"
          bind:value={config.model}
          disabled={changing}
          oninput={clear}
        />
      </label>
      <datalist id="provider-models">
        {#each config.available_models as model}<option value={model}></option>{/each}
      </datalist>
    {/if}
    <button
      class="btn"
      disabled={blocked ||
        busy ||
        changing ||
        discovering ||
        !addressReady}
      onclick={requestDiscovery}
    >
      <svg class="ico" aria-hidden="true" viewBox="0 0 24 24">{@html icons[mcp ? 'plug' : 'refresh-cw']}</svg>
      {discovering ? tr('正在获取…') : mcp ? tr('初始化并发现工具') : tr('获取模型')}
    </button>
  </div>
  {#if message}<p role="status" class="note">{message}</p>{/if}
  {#if !mcp && addressReady}
    <details>
      <summary>{tr('最终请求地址')}</summary>
      <p class="sub endpoint">{endpoint(config)}</p>
    </details>
  {/if}
  <details>
    <summary>{tr('高级设置')}</summary>

    <div class="two">
      {#if !mcp}<label class="field">
          {tr('输出方式')}<select bind:value={r.stream} onchange={clear}>
            <option value="">{tr('自动选择')}</option><option value="sse">{tr('流式')}</option><option value="json">
              {tr('非流式')}
            </option>
          </select>
        </label>{/if}
      <label class="field">
        {tr('请求超时')}<select bind:value={r.timeout} onchange={clear}>
          <option value={0}>{tr('默认')}</option>{#each [45, 90, 180] as n}<option value={n}>{n} {tr('秒')}</option>{/each}
        </select>
      </label>
      {#if (!stdio || r.env_name) && config.provider !== 'ollama'}<label class="field">
          {tr('API Key 存储')}<select bind:value={config.api_key_storage}>
            <option value="system">{tr('系统凭据库（推荐）')}</option><option value="plaintext_fallback">
              {tr('本机配置文件（明文）')}
            </option>
          </select>
        </label>{/if}
    </div>
  </details>
  {#if (!stdio || r.env_name) && config.provider !== 'ollama' && config.api_key_storage !== 'system'}<p
      class="note danger"
      data-testid="plaintext-api-key-warning"
    >
      {tr('明文模式会把 API Key 写入本机 Aura 配置。请使用低权限密钥。')}
    </p>{/if}
</section>
<dialog bind:this={confirmDialog} aria-label={tr('确认 MCP 授权')}>
  <div class="form">
    <h2>{stdio ? tr('允许运行此程序？') : tr('允许连接此 MCP 服务？')}</h2>
    <p>{destination(addressToConfirm)}</p>
    {#if stdio}<p>{tr('参数')} {JSON.stringify(r.args)}</p>
      <p>{tr('环境变量名')} {r.env_name || tr('无')}</p>
      {#if r.env_name}
        <p>{useApiKey ? tr('将向此程序传递输入的 API Key。') : tr('将读取指定的系统环境变量并传递给此程序。')}</p>
      {/if}
    {/if}
    <div class="flex">
      <button class="btn" onclick={() => confirmDialog.close()}>{tr('取消')}</button><button
        class="primary"
        disabled={blocked || approval !== fingerprint}
        onclick={approve}
      >
        {tr('确认并初始化')}
      </button>
    </div>
  </div>
</dialog>
