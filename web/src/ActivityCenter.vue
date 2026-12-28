<script setup lang="ts">
import {computed, ref, onDeactivated} from 'vue'
import {useRoute} from 'vue-router'
import {Activity, Box, CheckCheck, Copy, ListChecks, RefreshCw, ArrowUpRight, History, Moon} from 'lucide-vue-next'
import {history, runtime, tasks} from './activity'
import {metrics, type Plugin} from './api'
import {useToolbox, ui} from './store'
import ConfirmDialog from './ConfirmDialog.vue'
import PluginBadge from './PluginBadge.vue'
import Notice from './Notice.vue'

defineProps<{visible:boolean}>()
const store = useToolbox()
const route = useRoute()
const diagnostics = ref(false)
const pending = ref(false)
const message = ref('')
const failure = ref(false)
const releasing = ref<Plugin>()
onDeactivated(()=>{message.value='';releasing.value=undefined})
const active = computed(()=>store.enabled.filter(p=>tasks.value[p.id]))
const services = computed(()=>store.enabled.filter(p=>runtime[p.id]?.state==='running' && !tasks.value[p.id]))
const attention = computed(()=>store.enabled.filter(p=>p.error || runtime[p.id]?.state==='error'))
const count = computed(()=>Object.values(metrics).reduce((n,m)=>n+m.calls,0))
const failures = computed(()=>Object.values(metrics).reduce((n,m)=>n+m.failures,0))
function phase(id:string) {
  return !store.loaded.includes(id)?'未加载':store.warm.includes(id)?'已缓存':'已休眠'
}
function average(id:string) {
  const m = metrics[id]
  return m?.calls ? Math.round(m.elapsed/m.calls)+' ms' : '—'
}
async function perform(action:()=>Promise<unknown>,success='') {
  if (pending.value) return
  pending.value=true
  message.value=''
  failure.value=false
  try { await action(); message.value=success }
  catch { failure.value=true; message.value='操作未完成，请检查桌面连接或系统权限后重试。' }
  finally {pending.value=false}
}
function copy() {
  // Explicit allowlist. Omit raw status details, arguments, paths and account data.
  const report = store.ordered.map(p=>({
    id:p.id, version:p.version, enabled:p.enabled, startup:p.startup,
    state:p.error?'error':runtime[p.id]?.state ?? (p.started?'idle':'stopped'),
    workspace:phase(p.id), calls:metrics[p.id]?.calls??0, failures:metrics[p.id]?.failures??0, average:average(p.id)
  }))
  perform(()=>navigator.clipboard.writeText(JSON.stringify(report,null,2)),'已复制诊断摘要，仅包含插件版本、状态和调用统计。')
}
function release() {
  if (releasing.value) store.release(releasing.value.id)
  releasing.value=undefined
}
const name = (id:string) => store.plugins.find(p=>p.id===id)?.name ?? id
</script>

<template>
  <div v-if="route.name==='activity'" class="home center">
    <div class="canvas">
      <header class="page-title">
        <h1>任务中心</h1>
        <div class="segmented">
          <button :aria-pressed="!diagnostics" @click="diagnostics=false"><ListChecks/>任务</button>
          <button :aria-pressed="diagnostics" @click="diagnostics=true"><Activity/>运行诊断</button>
        </div>
      </header>
      <Notice v-if="message" class="center-message" :error="failure" @close="message=''">{{message}}</Notice>
      <template v-if="!diagnostics">
        <section>
          <header><h2>正在执行 <small>{{active.length}}</small></h2></header>
          <div class="center-panel">
            <div v-if="!active.length" class="quiet"><CheckCheck/>当前没有正在执行的任务</div>
            <div v-for="p in active" :key="p.id" class="line" :data-id="p.id">
              <span class="app-icon"><component :is="ui(p).icon"/></span>
              <div class="info"><strong>{{p.name}}</strong><p>{{tasks[p.id].label}}</p></div>
              <template v-if="tasks[p.id].percent!=null"><progress :value="tasks[p.id].percent" max="100"/>{{tasks[p.id].percent}}%</template>
              <button class="outline" v-if="tasks[p.id].cancel" :disabled="pending" @click="perform(tasks[p.id].cancel!)">取消任务</button>
              <RouterLink :to="'/plugin/'+p.id">查看<ArrowUpRight/></RouterLink>
            </div>
          </div>
        </section>
        <section v-if="services.length || attention.length">
          <header><h2>后台服务</h2></header>
          <div class="center-panel">
            <div class="line" v-for="p in [...attention,...services]" :key="p.id" :data-id="p.id">
              <span class="app-icon"><component :is="ui(p).icon"/></span>
              <div class="info"><strong>{{p.name}}</strong><p>{{runtime[p.id]?.detail}}</p></div>
              <PluginBadge :plugin="p"/><RouterLink :to="'/plugin/'+p.id">查看<ArrowUpRight/></RouterLink>
            </div>
          </div>
        </section>
        <section>
          <header><h2>最近结束 <small>{{history.length}}</small></h2>
            <button class="subtle" :disabled="!history.length" @click="history=[]">清空记录</button>
          </header>
          <div class="center-panel">
            <div class="quiet" v-if="!history.length"><History/>本次会话尚无记录</div>
            <div class="line record" v-for="(item,i) in history" :key="i">
              <strong class="info">{{name(item.id)}}</strong>
              <span>耗时 {{Math.max(0.1,(item.end-item.start)/1000).toFixed(1)}} 秒</span>
              <time>{{new Date(item.end).toLocaleTimeString()}}</time>
            </div>
          </div>
          <p class="caption">仅保留本次会话最近 50 条记录，执行结果请在各插件中查看。</p>
        </section>
      </template>
      <template v-else>
        <header>
          <h2>插件运行状态</h2>
          <div class="tools">
            <button class="outline" :disabled="pending" @click="perform(store.refreshStatus,'已更新运行状态')"><RefreshCw/>刷新状态</button>
            <button class="primary" :disabled="pending" @click="copy"><Copy/>复制诊断摘要</button>
          </div>
        </header>
        <div class="center-panel">
          <div class="metrics">
            <div><p>已启动插件</p><b>{{store.plugins.filter(p=>p.started).length}} / {{store.plugins.length}}</b></div>
            <div><p>已休眠页面</p><b>{{store.loaded.length-store.warm.length}}</b></div>
            <div><p>本次 IPC 调用</p><b>{{count}}</b></div>
            <div><p>调用失败</p><b :class="{error:failures}">{{failures}}</b></div>
          </div>
          <div class="diagnostic line subtle"><span>插件 / 版本</span><span>运行状态</span><span>页面</span><span>调用 / 失败</span><span>平均耗时</span><span>页面管理</span></div>
          <div v-for="p in store.ordered" :key="p.id" class="diagnostic line" :data-id="p.id">
            <div class="tools"><span class="app-icon"><component :is="ui(p)?.icon || Box"/></span>
              <div><strong>{{p.name}}</strong><p>v{{p.version}}</p></div>
            </div>
            <PluginBadge :plugin="p"/><span>{{phase(p.id)}}</span>
            <span>{{metrics[p.id]?.calls??0}} / {{metrics[p.id]?.failures??0}}</span><span>{{average(p.id)}}</span>
            <div class="tools">
              <button :aria-label="'休眠 '+p.name" title="休眠并保留草稿" :disabled="!store.warm.includes(p.id)" @click="store.sleep(p.id)"><Moon/></button>
              <button :aria-label="'释放 '+p.name" class="outline" :disabled="!store.releasable(p.id)" @click="releasing=p">释放</button>
            </div>
          </div>
        </div>
        <p class="caption">休眠会保留草稿，释放页面会丢弃未保存的内容。两项操作均保留后台服务。调用总数包含宿主，耗时包含任务执行时间。</p>
      </template>
    </div>
    <ConfirmDialog :open="!!releasing" :title="'释放 '+(releasing?.name??'')+' 页面？'" action="确认释放" danger
      :disabled="!releasing || !store.releasable(releasing.id)" @cancel="releasing=undefined" @confirm="release">
      <p>未保存的表单、选择和页面缓存将被丢弃。已保存的配置和后台服务会保留。</p>
    </ConfirmDialog>
  </div>
</template>

<style scoped>
.center section+section{margin-top:28px}
.center-panel,.center-message{padding:0 22px;background:var(--surface);border:1px solid var(--border);border-radius:16px;box-shadow:var(--shadow)}
.center-message,.quiet{display:flex;align-items:center;gap:10px}
.center-message{justify-content:space-between;padding-block:6px;margin-bottom:16px}
.quiet{justify-content:center;min-height:110px;color:var(--muted)}
.quiet svg{width:22px;height:22px}
.center-panel>.line:first-child{border:none}
.center-panel a{color:var(--accent)}
.record{padding:12px 0;font-size:13px}
.record span,.record time{color:var(--muted);min-width:112px;text-align:right}
.caption{margin-top:14px;line-height:1.8}
.metrics{padding:22px 0}
.metrics>div{flex:1}
.metrics b{font-size:24px;font-weight:600}
.diagnostic{display:grid;grid-template-columns:2.1fr 1fr 1fr 1fr 1fr 104px;font-size:13px;font-variant-numeric:tabular-nums}
.diagnostic .tools{justify-content:flex-start}
.diagnostic .outline{padding:5px 10px}
.diagnostic.subtle{padding-block:12px;font-size:12px}
</style>
