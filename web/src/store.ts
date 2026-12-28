import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { host, type Plugin, type PluginUI } from './api'

const modules = import.meta.glob<PluginUI>('../plugins/*/index.ts', {eager:true, import:'default'})
export const ui = (plugin: Plugin) => modules['../plugins/' + plugin.entry + '/index.ts']
export function reason(p: Plugin) {
  if (!p.entry) return '待迁入'
  if (!p.available) return '平台不支持'
  if (!ui(p)) return '页面未安装'
  if (p.error) return '启动失败'
  if (!p.enabled) return '已停用'
  return '已启用'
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

export const useToolbox = defineStore('toolbox', () => {
  const plugins = ref<Plugin[]>([])
  const layout = ref(readLayout())
  const error = ref('')
  const loaded = ref<string[]>([])
  const busy = ref(false)
  const ready = ref(false)
  const ordered = computed(() => layout.value.order.flatMap(id => plugins.value.filter(p => p.id === id)))
  const enabled = computed(() => ordered.value.filter(p => p.available && p.enabled && ui(p)))
  const widgets = computed(() => enabled.value.flatMap(plugin => ui(plugin).widgets.map(widget => ({
    ...widget, plugin, key:plugin.id + '/' + widget.id,
  }))))
  const selected = computed(() => layout.value.widgets.flatMap(key => widgets.value.filter(w => w.key === key)))
  watch(layout, value => {
    try { localStorage.setItem(key, JSON.stringify(value)) }
    catch { error.value = '无法保存本机布局' }
  }, {deep:true})

  async function load() {
    try {
      error.value = ''
      plugins.value = await host<Plugin[]>('list_plugins')
      const ids = plugins.value.map(p => p.id)
      layout.value.order = [...new Set([...layout.value.order.filter(id => ids.includes(id)), ...ids])]
      ready.value = true
    } catch (e) { error.value = String(e) }
  }
  async function open(id: string) {
    const plugin = enabled.value.find(p => p.id === id)
    if (!plugin || busy.value) return false
    try {
      if (!plugin.started) await host('open_plugin', {id})
      plugin.started = true
      plugin.error = null
      if (!loaded.value.includes(id)) loaded.value.push(id)
      return true
    } catch (e) {
      error.value = plugin.error = String(e)
      return false
    }
  }
  async function configure(p: Plugin, enabled: boolean, startup: boolean) {
    if (busy.value) return
    busy.value = true
    try {
      await host('configure_plugin', {id:p.id, enabled, startup})
      Object.assign(p, {enabled, startup})
      if (!enabled) {
        p.started = false
        p.error = null
        loaded.value = loaded.value.filter(id => id !== p.id)
      }
    } finally { busy.value = false }
  }
  return {layout, plugins, ordered, enabled, widgets, selected, error, busy, loaded, ready, load, open, configure}
})
