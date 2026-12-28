<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watchEffect } from 'vue'
import {useRouter} from 'vue-router'
import {useReorder} from './reorder'
import {tasks} from './activity'
import Notice from './Notice.vue'
import { author, githubUrl, openGithub } from './github'
import { useUpdates } from './updates'
import { ArrowDownToLine, Github, Store, Copy, House, Settings, X, Monitor, Sun, Moon, ListChecks, PinOff, SlidersHorizontal, ArrowUpRight } from 'lucide-vue-next'
import toolboxIcon from '../../apps/desktop/icons/toolbox.svg?inline'
import { host, type Plugin } from './api'
import { ui, useToolbox, toggle } from './store'

const store = useToolbox()
const updates = useUpdates()
onMounted(updates.start)
onUnmounted(updates.stop)
const pinned = computed(() => store.enabled.filter(p => !store.layout.unpinned.includes(p.id)))
const router = useRouter()
const rail = useReorder(()=>store.layout.order, ()=>pinned.value.map(p=>p.id))
const menu = ref<HTMLDialogElement>()
const selected = ref<Plugin>()
function context(event: MouseEvent, p: Plugin) {
  hideTip()
  selected.value = p
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  if (menu.value) {
    menu.value.style.left = rect.right+12+'px'
    menu.value.style.top = Math.max(8,Math.min(rect.top,window.innerHeight-136))+'px'
    menu.value.showModal()
  }
}
function shortcut(event:KeyboardEvent) {
  if (event.defaultPrevented || event.isComposing || (!event.metaKey && !event.ctrlKey) ||
      event.shiftKey || event.altKey || !/^[0-9]$/.test(event.key) || document.querySelector('dialog[open]') ||
      (event.target instanceof HTMLElement && (event.target.isContentEditable || event.target.closest('input,select,textarea')))) return
  const plugin = pinned.value[Number(event.key)-1]
  if (!plugin && event.key!=='0') return
  event.preventDefault()
  hideTip()
  router.push(plugin ? '/plugin/'+plugin.id : '/')
}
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
const about = ref<HTMLDialogElement>()
const linkMessage = ref('')
async function projectLink(copy: boolean) {
  try {
    if (copy) await navigator.clipboard.writeText(githubUrl)
    else await openGithub()
    linkMessage.value = copy ? '地址已复制' : ''
  } catch {
    linkMessage.value = '操作失败，请选中上方地址手动复制'
  }
}
const settings = ref<HTMLDialogElement>()
const exitDialog = ref<HTMLDialogElement>()
const exitMessage = ref('')
const visible = ref(!document.hidden)
const onVisibility = () => {
  visible.value = !document.hidden
  if (!visible.value) hideTip()
  else if (store.plugins.some(p=>p.started)) {
    // A suspended WebView may have missed the completion event.
    store.refreshStatus().catch(()=>{store.error='恢复窗口后未能同步插件状态，请在运行诊断中重试。'})
  }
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
  window.addEventListener('keydown', shortcut)
  window.addEventListener('blur', hideTip)
  window.addEventListener('resize', hideTip)
  dark.addEventListener('change', onTheme)
  document.addEventListener('visibilitychange', onVisibility)
  unlisten = await window.__TAURI__?.event.listen<string>('host:exit-blocked', e => {
    // A modal owns focus. Stack the exit reason above it without discarding its draft.
    exitMessage.value = e.payload
    if (!exitDialog.value?.open) exitDialog.value?.showModal()
  })
  if (disposed) unlisten?.()
})
onUnmounted(() => {
  disposed = true
  unlisten?.()
  window.removeEventListener('keydown', dismissTip)
  window.removeEventListener('keydown', shortcut)
  window.removeEventListener('blur', hideTip)
  window.removeEventListener('resize', hideTip)
  dark.removeEventListener('change', onTheme)
  document.removeEventListener('visibilitychange', onVisibility)
})
</script>

<template>
  <nav class="rail" aria-label="主导航" @scroll="hideTip" @click="hideTip">
    <img class="logo" :src="toolboxIcon" alt="Toolbox" aria-label="Toolbox" draggable="false" v-on="tipEvents">
    <RouterLink to="/" aria-label="首页" aria-keyshortcuts="Meta+0 Control+0" v-on="tipEvents"><House /></RouterLink>
    <hr v-if="pinned.length">
    <RouterLink v-for="(p,i) in pinned" draggable="true" :aria-keyshortcuts="'Meta+'+(i+1)+' Control+'+(i+1)"
      :class="{'drop-target':rail.target.value===p.id}" @contextmenu.prevent="context($event,p)" @dragstart="hideTip" :key="p.id" :to="'/plugin/'+p.id" :aria-label="p.name"
      :aria-busy="store.opening.has(p.id)" v-on="{...tipEvents,...rail.events(p.id)}">
      <component :is="ui(p).icon" /><i v-if="tasks[p.id]" class="activity-dot"/>
    </RouterLink>
    <RouterLink class="prefs" to="/store" aria-label="插件商店" v-on="tipEvents"><Store/></RouterLink>
    <RouterLink to="/updates" aria-label="更新中心" v-on="tipEvents"><ArrowDownToLine/><i v-if="updates.count" class="activity-dot"/></RouterLink>
    <RouterLink to="/activity" aria-label="任务中心" v-on="tipEvents"><ListChecks/><i v-if="Object.keys(tasks).length" class="activity-dot"/></RouterLink>
    <button aria-label="设置" v-on="tipEvents" @click="settings?.showModal(); sync()"><Settings /></button>
    <button class="credit" :aria-label="'作者 '+author+' · '+githubUrl" v-on="tipEvents"
      @click="linkMessage=''; about?.showModal()"><Github/><span>{{author}}</span></button>
  </nav>
  <dialog ref="about" aria-label="关于 Toolbox" class="about-project">
    <header><h2><img :src="toolboxIcon" width="32" alt="">Toolbox</h2>
      <button aria-label="关闭" @click="about?.close()"><X/></button></header>
    <p>作者 {{author}}</p>
    <div class="project-address">{{githubUrl}}</div>
    <footer><span role="status">{{linkMessage}}</span><div class="actions">
      <button class="outline" @click="projectLink(true)"><Copy/>复制地址</button>
      <button class="primary" @click="projectLink(false)"><Github/>打开 GitHub</button>
    </div></footer>
  </dialog>
  <dialog ref="menu" class="rail-menu" aria-label="侧栏快捷操作" @click="menu?.close()">
    <template v-if="selected">
      <button @click="router.push('/plugin/'+selected.id)"><ArrowUpRight/>打开<kbd>⌘ / Ctrl {{pinned.indexOf(selected)+1}}</kbd></button>
      <button @click="toggle(store.layout.unpinned,selected.id)"><PinOff/>取消固定</button>
      <button @click="store.manageRequested=true;router.push('/')"><SlidersHorizontal/>管理插件</button>
    </template>
  </dialog>
  <div v-if="tip" role="tooltip" class="rail-tip" :style="{left:tip.left+'px', top:tip.top+'px'}">{{tip.label}}</div>
  <main class="stage">
    <div v-if="!store.ready" class="unavailable">
      <h2>插件列表加载失败</h2><p>{{store.error}}</p><button @click="store.load()">重试</button>
    </div>
    <RouterView v-else v-slot="{ Component }">
      <KeepAlive><component :is="Component" :visible="visible" /></KeepAlive>
    </RouterView>
    <Notice v-if="store.ready && store.error" error class="notice" @close="store.error=''">{{store.error}}</Notice>
  </main>
  <dialog ref="exitDialog" aria-labelledby="exit-title" role="alertdialog">
    <h3 id="exit-title">暂时无法退出 Toolbox</h3>
    <p>{{exitMessage}}</p>
    <div class="actions"><button class="primary" autofocus @click="exitDialog?.close()">知道了</button></div>
  </dialog>
  <dialog ref="settings" aria-label="Toolbox 设置">
    <header><h2>Toolbox 设置</h2><button aria-label="关闭" @click="settings?.close()"><X/></button></header>
    <p>⌘ / Ctrl + 0 回到首页，⌘ / Ctrl + 1–9 打开对应的侧栏插件。拖动图标可排序，右键可取消固定。</p>
    <div class="line"><strong>外观</strong>
      <div class="segmented">
        <button v-for="t in themes" :key="t.id" :aria-pressed="store.layout.theme===t.id" @click="store.layout.theme=t.id">
          <component :is="t.icon" />{{t.name}}
        </button>
      </div>
    </div>
    <div class="line"><strong>软件更新</strong>
      <button class="outline" @click="settings?.close(); router.push('/updates')">更新中心与偏好</button>
    </div>
    <div class="line"><div><strong>登录时启动 Toolbox</strong>
      <p v-if="startup">{{ startup.tray ? '关闭窗口后继续在后台运行，可从托盘退出。' : '托盘不可用，关闭窗口将退出应用。' }}</p></div>
      <button role="switch" aria-label="登录时启动 Toolbox" :aria-checked="!!startup?.autostart"
        :disabled="pending || !startup" @click="sync(!startup?.autostart)"/>
    </div>
    <div v-if="failure" role="alert" class="line"><p class="error info">{{failure}}</p>
      <button class="outline" :disabled="pending" @click="sync()">重新读取</button>
    </div>
  </dialog>
</template>
