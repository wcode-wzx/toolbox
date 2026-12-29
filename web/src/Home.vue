<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import PluginBadge from './PluginBadge.vue'
import {useReorder} from './reorder'
import { author, githubUrl, openGithub } from './github'
import { GripVertical, ArrowDown, ArrowUp, ArrowUpRight, Check, ChevronsLeftRight, LayoutGrid, PanelsTopLeft,
  Pin, PinOff, Plus, SlidersHorizontal, X, Box, Laptop, PencilLine } from 'lucide-vue-next'
import { useRoute, useRouter } from 'vue-router'
import { move, pluginIcon, toggle, ui, useToolbox } from './store'
import type { Plugin } from './api'

defineProps<{visible:boolean}>()
const router = useRouter()
const route = useRoute()
const store = useToolbox()
const dialog = ref<HTMLDialogElement>()
const plugins = useReorder(()=>store.layout.order)
const widgets = useReorder(()=>store.layout.widgets,()=>store.selected.map(w=>w.key))
watch([()=>store.manageRequested,()=>route.name],async ([requested,name])=>{
  if (!requested || name!=='home') return
  await nextTick()
  store.manageRequested=false
  show(true)
},{immediate:true,flush:'post'})
const managing = ref(false)
const editing = ref(false)
watch(() => store.selected.length, count => { if (!count) editing.value = false })
const disabling = ref<Plugin>()
const cancelButton = ref<HTMLButtonElement>()
const error = ref('')
const platform: Record<string,string> = {macos:'macOS', windows:'Windows', linux:'Linux'}
const icon = (p: Plugin) => ui(p)?.icon ?? pluginIcon(p.id) ?? Box
const pinned = (p:Plugin) => !store.layout.unpinned.includes(p.id)
const available = computed(() => store.widgets.filter(w => !store.layout.widgets.includes(w.key)))
function show(manage:boolean) {
  managing.value = manage
  error.value = ''
  disabling.value = undefined
  dialog.value?.showModal()
}
function confirmDisable(p:Plugin) {
  error.value = ''
  disabling.value = p
  nextTick(() => cancelButton.value?.focus())
}
function cancel() {
  if (store.busy) return
  if (!disabling.value) return dialog.value?.close()
  const id = disabling.value.id
  disabling.value = undefined
  error.value = ''
  nextTick(() => dialog.value?.querySelector<HTMLButtonElement>('[data-id="'+CSS.escape(id)+'"] [role=switch]')?.focus())
}
async function change(p: Plugin, enabled:boolean, startup:boolean) {
  error.value = ''
  try {
    await store.configure(p,enabled,startup)
    if (disabling.value) cancel()
  } catch(e) {
    if (dialog.value?.open) error.value = String(e)
    else store.error = String(e)
  }
}
function updateStartup(p: Plugin, event: Event) {
  const input = event.target as HTMLInputElement
  input.checked = p.startup
  change(p,p.enabled,!p.startup)
}
function open(p: Plugin) {
  if (p.available && ui(p)) {
    if (p.enabled) router.push('/plugin/'+p.id)
    else change(p,true,p.startup)
  }
}
</script>

<template>
  <div class="home" @keydown.esc="!dialog?.open && (editing=false)">
    <div class="canvas dashboard">
      <header class="page-title"><h1>首页</h1></header>
      <section class="widgets">
        <header>
          <h2>小组件</h2>
          <div class="tools">
            <button v-if="store.selected.length" class="subtle" :aria-pressed="editing" @click="editing=!editing">
              <Check v-if="editing"/><PencilLine v-else/>{{editing?'完成':'编辑布局'}}
            </button>
            <button v-if="store.selected.length && available.length" class="outline" @click="show(false)"><Plus/>添加小组件</button>
          </div>
        </header>
        <div v-if="!store.selected.length" class="empty">
          <div class="tiles"><PanelsTopLeft /><LayoutGrid /></div>
          <div><strong>{{available.length ? '添加常用小组件' : '暂无可用小组件'}}</strong>
            <p>{{available.length ? '在首页查看你关心的插件信息' : '启用提供小组件的插件后，即可在这里添加'}}</p>
          </div>
          <button v-if="available.length" class="primary" @click="show(false)"><Plus/>添加小组件</button>
        </div>
        <div v-else class="widget-grid">
          <article v-for="(w,i) in store.selected" :key="w.key" class="widget" :data-widget="w.key"
            :draggable="editing" v-on="editing?widgets.events(w.key):{}"
            :class="{wide:store.layout.wide.includes(w.key),'drop-target':widgets.target.value===w.key}">
            <header>
              <button :disabled="store.busy || store.opening.has(w.plugin.id)" @click="open(w.plugin)"><component :is="w.icon"/>{{w.name}}</button>
              <div v-if="editing" class="tools">
                <GripVertical class="grip" aria-label="拖动排序"/>
                <button title="前移" :disabled="!i" @click="store.moveWidget(i,-1)"><ArrowUp/></button>
                <button title="后移" :disabled="i===store.selected.length-1" @click="store.moveWidget(i,1)"><ArrowDown/></button>
                <button title="切换宽度" :aria-pressed="store.layout.wide.includes(w.key)" @click="toggle(store.layout.wide,w.key)"><ChevronsLeftRight/></button>
                <button title="移除" @click="toggle(store.layout.widgets,w.key)"><X/></button>
              </div>
              <span v-else>{{w.plugin.name}}</span>
            </header>
            <component :is="w.component" v-bind="w.plugin.optional?{plugin:w.plugin}:{}" :kind="w.id" :visible="visible && route.name==='home'" :started="w.plugin.started"/>
          </article>
        </div>
      </section>
      <section>
        <header>
          <h2>我的插件 <small>{{ store.ordered.length }}</small></h2>
          <button class="outline" @click="show(true)"><SlidersHorizontal/>管理插件</button>
        </header>
        <div class="cards">
          <article v-for="p in store.ordered" :key="p.id" class="card" :data-id="p.id">
            <div class="card-top">
              <span class="app-icon"><component :is="icon(p)" /></span>
              <h3>{{p.name}}</h3>
              <button v-if="p.available && p.enabled" :aria-label="(pinned(p)?'取消固定 ':'固定 ')+p.name"
                :title="pinned(p)?'取消固定到侧栏':'固定到侧栏'" :aria-pressed="pinned(p)"
                @click="toggle(store.layout.unpinned, p.id)"><Pin v-if="pinned(p)"/><PinOff v-else/></button>
            </div>
            <p>{{p.description}}</p>
            <footer>
              <PluginBadge :plugin="p"/>
              <span>v{{p.version}}</span>
              <button v-if="p.available && ui(p)" class="launch" :class="{expanded:p.enabled}" :aria-label="(p.enabled ? (p.error?'重试打开 ':'打开 ') : '启用 ')+p.name"
                :aria-busy="store.opening.has(p.id)" :disabled="store.busy || store.opening.has(p.id)"
                @click="open(p)">{{store.opening.has(p.id)?'启动中…':p.enabled?(p.error?'重试':'打开'):'启用'}}<ArrowUpRight v-if="p.enabled && !store.opening.has(p.id)"/></button>
              <span v-else class="platform"><Laptop/>{{ p.platforms.map(k => platform[k]).join(' / ') }}</span>
            </footer>
            <p v-if="p.error" class="error">{{p.error}}</p>
          </article>
        </div>
      </section>
      <footer class="project-footer">
        <span>作者 {{author}}</span><span aria-hidden="true">·</span>
        <button @click="openGithub().catch(e=>store.error=String(e))">{{githubUrl}}<ArrowUpRight/></button>
      </footer>
    </div>
    <dialog ref="dialog" :aria-label="managing?'管理插件':'添加小组件'" @cancel.prevent="cancel">
      <header><h2>{{managing?'管理插件':'添加小组件'}}</h2><button :disabled="store.busy" aria-label="关闭" @click="cancel"><X/></button></header>
      <template v-if="disabling">
        <h3>停用 {{disabling.name}}？</h3>
        <p>将停止该插件的后台服务，未保存的表单会丢失。已保存的配置和小组件布局会保留。</p>
        <div class="actions">
          <button ref="cancelButton" class="outline" :disabled="store.busy" @click="cancel">取消</button>
          <button class="danger" :disabled="store.busy" @click="change(disabling,false,disabling.startup)">确认停用</button>
        </div>
      </template>
      <template v-else-if="managing">
        <div class="line" v-for="(p,i) in store.ordered" :key="p.id" :data-id="p.id"
          :draggable="!store.busy" v-on="plugins.events(p.id)" :class="{'drop-target':plugins.target.value===p.id}">
          <GripVertical class="grip" aria-label="拖动排序"/>
          <span class="app-icon"><component :is="icon(p)"/></span>
          <div class="info"><strong>{{p.name}}</strong>
            <label v-if="p.available && p.background">
              <input type="checkbox" :checked="p.startup" :disabled="!p.enabled || store.busy || store.opening.has(p.id)"
                @change="updateStartup(p,$event)">随 Toolbox 启动
            </label>
            <PluginBadge v-else :plugin="p"/>
          </div>
          <button title="上移" :disabled="!i" @click="move(store.layout.order,p.id,-1)"><ArrowUp/></button>
          <button title="下移" :disabled="i===store.ordered.length-1" @click="move(store.layout.order,p.id,1)"><ArrowDown/></button>
          <button :disabled="!p.enabled" :title="pinned(p)?'取消固定':'固定到侧栏'" @click="toggle(store.layout.unpinned,p.id)">
            <PinOff v-if="!pinned(p)"/><Pin v-else/>
          </button>
          <button role="switch" :aria-label="p.name" :aria-checked="p.enabled" :disabled="!p.available || !ui(p) || store.busy || store.opening.has(p.id)"
            @click="p.enabled ? confirmDisable(p) : change(p,true,p.startup)"/>
        </div>
      </template>
      <template v-else>
        <div class="line" v-for="w in store.widgets" :key="w.key">
          <component :is="w.icon"/><div class="info"><strong>{{w.name}}</strong><p>{{w.plugin.name}}</p></div>
          <button class="outline" :aria-pressed="store.layout.widgets.includes(w.key)" @click="toggle(store.layout.widgets,w.key)">
            <template v-if="store.layout.widgets.includes(w.key)"><Check/>已添加</template><template v-else><Plus/>添加</template>
          </button>
        </div>
        <div class="actions"><button class="primary" @click="dialog?.close()">完成</button></div>
      </template>
      <p v-if="error" class="error" role="alert">{{error}}</p>
    </dialog>
  </div>
</template>
