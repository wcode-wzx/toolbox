<script setup lang="ts">
import { computed, nextTick, onMounted, ref, shallowRef } from 'vue'
import { useRouter } from 'vue-router'
import { ArrowUpRight, BadgeCheck, ChevronRight, Github, Package, RefreshCw, Search, ShieldCheck, X } from 'lucide-vue-next'
import { native, useUpdates } from './updates'
import { host } from './api'
import { openGithub } from './github'
import { pluginIcon, ui, useToolbox } from './store'

defineProps<{visible:boolean}>()
type Mode = 'local' | 'public' | 'private'
interface Listing {
  id:string
  name:string
  description:string
  category:string
  version:string
  repository:string
  official:boolean
  optional?:boolean
  runtime:'builtin'|'web'|'native'
  apiVersion:number
  minHostVersion:string
  background:boolean
  platforms:string[]
  capabilities:string[]
  permissions:string[]
  addedPermissions:string[]
  widgets:{id:string,name:string}[]
  release?:{tag:string, assets:{platform:string,arch:string,name:string,size:number,sha256:string}[]}
  installedVersion:string|null
  previousVersion?:string
  packageHash?:string
  offlineOnly?:boolean
  update:boolean
  incompatibility:string|null
}
interface Catalog {
  source:'bundled'|'cache'|'github'
  checkedAt:number|null
  warning:string|null
  entries:Listing[]
}
const sourceNames={bundled:'内置索引',cache:'本地缓存',github:'GitHub 索引'}
const platforms:Record<string,string>={macos:'macOS',windows:'Windows',linux:'Linux'}
const isMac=/Mac/.test(navigator.platform)
const store=useToolbox()
const router=useRouter()
const catalog=shallowRef<Catalog>()
const busy=ref(false)
const failure=ref('')
const query=ref('')
const filter=ref('全部')
const category=ref('')
const detail=ref<HTMLDialogElement>()
const selected=ref('')
const actionError=ref('')
async function importSigned(){
  if(busy.value || store.packageJob)return
  failure.value=''
  busy.value=true
  let imported=false
  try {imported=await host<boolean>('import_optional')}
  catch(e){failure.value=String(e)}
  finally {busy.value=false}
  if(imported){
    reset()
    await load('local')
    if(catalog.value?.entries.some(p=>p.optional))await show('clipboard')
  }
}
const privateDownload=ref(false)
const purge=ref(false)
const operationNames={install:'安装',update:'更新',rollback:'回滚',uninstall:'卸载'}
type Operation=keyof typeof operationNames
const confirm=ref<Operation>()
const message=ref('')
async function apply(){
  const p=item.value
  const action=confirm.value
  if(!action||!p||store.packageJob)return
  actionError.value=''
  message.value=''
  try {
    await store.managePackage({action,id:p.id,installedVersion:p.installedVersion,targetVersion:p.version,
      hash:p.packageHash,private:privateDownload.value,...(p.optional?{purge:action==='uninstall' && purge.value}:{})})
    confirm.value=undefined
    message.value=p.name+' 已'+operationNames[action]
    await load('local')
  } catch(e){actionError.value=String(e)}
}
function ask(action:Operation){
  actionError.value=''
  message.value=''
  purge.value=false
  confirm.value=action
  nextTick(()=>detail.value?.querySelector<HTMLButtonElement>('.cancel-action')?.focus())
}
const local=computed(()=>new Map(store.plugins.map(p=>[p.id,p])))
const installed=(id:string)=>local.value.get(id)
const updates=useUpdates()
const list=computed(()=>catalog.value?.entries.map(p=>{
  if(!native(p.id))return p
  const version=installed(p.id)?.version??null
  const signed=updates.report?.rows.find(row=>row.id===p.id)
  return {...p,installedVersion:version,runtime:'native' as const,
    version:signed?.target??p.version,
    update:!!version && (signed ? !!signed.target : p.update && p.installedVersion===version)}
}) ?? [])
const categories=computed(()=>[...new Set(list.value.map(item=>item.category))])
const tabs=computed(()=>[
  {name:'全部', count:list.value.length},
  {name:'已安装', count:list.value.filter(p=>p.installedVersion).length},
  {name:'有更新', count:list.value.filter(p=>p.update).length},
  {name:'社区', count:list.value.filter(p=>!p.official).length},
])
const filtered=computed(()=>list.value.filter(p=>
  (filter.value!=='已安装'||p.installedVersion) && (filter.value!=='有更新'||p.update) &&
  (filter.value!=='社区'||!p.official) && (!category.value||category.value===p.category) &&
  [p.name,p.description,p.id,p.category,p.repository].join(' ').toLowerCase().includes(query.value.trim().toLowerCase())))
const item=computed(()=>list.value.find(p=>p.id===selected.value))
const plugin=computed(()=>installed(selected.value))
function icon(id:string){
  const p=installed(id)
  return (p && ui(p)?.icon) ?? pluginIcon(id) ?? Package
}
function reset(){filter.value='全部'; query.value=''; category.value=''}
async function load(mode:Mode){
  if(busy.value||store.packageJob)return
  busy.value=true
  failure.value=''
  try {
    const [catalogResult]=await Promise.all([host<Catalog>('store_catalog',{mode}),updates.check(mode!=='local')])
    catalog.value=catalogResult
    if(mode!=='local' && catalog.value.source==='github')privateDownload.value=mode==='private'
    if(!categories.value.includes(category.value)) category.value=''
    if(!item.value) detail.value?.close()
  } catch(e) {failure.value=String(e)}
  finally {busy.value=false}
}
onMounted(()=>load('local'))
async function show(id:string){
  confirm.value=undefined
  message.value=''
  selected.value=id
  actionError.value=''
  await nextTick()
  detail.value?.showModal()
}
async function visit(p:Listing,release=false){
  try {await openGithub(p.repository,p.official?p.id:undefined,release?p.release?.tag:undefined)}
  catch(e){actionError.value=String(e)}
}
async function launch(){
  const p=plugin.value
  if(!p)return
  try {
    if(!p.enabled)await store.configure(p,true,p.startup)
    if(p.enabled) {
      detail.value?.close()
      await router.push('/plugin/'+p.id)
    }
  } catch(e){actionError.value=String(e)}
}
</script>

<template>
  <section class="home marketplace">
    <div class="canvas">
      <header class="page-title">
        <div><h1>插件商店</h1>
          <p aria-live="polite" class="source">{{catalog ? sourceNames[catalog.source] : busy?'正在加载索引':'索引不可用'}}
            <template v-if="catalog?.checkedAt"> · 上次检查 {{new Date(catalog.checkedAt*1000).toLocaleString('zh-CN',{hour12:false})}}</template>
            <template v-else-if="catalog"> · 仅在手动检查时连接 GitHub</template>
          </p>
        </div>
        <div class="actions">
          <button v-if="isMac" class="outline" :disabled="busy || !!store.packageJob" title="选择官方签名清单 stable.json 和同目录的 ZIP" @click="importSigned"><ShieldCheck/>导入离线包</button>
          <button class="outline" :disabled="busy || !!store.packageJob" title="通过已登录的 GitHub CLI 读取私有仓库" @click="load('private')"><Github/>CLI 检查</button>
          <button class="primary" :disabled="busy || !!store.packageJob" @click="load('public')"><RefreshCw :class="{spin:busy}"/>{{busy?'读取中…':'检查更新'}}</button>
        </div>
      </header>
      <p v-if="message && !item" role="status" class="success">{{message}}</p>
      <p v-if="failure || catalog?.warning"  role="alert" class="warning">{{failure || catalog?.warning}}</p>
      <div class="filters">
        <div class="tabs"><button v-for="t in tabs" :key="t.name" :aria-pressed="filter===t.name" @click="filter=t.name">
          {{t.name}}<small>{{t.count}}</small></button></div>
        <div class="actions">
          <select v-model="category" aria-label="插件分类"><option value="">全部分类</option>
            <option v-for="cat in categories" :key="cat">{{cat}}</option></select>
          <label class="query"><Search/><input v-model="query" type="search" aria-label="搜索商店" placeholder="搜索插件、作者"></label>
        </div>
      </div>
      <div v-if="filtered.length" class="cards">
        <article v-for="p in filtered" :key="p.id" class="card" :data-id="p.id">
          <div class="card-top">
            <span class="app-icon"><component :is="icon(p.id)"/></span>
            <div class="identity"><h3>{{p.name}}</h3><span>{{p.category}} · v{{p.version}}</span></div>
            <span class="origin" :class="{official:p.official}"><BadgeCheck v-if="p.official"/>{{p.official?'官方':'社区'}}</span>
          </div>
          <p>{{p.description}}</p>
          <footer>
            <span class="badge" :class="{update:p.update,live:p.installedVersion&&!p.update&&!p.incompatibility}">
              {{p.update?'有更新':p.incompatibility|| (p.installedVersion?(p.runtime==='builtin'?'已内置':'已安装'):native(p.id)?'可安装':p.release?'已发布':'随主程序提供')}}</span>
            <button class="launch expanded" :disabled="busy" :aria-label="p.name+' 详情'" @click="show(p.id)">详情<ChevronRight/></button>
          </footer>
        </article>
      </div>
      <div v-else-if="!busy" class="empty">
        <h3>{{!catalog?'索引加载失败':query || category?'未找到匹配的插件':filter==='有更新'?'当前索引中没有新版本':'暂无相关插件'}}</h3>
        <button v-if="catalog" class="outline" @click="reset">查看全部</button>
        <button v-else class="outline" @click="load('local')">重试</button>
      </div>
      <p v-if="updates.failure" class="warning">原生更新清单 · {{updates.failure}}</p>
      <p class="note">随附插件在更新中心管理。按需安装的原生插件和 Web 工具可在商店更新、回滚或卸载。</p>
    </div>
    <dialog ref="detail" aria-label="插件详情" @cancel="e=>{if(store.packageJob)e.preventDefault()}" @close="selected='';confirm=undefined">
      <template v-if="item">
        <header :data-id="item.id">
          <span class="app-icon"><component :is="icon(item.id)"/></span>
          <div class="identity"><h2>{{item.name}}</h2><p>{{item.repository}} · {{item.official?'官方':'社区'}}</p></div>
          <button aria-label="关闭" :disabled="!!store.packageJob" @click="detail?.close()"><X/></button>
        </header>
        <p>{{item.description}}</p>
        <dl>
          <dt>本机版本</dt><dd>{{item.installedVersion||'未安装'}} <b v-if="item.update">有更新</b></dd>
          <dt>{{item.offlineOnly?'本地清单':'索引版本'}}</dt><dd>{{item.version}} · {{native(item.id)||item.optional?'独立原生插件':item.runtime==='builtin'?'随 Toolbox 更新':item.runtime}}</dd>
          <dt>兼容要求</dt><dd>Toolbox ≥ {{item.minHostVersion}} · API v{{item.apiVersion}}</dd>
          <dt>系统支持</dt><dd>{{item.platforms.map(os=>platforms[os]).join(' / ')}}</dd>
          <dt>小组件</dt><dd>{{item.widgets.map(w=>w.name).join('、')||'无'}}</dd>
          <dt>后台运行</dt><dd>{{item.background?'支持':'不支持'}}</dd>
        </dl>
        <p v-if="item.incompatibility" class="warning">{{item.incompatibility}}</p>
        <h3><ShieldCheck/>索引声明的权限</h3>
        <p v-for="(cap,i) in item.capabilities" :key="cap" class="permission">{{item.permissions[i]}}
          <b v-if="item.addedPermissions.includes(cap)">新增</b></p>
        <p v-if="!item.capabilities.length">无</p>
        <p v-if="plugin?.available" class="local">本机权限 · {{plugin.capabilities?.join('、')||'无'}}</p>
        <details v-if="item.release"><summary>发布包 · {{item.release.tag}}</summary>
          <p v-for="a in item.release.assets" :key="a.name">{{a.name}} · {{platforms[a.platform]}} / {{a.arch}} · {{a.size}} B<br>SHA-256 {{a.sha256}}</p>
        </details>
        <p v-if="item.offlineOnly" class="warning">当前索引中没有此插件，可离线使用或管理已安装版本。</p>
        <p v-if="message" role="status" class="success">{{message}}</p>
        <p v-if="actionError" role="alert" class="warning">{{actionError}}</p>
        <section v-if="confirm" class="approval">
          <strong>{{operationNames[confirm]}} {{item.name}}</strong>
          <template v-if="confirm==='uninstall'">
            <p>将停止后台服务，删除插件包和回滚版本。</p>
            <label v-if="item.optional"><input type="checkbox" v-model="purge" :disabled="!!store.packageJob"> 同时永久删除本机历史、收藏和设置。取消勾选可在重装后恢复数据。</label>
          </template>
          <p v-else-if="confirm==='rollback'">从 v{{item.installedVersion}} 恢复至 v{{item.previousVersion}}，当前工作区草稿将关闭。</p>
          <template v-else>
            <p>{{item.repository}} · v{{item.version}} · {{item.optional?'官方签名原生程序':'WebAssembly'}}</p>
            <p v-if="item.optional">独立进程以当前用户权限运行。安装后注册全局快捷键，剪贴板记录需在插件内主动开启。更新会重启插件并保留历史和上一版本。</p>
            <p v-else>仅在本机处理输入文本，无法读取本机文件或访问网络。{{confirm==='update'?'更新将关闭此工具的工作区并保留上一个版本。':''}}</p>
            <label><input type="checkbox" v-model="privateDownload" :disabled="!!store.packageJob"> 用 GitHub CLI 下载私有发布包</label>
          </template>
          <div class="actions">
            <button class="cancel-action" :disabled="!!store.packageJob" @click="confirm=undefined;actionError=''">取消</button>
            <button :class="confirm==='uninstall'?'danger':'primary'" :disabled="!!store.packageJob" @click="apply">
              {{store.packageJob?'处理中…':'确认'+operationNames[confirm]}}</button>
          </div>
        </section>
        <footer v-else>
          <button class="outline" @click="visit(item)"><Github/>查看源码</button>
          <button v-if="item.release" class="outline" @click="visit(item,true)">查看发布页<ArrowUpRight/></button>
          <button v-if="native(item.id)" class="outline" @click="detail?.close();router.push('/updates')">{{item.installedVersion?(item.update?'前往更新':'更新中心'):'前往安装'}}</button>
          <button v-if="plugin?.external" class="remove" @click="ask('uninstall')">卸载</button>
          <button v-if="item.previousVersion" class="outline" @click="ask('rollback')">回滚</button>
          <button v-if="plugin?.available && ui(plugin)" class="primary"
            :disabled="store.busy || store.opening.has(plugin.id)" @click="launch">{{plugin.enabled?'打开插件':'启用并打开'}}</button>
          <button v-if="!native(item.id) && item.packageHash && !item.incompatibility && (!item.installedVersion || item.update)"
            class="primary" @click="ask(item.installedVersion?'update':'install')">{{item.installedVersion?'更新':'安装'}}</button>
        </footer>
      </template>
    </dialog>
  </section>
</template>

<style scoped>
.source{margin-top:4px}
.actions{margin:0}
.filters,.tabs,.query,.origin,h3{display:flex;align-items:center}
.filters{justify-content:space-between;gap:12px;margin:26px 0 18px;flex-wrap:wrap}
.tabs{gap:4px}
.tabs button{font-size:13px;padding-inline:11px;color:var(--muted)}
.tabs button[aria-pressed=true]{background:var(--soft);color:var(--accent);font-weight:600}
.tabs small{font:inherit;font-size:12px;opacity:.85}
.query,select{gap:7px;padding:7px 11px;height:35px;border:1px solid var(--border);border-radius:9px;background:var(--surface);font-size:13px}
select,input{color:var(--ink);font-family:inherit}
.query:focus-within{outline:2px solid var(--accent)}
input{border:0;outline:0;background:none;width:150px}
.identity{flex:1;min-width:0;overflow-wrap:anywhere}
.identity span,.origin,.note,.local{font-size:12px;color:var(--muted)}
.origin{gap:3px;align-self:flex-start}
.origin svg{width:15px}
.official{color:var(--accent)}
.note{margin-top:20px}
.update,b{color:var(--warning)}
.warning{background:color-mix(in srgb,var(--warning) 9%,transparent);color:var(--warning);padding:10px 14px;border-radius:10px;margin-block:12px}
dialog{width:min(530px,90vw);max-height:90vh;overflow-wrap:anywhere}
dl{display:grid;grid-template-columns:90px 1fr;gap:8px;font-size:13px;background:var(--canvas);border-radius:12px;padding:14px 16px;margin:18px 0}
dt{color:var(--muted)}
dd{margin:0}
dialog h3{gap:6px;font-size:14px}
.permission{margin:5px 0;padding-left:23px}
.permission:before{content:'•';margin-left:-15px;margin-right:10px;color:var(--accent)}
.local,details{margin-top:12px;font-size:12px}
summary{cursor:pointer}
.approval{border-radius:10px;background:var(--canvas);margin-top:16px;padding:14px}
.approval p,.approval label{margin:8px 0;display:block}
.approval .actions{margin-top:16px}
.success{color:var(--success);margin-top:12px}
.remove{color:var(--danger)}
dialog footer{flex-wrap:wrap;gap:8px;justify-content:flex-start;margin-top:20px;padding-top:16px;border-top:1px solid var(--border)}
@media(prefers-reduced-motion:no-preference){.spin{animation:spin 1s linear infinite}@keyframes spin{to{transform:rotate(360deg)}}}
</style>
