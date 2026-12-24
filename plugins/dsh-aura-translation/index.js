import { startCompanion } from '#aura-host'
import { createHarnessAdapter } from './flash.js'

export const name = 'aura-translation'
export const inject = ['llm', 'loader', 'sessionData']

export function apply(ctx) {
  ctx.effect(() => startCompanion(import.meta.url, createHarnessAdapter(ctx),
    code => console.warn(code === 'webview'
      ? '[Aura Translation] Install Microsoft Edge WebView2 Runtime and re-enable the plugin. 请安装 WebView2 运行时并重新启用插件。'
      : '[Aura Translation] Desktop component stopped (' + code + ').')))
}
