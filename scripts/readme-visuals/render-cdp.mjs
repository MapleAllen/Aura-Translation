// From the repository root: node scripts/readme-visuals/render-cdp.mjs [--write]
// Requires npm ci, Chrome (or CHROME_PATH), local Noto Sans SC and Google Fonts.
// Preview under artifacts by default. --write replaces the six README images.
import { createServer } from 'vite'
import { svelte } from '@sveltejs/vite-plugin-svelte'
import tailwindcss from '@tailwindcss/vite'
import { spawn } from 'node:child_process'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../../', import.meta.url))
const work = path.join(root, 'artifacts/readme-visuals')
const output = process.argv.includes('--write') ? path.join(root, 'docs/images') : work
const chromePath = process.env.CHROME_PATH || 'C:/Program Files/Google/Chrome/Application/chrome.exe'
const server = await createServer({
  root,
  configFile: false,
  server: { port: 0, strictPort: false, host: '127.0.0.1', hmr: false },
  publicDir: 'static',
  appType: 'mpa',
  cacheDir: path.join(work, 'vite'),
  logLevel: 'error',
  plugins: [tailwindcss(), svelte({ configFile: false })],
  resolve: { conditions: ['browser'] },
  optimizeDeps: { noDiscovery: true, include: [] },
})

const userDataDir = await mkdtemp(path.join(os.tmpdir(), 'aura-visuals-'))
let chrome
async function startChrome() {
  chrome = spawn(
    chromePath,
    [
      '--headless=new',
      '--disable-gpu',
      '--no-first-run',
      '--disable-background-networking',
      '--disable-crash-reporter',
      '--remote-debugging-port=0',
      `--user-data-dir=${userDataDir}`,
      'about:blank',
    ],
    { stdio: ['ignore', 'pipe', 'pipe'] },
  )

  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('Chrome startup timeout')), 15000)
    let buf = ''
    chrome.stderr.on('data', (chunk) => {
      buf += chunk.toString()
      const m = buf.match(/DevTools listening on (ws:\/\/[^\s]+)/)
      if (m) {
        clearTimeout(timer)
        resolve(m[1])
      }
    })
    chrome.once('error', reject)
    chrome.on('exit', (code) => {
      clearTimeout(timer)
      reject(new Error(`Chrome exited early (${code}): ${buf}`))
    })
  })
}
function connectCdp(url) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(url)
    let id = 0
    const pending = new Map()
    ws.addEventListener('open', () =>
      resolve({
        send(method, params = {}) {
          const msgId = ++id
          return new Promise((res, rej) => {
            pending.set(msgId, { res, rej })
            ws.send(JSON.stringify({ id: msgId, method, params }))
          })
        },
        close() {
          ws.close()
        },
      }),
    )
    ws.addEventListener('error', reject)
    ws.addEventListener('close', () => {
      for (const task of pending.values()) task.reject(new Error('Chrome disconnected'))
    })
    ws.addEventListener('message', (ev) => {
      const msg = JSON.parse(ev.data)
      if (msg.id && pending.has(msg.id)) {
        const { res, rej } = pending.get(msg.id)
        pending.delete(msg.id)
        if (msg.error) rej(new Error(msg.error.message))
        else res(msg.result)
      }
    })
  })
}

async function renderView(debugBase, view, width, height, lang) {
  const url =
    server.resolvedUrls.local[0] + 'scripts/readme-visuals/stage.html?view=' + view + '&lang=' + lang
  const created = await (await fetch(debugBase + '/json/new?about:blank', { method: 'PUT' })).json()
  const cdp = await connectCdp(created.webSocketDebuggerUrl)
  async function evaluate(expression) {
    const { result, exceptionDetails } = await cdp.send('Runtime.evaluate', {
      expression,
      returnByValue: true,
      awaitPromise: true,
    })
    if (exceptionDetails) throw new Error(result.description || exceptionDetails.text)
    return result.value
  }
  try {
    await cdp.send('Page.enable')
    await cdp.send('Emulation.setDeviceMetricsOverride', {
      width,
      height,
      deviceScaleFactor: 2,
      mobile: width < 600,
    })
    await cdp.send('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } })
    await cdp.send('Page.navigate', { url })
    const deadline = Date.now() + 30000
    while (!(await evaluate('document.body?.dataset.mounted === "true"'))) {
      const error = await evaluate('document.body?.dataset.error')
      if (error || Date.now() > deadline) throw new Error(error || 'Timed out mounting ' + url)
      await new Promise((resolve) => setTimeout(resolve, 100))
    }
    if (view === 'hero') {
      const point = await evaluate(`(async () => {
        await document.querySelector('.mark').decode()
        const box = document.querySelector('#pop .body').getBoundingClientRect()
        const cursor = document.querySelector('.arrow').getBoundingClientRect()
        if (box.top - cursor.bottom < 4) throw new Error('Cursor touches translation')
        return {x:box.x+box.width/2, y:box.y+box.height/2}
      })()`)
      await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point })
    }
    await evaluate(`(async () => {
      await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))
      const hero=document.body.classList.contains('hero')
      const selectors=hero?['.brand','.page','.body','.tools']:['#translation main','textarea','.output']
      for(const selector of selectors){
        const el=document.querySelector(selector)
        const rect=el.getBoundingClientRect()
        if (!rect.width || rect.left<0 || rect.right>innerWidth || rect.top<0 || rect.bottom>innerHeight ||
          el.scrollWidth>el.clientWidth+2 || el.scrollHeight>el.clientHeight+2)
          throw new Error('Clipped preview: '+selector)
      }
      if (hero && getComputedStyle(document.querySelector('.tools')).opacity==='0') throw new Error('Missing popup actions')
    })()`)
    const { data } = await cdp.send('Page.captureScreenshot', {
      format: 'webp',
      quality: 94,
      captureBeyondViewport: false,
    })
    return Buffer.from(data, 'base64')
  } finally {
    cdp.close()
    await fetch(debugBase + '/json/close/' + created.id).catch(() => {})
  }
}

try {
  await server.listen()
  const endpoint = await startChrome()
  const debugBase = endpoint.replace(/^ws:/, 'http:').split('/devtools/')[0]
  const files = new Map()
  for (const [name, view, width, height] of [
    ['selection', 'hero', 1120, 410],
    ['selection-narrow', 'hero', 476, 542],
    ['bilingual', 'editor', 908, 518],
    ['bilingual-narrow', 'editor', 460, 566],
  ]) {
    for (const lang of view === 'hero' ? ['zh', 'en'] : ['zh']) {
      const file = name + (lang === 'en' ? '-en' : '') + '.webp'
      const data = await renderView(debugBase, view, width, height, lang)
      files.set(file, data)
      console.log(file, width * 2, height * 2, data.length)
    }
  }
  await mkdir(output, { recursive: true })
  for (const [file, data] of files) await writeFile(path.join(output, file), data)
} finally {
  chrome?.kill()
  await server.close()
  await rm(userDataDir, { recursive: true, force: true, maxRetries: 5 })
}
