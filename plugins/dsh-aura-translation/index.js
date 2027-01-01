import { startCompanion } from '#aura-host'
import { createHarnessAdapter } from './flash.js'

export const name = 'aura-translation'
export const inject = ['llm', 'loader', 'sessionData']

const remedies = {
  startup: 'Close any other Aura DSH instance, then re-enable the plugin. 请先退出其他 Aura DSH 实例，再重新启用插件。',
  webview: 'Install Microsoft Edge WebView2 Runtime and re-enable the plugin. 请安装 WebView2 运行时并重新启用插件。',
  unsupported: 'Use Windows x64 or ARM64. 仅支持 Windows x64 或 ARM64。',
  missing: 'Reinstall Aura with optional dependencies enabled. 请允许可选依赖并重新安装 Aura。',
  mismatch: 'Reinstall the matching Aura version and architecture. 请重新安装版本和架构匹配的 Aura 组件。',
  integrity: 'Component verification failed. Reinstall from a trusted source. 组件校验失败，请从可信来源重新安装。',
}

export function apply(ctx) {
  ctx.effect(() => startCompanion(import.meta.url, createHarnessAdapter(ctx),
    code => console.warn('[Aura Translation] ' + (remedies[code] ?? 'Desktop component stopped (' + code + ').'))))
}
