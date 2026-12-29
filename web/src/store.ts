import { ClipboardList,Package } from 'lucide-vue-next'
import { defineAsyncComponent, computed, ref, shallowReactive, watch } from 'vue'
import { defineStore } from 'pinia'
import { applyStatus, runtime, tasks } from './activity'
import { host, metrics, type RuntimeStatus, type Plugin, type PluginUI } from './api'

const modules = import.meta.glob<PluginUI>('../plugins/*/index.ts', {eager:true, import:'default'})
const webTool:PluginUI={icon:Package,page:defineAsyncComponent(()=>import('./WebTool.vue')),widgets:[]}
const optionalView=defineAsyncComponent(()=>import('./OptionalView.vue'))
const optionalUI:PluginUI={icon:ClipboardList,page:optionalView,widgets:[{id:'summary',name:'剪贴板概览',icon:ClipboardList,component:optionalView}]}
export const pluginIcon = (id:string) => id==='clipboard'?ClipboardList:modules['../plugins/' + id + '/index.ts']?.icon
export const ui = (plugin: Plugin) => plugin.optional ? optionalUI : plugin.external ? webTool : modules['../plugins/' + plugin.entry + '/index.ts']
export function reason(p: Plugin) {
  if (!p.entry && !p.external) return '待迁入'
  if (!p.available) return '平台不支持'
  if (!ui(p)) return '页面未安装'
  if (p.error) return '启动失败'
  if (!p.enabled) return '已停用'
  return p.started ? '已启用' : '按需启动'
}

interface Layout {
  order: string[]
  unpinned: string[]
  widgets: string[]
  wide: string[]
  theme: 'light' | 'dark' | 'system'
}

const key = 'toolbox.layout.v1'
function readLayout(): Layout {
  const defaults: Layout = {order:[], unpinned:[], widgets:[], wide:[], theme:'system'}
  try {
    const saved = JSON.parse(localStorage.getItem(key) || '{}')
    for (const name of ['order','unpinned','widgets','wide'] as const) {
      if (Array.isArray(saved[name])) defaults[name] = [...new Set<string>(saved[name].filter((v: unknown) => typeof v === 'string'))]
    }
    if (['system','light','dark'].includes(saved.theme)) defaults.theme = saved.theme
  } catch { /* Fall back to the defaults on corrupt local preferences. */ }
  return defaults
}

export function toggle(list: string[], id: string) {
  const pos = list.indexOf(id)
  if (pos < 0) list.push(id)
  else list.splice(pos, 1)
}
export function move(list: string[], id: string, by: number) {
  const index = list.indexOf(id)
  if (index < 0 || index + by < 0 || index + by >= list.length) return
  list.splice(index, 1)
  list.splice(index + by, 0, id)
}

function inOrder<T>(keys: string[], items: T[], key: (item:T) => string) {
  const byKey = new Map(items.map(item => [key(item), item]))
  return keys.filter(id => byKey.has(id)).map(id => byKey.get(id)!)
}

export const useToolbox = defineStore('toolbox', () => {
  const plugins = ref<Plugin[]>([])
  const layout = ref(readLayout())
  const error = ref('')
  const loaded = ref<string[]>([])
  const warm = ref<string[]>([])
  const manageRequested = ref(false)
  function sleep(id:string) {
    warm.value = warm.value.filter(key => key !== id)
  }
  function touch(id:string) {
    // Foreground and at most two recently visited workspaces.
    warm.value = [...warm.value.filter(key => key !== id),id].slice(-3)
  }
  function releasable(id:string) {
    return loaded.value.includes(id) && !tasks.value[id] && !metrics[id]?.pending
  }
  function unload(id:string) {
    sleep(id)
    loaded.value = loaded.value.filter(key => key !== id)
  }
  function release(id:string) {
    if (releasable(id)) unload(id)
  }
  let revision = 0
  function update(snapshot:Record<string, RuntimeStatus>) {
    revision++
    applyStatus(snapshot)
  }
  async function refreshStatus() {
    const ticket = revision
    const snapshot = await host<Record<string, RuntimeStatus>>('runtime_status')
    if (ticket === revision) update(snapshot)
  }
  const busy = ref(false)
  const ready = ref(false)
  const opening = shallowReactive(new Map<string, Promise<boolean>>())
  const ordered = computed(() => inOrder(layout.value.order, plugins.value, p => p.id))
  const enabled = computed(() => ordered.value.filter(p => p.available && p.enabled && ui(p)))
  const widgets = computed(() => enabled.value.flatMap(plugin => ui(plugin).widgets.map(widget => ({
    ...widget, plugin, key:plugin.id + '/' + widget.id,
  }))))
  const selected = computed(() => inOrder(layout.value.widgets, widgets.value, w => w.key))
  function moveWidget(index: number, by: number) {
    // Disabled plugins keep their slots, but moving skips invisible widgets.
    const from = selected.value[index], to = selected.value[index + by]
    if (!from || !to) return
    const keys = layout.value.widgets
    const a = keys.indexOf(from.key), b = keys.indexOf(to.key)
    keys[a] = to.key
    keys[b] = from.key
  }
  watch(layout, value => {
    try { localStorage.setItem(key, JSON.stringify(value)) }
    catch { error.value = '无法保存本机布局' }
  }, {deep:true})

  const packageJob=ref('')
  async function managePackage(request:{id:string,action:string,installedVersion:string|null,targetVersion?:string,hash?:string,private?:boolean,purge?:boolean}){
    if(packageJob.value) throw new Error('已有插件操作正在进行')
    packageJob.value=request.id
    try {
      await host('manage_package',{request})
      unload(request.id)
      const next=await host<Plugin[]>('list_plugins')
      const row=next.find(p=>p.external && p.id===request.id)
      plugins.value=plugins.value.filter(p=>p.id!==request.id)
      delete runtime[request.id]
      if(row){
        if(row.status) runtime[row.id]=row.status
        plugins.value.push(row)
        if(!layout.value.order.includes(row.id))layout.value.order.push(row.id)
      } else {
        layout.value.order=layout.value.order.filter(id=>id!==request.id)
        layout.value.unpinned=layout.value.unpinned.filter(id=>id!==request.id)
      }
    } finally {packageJob.value=''}
  }
  async function load() {
    try {
      error.value = ''
      const ticket = revision
      plugins.value = await host<Plugin[]>('list_plugins')
      if (ticket === revision) update(Object.fromEntries(plugins.value.flatMap(p => p.status ? [[p.id,p.status]] : [])))
      const ids = new Set(plugins.value.map(p => p.id))
      const order = layout.value.order
      const next = [...order.filter(id => ids.delete(id)), ...ids]
      if (order.length !== next.length || next.some((id,i) => order[i] !== id)) layout.value.order = next
      ready.value = true
    } catch (e) { error.value = String(e) }
  }
  async function start(plugin: Plugin) {
    try {
      await host('open_plugin', {id:plugin.id})
      if (error.value === plugin.error) error.value = ''
      plugin.started = true
      plugin.error = null
      return true
    } catch (e) {
      error.value = plugin.error = String(e)
      return false
    } finally { opening.delete(plugin.id) }
  }
  function open(id: string) {
    const plugin = enabled.value.find(p => p.id === id)
    if (!plugin || busy.value || packageJob.value===id) return false
    if (plugin.external && !plugin.optional) { plugin.started=true; return true }
    if (plugin.started && !plugin.optional) return true
    const pending = opening.get(id)
    if (pending) return pending
    const request = start(plugin)
    opening.set(id, request)
    return request
  }
  async function configure(p: Plugin, enabled: boolean, startup: boolean) {
    if (busy.value || opening.has(p.id)) return
    busy.value = true
    try {
      if(p.external) {
        await host('manage_package',{request:{action:enabled?'enable':'disable',id:p.id,installedVersion:p.version,...(p.optional?{startup}:{})}})
        if(p.optional) Object.assign(p,(await host<Plugin[]>('list_plugins')).find(x=>x.id===p.id))
      }
      else await host('configure_plugin', {id:p.id, enabled, startup})
      Object.assign(p, {enabled, startup})
      if (!enabled) {
        if (error.value === p.error) error.value = ''
        p.started = false
        p.error = null
        unload(p.id)
        revision++
        delete runtime[p.id]
      }
    } finally { busy.value = false }
  }
  return {packageJob, unload, managePackage, warm, touch, sleep, release, releasable, manageRequested, update, refreshStatus, layout, plugins, ordered, enabled, widgets, selected, moveWidget, error, busy, opening, loaded, ready, load, open, configure}
})
