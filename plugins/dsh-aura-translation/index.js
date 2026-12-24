import { spawn } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'
import { connect } from './host.js'
import { flash } from './flash.js'

export const name = 'aura-translation'
export const inject = ['llm', 'loader', 'sessionData']

// Never inherit DSH secrets, API keys, Node options or WebView command-line overrides.
function windowsEnvironment() {
  const env = {}
  for (const key of ['SystemRoot', 'WINDIR', 'USERPROFILE', 'LOCALAPPDATA', 'APPDATA',
    'TEMP', 'TMP', 'ProgramFiles', 'ProgramFiles(x86)', 'ProgramW6432', 'ProgramData']) {
    if (process.env[key]) env[key] = process.env[key]
  }
  env.PATH = join(env.SystemRoot, 'System32')
  return env
}

export function apply(ctx) {
  if (process.platform !== 'win32' || !['x64', 'arm64'].includes(process.arch)) {
    throw new Error('Aura Translation requires Windows x64 or ARM64.')
  }
  const folder = dirname(fileURLToPath(import.meta.url))
  const executable = join(folder, 'native', 'win32-' + process.arch, 'aura-dsh.exe')
  ctx.effect(() => {
    const child = spawn(executable, ['--dsh-companion'], {
      cwd: dirname(executable), env: windowsEnvironment(), windowsHide: true,
      shell: false, stdio: ['pipe', 'pipe', 'ignore'],
    })
    return connect(child, (request, signal, emit) => flash(ctx, request, signal, emit),
      code => console.warn('[Aura Translation] Desktop component stopped (' + code + ').'))
  })
}
