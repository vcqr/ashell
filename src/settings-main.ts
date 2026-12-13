import 'vfonts/Lato.css'
import 'vfonts/FiraCode.css'
import './assets/main.css'

import { createApp } from 'vue'
import { createPinia } from 'pinia'
import SettingsApp from './SettingsApp.vue'
import i18n from './locales'

// 全局未捕获异常兜底，避免静默白屏（与 main.ts 同款）
window.addEventListener('error', (e) => {
  if (e.message?.includes('ResizeObserver loop')) {
    e.preventDefault() // 抑制 webview 对该 error 事件的原生控制台输出
    return
  }
  console.error('[AShell] global error:', e.error ?? e.message)
})
window.addEventListener('unhandledrejection', (e) => {
  console.error('[AShell] unhandled rejection:', e.reason)
})

// 屏蔽 webview 默认右键菜单（Reload / Back / Inspect 等）。设置窗口内
// 同样不希望误触 Reload 重载整窗（与 main.ts 同款例外规则）
document.addEventListener('contextmenu', (e) => {
  const target = e.target as HTMLElement | null
  if (target && target.isContentEditable) return
  const selection = window.getSelection()
  if (selection && selection.toString().length > 0) return
  e.preventDefault()
})

// 设置独立窗口的轻量入口：只挂 SettingsApp（设置面板 + 窗口外观），
// 不加载主窗口的 tabs/终端/AI 面板等重型设施（见 SettingsApp.vue 头注释）
const app = createApp(SettingsApp)
app.use(createPinia())
app.use(i18n)
app.mount('#app')
