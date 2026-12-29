import { mount, tick } from 'svelte'
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'
import { emit } from '@tauri-apps/api/event'
import { createDefaultAppConfig } from '/ui/lib/appConfig.ts'
import { applyAppearance } from '/ui/lib/theme.ts'
import '/ui/app.css'
import { aurora } from './landscape.js'
const params = new URL(location.href).searchParams
const bubble = params.get('view') === 'hero'
const language = params.get('lang') === 'en' ? 'en' : 'zh-CN'
if (language === 'en') {
  document.querySelector('.tagline').textContent = 'Select text. See the translation.'
}
const mobile = innerWidth < 600
const config = {
  ...createDefaultAppConfig(),
  provider: 'dsh',
  model: 'deepseek-flash',
  api_base_url: 'dsh://deepseek-account',
  source_lang: 'English',
  target_lang: 'Chinese',
}
Object.assign(config.desktop, {
  language,
  theme: bubble ? 'dark' : 'light',
  reduced: true,
  font: bubble ? 22 : mobile ? 17 : 20,
})
applyAppearance(config)
mockWindows(bubble ? 'aura' : 'translation')
const sample = document.querySelector('.excerpt mark').textContent
const translation = '松林上空，夜色泛起绿光。'
let ready
const gotReady = new Promise((r) => (ready = r))
mockIPC(
  async (cmd, payload) => {
    if (cmd === 'mark_ui_ready') ready()
    if (cmd === 'bubble_bounds') return null
    if (cmd === 'translate_text') {
      if (payload.text !== sample) throw Error('Wrong input')
      await emit('translation-chunk', { request_id: payload.requestId, content: translation })
      await emit('translation-done', { request_id: payload.requestId })
    }
  },
  { shouldMockEvents: true },
)
if (bubble) {
  document.body.className = 'hero'
  aurora(document.querySelector('canvas'))
  const { default: AuraBubble } = await import('/ui/lib/AuraBubble.svelte')
  mount(AuraBubble, { target: document.querySelector('#pop') })
  await gotReady
  await emit('automatic-translation', { icon: false, token: 1, text: sample, automatic: true, config })
} else {
  document.body.className = 'editor'
  const { default: TranslationPopup } = await import('/ui/lib/TranslationPopup.svelte')
  const en =
    sample +
    ' A ribbon of light drifts slowly across the lake. For a moment, water and sky look like a single sheet of glass.'
  const zh = translation + '一道光带缓缓掠过湖面。有那么一瞬间，湖水与天空仿佛融成了一整块玻璃。'
  const noop = () => {}
  const profiles = [
    { id: 'default', name: '自然随笔', model: config.model },
    { id: 'work', name: '技术文档', model: config.model },
  ]
  mount(TranslationPopup, {
    target: document.querySelector('#translation'),
    props: {
      viewState: 'result',
      resultConfig: config,
      modelLabel: config.model,
      sourceText: en,
      draftSourceText: en,
      translatedText: zh,
      sourceLang: 'English',
      targetLang: 'Chinese',
      changedDirection: false,
      previousTranslatedText: '',
      errorMessage: '',
      hasDraftChanges: false,
      usage: null,
      retryAttempt: null,
      profiles,
      activeProfileId: 'default',
      recentEntries: [],
      recentError: '',
      recentLoading: false,
      windowPinned: false,
      guest: false,
      canSubmit: true,
      maxCharacters: 500,
      ondraftsourcechange: noop,
      onlanguages: noop,
      ontranslatedraft: noop,
      onresetdraft: noop,
      onTogglePinned: noop,
      onretry: noop,
      oncancel: noop,
      ondismiss: noop,
      onprofilechange: noop,
      oncopyrecent: noop,
      onretryrecent: noop,
      oncopy: async () => true,
      onstartnew: noop,
      onpastesource: noop,
    },
  })
}
await tick()
// fonts.ready also resolves after a download failure. Check each requested face.
const faces = [
  ['400 20px "Noto Sans SC"', translation],
  ['400 20px "Plus Jakarta Sans"', sample],
  ['600 14px "Plus Jakarta Sans"', 'Aura Translation'],
]
if (bubble)
  faces.push(
    ['780 49px Outfit', 'Aura'],
    ['300 49px "Plus Jakarta Sans"', 'Translation'],
    ['400 21px Newsreader', sample],
    ['500 36px Newsreader', 'Northern Lights'],
  )
await Promise.all(
  faces.map(async ([font, text]) => {
    const loaded = await document.fonts.load(font, text)
    if (!loaded.length) throw new Error('Missing font: ' + font)
  }),
)
await document.fonts.ready
if (bubble) {
  const mark = document.querySelector('.excerpt mark').getBoundingClientRect()
  const folio = document.querySelector('.folio').getBoundingClientRect()
  const arrow = document.querySelector('.arrow')
  arrow.style.left = Math.round(mark.right - folio.left - 3) + 'px'
  arrow.style.top = Math.round(mark.bottom - folio.top - 10) + 'px'
}
document.body.dataset.mounted = 'true'
