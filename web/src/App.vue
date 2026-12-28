<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watchEffect } from 'vue'
import { House, Settings, X, Monitor, Sun, Moon } from 'lucide-vue-next'
import toolboxIcon from '../../apps/desktop/icons/toolbox.svg?inline'
import { host } from './api'
import { ui, useToolbox } from './store'

const store = useToolbox()
const pinned = computed(() => store.enabled.filter(p => !store.layout.unpinned.includes(p.id)))
const tip = ref<{label:string, left:number, top:number}>()
function showTip(event: Event) {
  const item = event.currentTarget as HTMLElement
  if (event.type === 'focus' && !item.matches(':focus-visible')) return
  const label = item.getAttribute('aria-label')
  if (!label) return
  const rect = item.getBoundingClientRect()
  tip.value = {label, left:rect.right + 18, top:Math.max(20, Math.min(window.innerHeight - 20, rect.top + rect.height / 2))}
}
function hideTip() { tip.value = undefined }
function dismissTip(event: KeyboardEvent) {
  if (event.key === 'Escape') hideTip()
}
const tipEvents = {mouseenter:showTip, mouseleave:hideTip, focus:showTip, blur:hideTip}
const settings = ref<HTMLDialogElement>()
const visible = ref(!document.hidden)
const onVisibility = () => {
  visible.value = !document.hidden
  if (!visible.value) hideTip()
}
const themes = [
  {id:'system', name:'跟随系统', icon:Monitor},
  {id:'light', name:'浅色', icon:Sun},
  {id:'dark', name:'深色', icon:Moon},
] as const
const startup = ref<{autostart:boolean, tray:boolean}>()
const pending = ref(false)
const failure = ref('')
async function sync(enabled?:boolean) {
  if (pending.value) return
  pending.value = true
  failure.value = ''
  try {
    startup.value = await host(enabled == null ? 'startup_settings' : 'set_autostart', {enabled})
  } catch(e) { failure.value = String(e) }
  finally { pending.value = false }
}
const dark = window.matchMedia("(prefers-color-scheme: dark)")
const systemDark = ref(dark.matches)
const onTheme = (event: MediaQueryListEvent) => { systemDark.value = event.matches }
watchEffect(() => {
  const theme = store.layout.theme
  document.documentElement.dataset.theme = theme === "system" ? (systemDark.value ? "dark" : "light") : theme
})
let unlisten: (() => void) | undefined
let disposed = false
onMounted(async () => {
  window.addEventListener('keydown', dismissTip)
  window.addEventListener('blur', hideTip)
  window.addEventListener('resize', hideTip)
  dark.addEventListener('change', onTheme)
  document.addEventListener('visibilitychange', onVisibility)
  unlisten = await window.__TAURI__?.event.listen<string>('host:exit-blocked', e => {
    store.error = e.payload
    settings.value?.close()
  })
  if (disposed) unlisten?.()
})
onUnmounted(() => {
  disposed = true
  unlisten?.()
  window.removeEventListener('keydown', dismissTip)
  window.removeEventListener('blur', hideTip)
  window.removeEventListener('resize', hideTip)
  dark.removeEventListener('change', onTheme)
  document.removeEventListener('visibilitychange', onVisibility)
})
</script>

<template>
  <nav class="rail" aria-label="主导航" @scroll="hideTip" @click="hideTip">
    <img class="logo" :src="toolboxIcon" alt="Toolbox" aria-label="Toolbox" draggable="false" v-on="tipEvents">
    <RouterLink to="/" aria-label="首页" v-on="tipEvents"><House /></RouterLink>
    <hr v-if="pinned.length">
    <RouterLink v-for="p in pinned" :key="p.id" :to="'/plugin/'+p.id" :aria-label="p.name"
      :aria-busy="store.opening.has(p.id)" v-on="tipEvents">
      <component :is="ui(p).icon" />
    </RouterLink>
    <button class="prefs" aria-label="设置" v-on="tipEvents" @click="settings?.showModal(); sync()"><Settings /></button>
  </nav>
  <div v-if="tip" role="tooltip" class="rail-tip" :style="{left:tip.left+'px', top:tip.top+'px'}">{{tip.label}}</div>
  <main class="stage">
    <div v-if="!store.ready" class="unavailable">
      <h2>插件列表加载失败</h2><p>{{store.error}}</p><button @click="store.load()">重试</button>
    </div>
    <RouterView v-else v-slot="{ Component }">
      <KeepAlive><component :is="Component" :visible="visible" /></KeepAlive>
    </RouterView>
    <aside v-if="store.ready && store.error" role="alert" class="notice">
      {{store.error}} <button aria-label="关闭" @click="store.error=''"><X/></button>
    </aside>
  </main>
  <dialog ref="settings" aria-label="Toolbox 设置">
    <header><h2>Toolbox 设置</h2><button aria-label="关闭" @click="settings?.close()"><X/></button></header>
    <div class="line"><strong>外观</strong>
      <div class="segmented">
        <button v-for="t in themes" :key="t.id" :aria-pressed="store.layout.theme===t.id" @click="store.layout.theme=t.id">
          <component :is="t.icon" />{{t.name}}
        </button>
      </div>
    </div>
    <div class="line"><div><strong>登录时启动 Toolbox</strong>
      <p v-if="startup">{{ startup.tray ? '关闭窗口后继续在后台运行，可从托盘退出。' : '托盘不可用，关闭窗口将退出应用。' }}</p></div>
      <button role="switch" aria-label="登录时启动 Toolbox" :aria-checked="!!startup?.autostart"
        :disabled="pending || !startup" @click="sync(!startup?.autostart)"/>
    </div>
    <p v-if="failure" class="error">{{failure}}</p>
  </dialog>
</template>
