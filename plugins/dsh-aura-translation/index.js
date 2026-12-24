import { startCompanion } from '#aura-host'
import { createHarnessAdapter } from './flash.js'

export const name = 'aura-translation'
export const inject = ['llm', 'loader', 'sessionData']

export function apply(ctx) {
  ctx.effect(() => startCompanion(import.meta.url, createHarnessAdapter(ctx),
    code => console.warn('[Aura Translation] Desktop component stopped (' + code + ').')))
}
