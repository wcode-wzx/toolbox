<script setup lang="ts">
import {computed,onBeforeUnmount,ref,shallowRef,watch,watchEffect} from 'vue'
import {HardDrive,RefreshCw,Trash2,ShieldCheck,History,Settings2,Package,FolderSearch,AppWindow,CodeXml,FileBox,Search,FolderOpen} from 'lucide-vue-next'
import {useTask,useSleeping} from '../../src/activity'
import {createApi} from '../../src/api'
import ConfirmDialog from '../../src/ConfirmDialog.vue'
import '../../src/tool-controls.css'
import BroomIcon from './BroomIcon.vue'
import Preferences from './Preferences.vue'
import {bytes,summary,dateLabel} from './summary'
import {canClean,fileType,size,loadOptions,saveOptions,loadRecords,saveRecords,type Options,type Target,type Scan,type Result,type RecordItem} from './model'

const menu=[
  {name:'智能清理',icon:BroomIcon,groups:[]},
  {name:'开发缓存',icon:CodeXml,groups:['开发缓存','构建产物','容器工具']},
  {name:'系统垃圾',icon:HardDrive,groups:['系统垃圾']},
  {name:'应用缓存',icon:AppWindow,groups:['应用缓存']},
  {name:'安装包',icon:Package,groups:['安装包']},
  {name:'大文件',icon:FolderSearch,groups:['大文件']},
  {name:'清理记录',icon:History,groups:[]},
  {name:'偏好设置',icon:Settings2,groups:[]}
]
const props=defineProps<{active:boolean}>()
const sleeping=useSleeping()
const api=createApi('cache')
const page=ref('智能清理'),category=ref(''),query=ref(''),fileKind=ref('全部类型'),minimum=ref(100),older=ref(0),limit=ref(60)
const large=computed(()=>page.value==='大文件')
const inspecting=computed(()=>!['清理记录','偏好设置'].includes(page.value))
const report=shallowRef<Scan>(),ids=ref<string[]>([])
const records=ref(loadRecords()),historyWarning=ref('')
const options=ref<Options>({projects:false,documents:false,downloads:false,messengers:false,containers:false,exclude:[]})
const confirming=ref(false),reviewed=ref(false),prune=ref(false),cancelling=ref(false)
const busy=ref(''),error=ref(''),message=ref(''),progress=ref<{percent:number,message:string}>()
let attempted=false,preparing=false,disposed=false
const rows=computed(()=>report.value?.targets??[])
const available=computed(()=>rows.value.filter(canClean))
const total=computed(()=>size(available.value))
const used=computed(()=>{
  const disk=report.value?.disk_bytes,free=report.value?.free_bytes
  return disk&&free!=null?Math.round(100*(1-free/disk)):0
})
const groups=computed(()=>menu.find(m=>m.name===page.value)?.groups||[])
const categories=computed(()=>{
  const stats=new Map<string,number>()
  for(const t of available.value){
    if(!groups.value.length||groups.value.includes(t.category))stats.set(t.category,(stats.get(t.category)||0)+t.size_bytes)
  }
  return Array.from(stats).sort((a,b)=>b[1]-a[1])
})
const filtered=computed(()=>{
  const term=query.value.trim().toLowerCase()
  return rows.value.filter(t=>
    (groups.value.length?groups.value.includes(t.category):t.method!=='inspect')&&
    (!category.value||category.value===t.category)&&
    (!term||[t.name,t.category,t.path].join(' ').toLowerCase().includes(term))&&
    (!large.value||t.size_bytes>=minimum.value*1048576&&(fileKind.value==='全部类型'||fileType(t.name)===fileKind.value))&&
    (!older.value||(t.modified>0 && t.modified<=(report.value?.scanned_at??0)-older.value*86400))
  ).sort((a,b)=>b.size_bytes-a.size_bytes)
})
const visible=computed(()=>filtered.value.slice(0,limit.value))
const selectable=computed(()=>visible.value.filter(canClean))
const selected=computed(()=>{
  const chosen=new Set(ids.value)
  return selectable.value.filter(t=>chosen.has(t.id))
})
const allSelected=computed(()=>selectable.value.length>0&&selected.value.length===selectable.value.length)
function toggleAll(){
  if(busy.value||confirming.value||large.value)return
  ids.value=allSelected.value?[]:selectable.value.map(t=>t.id)
}
const anyReview=computed(()=>selected.value.some(t=>t.review))
const anyPrune=computed(()=>selected.value.some(t=>t.method==='prune'))
const confirmed=computed(()=>!!selected.value.length&&(!anyReview.value||reviewed.value)&&(!anyPrune.value||prune.value))
const guidance=computed(()=>{
  if(page.value==='安装包'&&!options.value.downloads)return '开启下载目录扫描，可查找旧版 DMG 和 PKG 安装包。'
  if(large.value&&!options.value.downloads&&!options.value.documents)return '开启下载目录或桌面与文稿扫描后，可按大小、类型和时间查找文件。'
  if(page.value==='开发缓存'&&!options.value.projects)return '如需检查 node_modules、target、dist 或 build，请开启开发项目扫描。'
  if(page.value==='应用缓存'&&!options.value.messengers)return '微信和飞书缓存需要在偏好设置中单独开启。'
  if(page.value==='智能清理'&&!options.value.downloads&&!options.value.documents&&!options.value.projects)return '开发项目、下载目录和个人文件默认不扫描。'
  return ''
})
function navigate(name:string){
  page.value=name
  category.value=''
  query.value=''
  older.value=0
  fileKind.value='全部类型'
  minimum.value=100
  ids.value=[]
}
watch([page,category,query,older,minimum,fileKind],()=>{limit.value=60;ids.value=[];confirming.value=false})
useTask('cache',()=>busy.value?{label:cancelling.value?'正在取消…':busy.value,percent:progress.value?.percent,cancel:cancelling.value?undefined:cancel}:undefined)
async function cancel(){
  if(cancelling.value||!busy.value)return
  cancelling.value=true
  if(preparing)return
  try{await api('cancel')}
  catch(e){if(busy.value){error.value=String(e);cancelling.value=false}}
}
async function scan(){
  if(disposed||confirming.value||busy.value)return
  attempted=true
  category.value=''
  busy.value='正在扫描…'
  cancelling.value=false
  error.value=message.value=''
  progress.value=undefined
  report.value=undefined
  ids.value=[]
  try{
    options.value=loadOptions()
    const next=await api<Scan>('scan',{options:options.value})
    if(next.protection!==1)throw Error('清理插件版本过旧，请在更新中心恢复或更新垃圾清理后重新扫描。')
    if(!disposed)report.value=next
  }catch(e){error.value=String(e)}
  finally{busy.value='';cancelling.value=false}
}
function save(next:Options){
  try{saveOptions(next)}catch{error.value='无法保存保护路径，未更改扫描范围。';return}
  navigate('智能清理')
  scan()
}
watch(()=>props.active,active=>{
  if(!active)confirming.value=false
  else if(!attempted&&!busy.value)scan()
},{immediate:true})
watchEffect(()=>{
  summary.value={busy:busy.value,failed:!!error.value,scannedAt:report.value?.scanned_at||0,
    bytes:total.value,free:report.value?.free_bytes??null,count:available.value.length,
    rescan:!ids.value.length&&!busy.value&&!confirming.value&&page.value!=='偏好设置'?scan:undefined}
})
onBeforeUnmount(()=>{disposed=true;summary.value=undefined})
async function reveal(row:Target){
  if(!report.value||busy.value)return
  try{await api('reveal',{id:row.id,scan_id:report.value.scan_id})}catch(e){error.value=String(e)}
}
function updateHistory(list:RecordItem[]){
  records.value=list.slice(0,30)
  try{saveRecords(records.value);historyWarning.value=''}catch{historyWarning.value='无法保存记录。'}
}
function ask(){
  reviewed.value=prune.value=false
  confirming.value=true
}
async function clean(){
  if(!confirming.value||!confirmed.value||!props.active||busy.value||!report.value)return
  confirming.value=false
  const choice=selected.value
  const request={scan_id:report.value.scan_id,ids:choice.map(t=>t.id),
    ...(anyReview.value?{confirm_review:true}:{}),...(anyPrune.value?{confirm_prune:true}:{})}
  busy.value='正在清理…'
  progress.value={percent:0,message:'正在核对清理目标…'}
  error.value=message.value=''
  preparing=true
  const unlisten=await window.__TAURI__?.event.listen<{percent:number,message:string}>('cache:progress',e=>progress.value=e.payload).catch(()=>undefined)
  preparing=false
  let result:Result
  try{
    if(disposed||cancelling.value||!props.active){error.value='已取消，未执行清理。';return}
    report.value=undefined
    ids.value=[]
    result=await api<Result>('clean',{request})
  }catch(e){error.value=String(e);return}
  finally{busy.value='';progress.value=undefined;cancelling.value=false;unlisten?.()}
  if(disposed)return
  const failed=result.items.filter(t=>!t.success)
  const skipped=choice.length-result.items.length
  const pruned=result.items.filter(i=>i.success&&choice.some(t=>t.id===i.id&&t.method==='prune')).reduce((n,i)=>n+i.bytes_removed,0)
  const trash=result.total_bytes-pruned
  updateHistory([{time:Date.now()/1000,success:result.items.length-failed.length,failed:failed.length,skipped,
    trash,pruned,cancelled:result.cancelled},...records.value])
  if(result.cancelled){error.value='清理已取消。已处理的项目请查看清理记录和废纸篓。';return}
  await scan()
  error.value=[...failed.map(t=>t.name+' · '+t.detail),skipped>0?'其余 '+skipped+' 项未执行':'',error.value].filter(Boolean).join('。')
  if(!failed.length)message.value=[trash?'已移入废纸篓 '+bytes(trash):'',pruned?'已清理容器缓存 '+bytes(pruned):''].filter(Boolean).join(' · ')||'已完成处理'
}
</script>

<template>
  <div class="pg plugin-workspace junk" data-id="cache">
    <nav class="plugin-nav" aria-label="垃圾清理功能">
      <div class="plugin-brand"><span class="app-icon"><BroomIcon/></span><h3>垃圾清理</h3></div>
      <button v-for="m in menu" :key="m.name" :class="{separated:m.name==='清理记录'}" :aria-current="page===m.name?'page':undefined" @click="navigate(m.name)">
        <component :is="m.icon"/>{{m.name}}
      </button>
    </nav>
    <main class="plugin-scroll" :key="page">
      <div class="plugin-page pg-page">
        <header>
          <h1>{{page}}</h1>
          <div class="tools">
            <button v-if="busy" class="outline" :disabled="cancelling" @click="cancel">{{cancelling?'正在取消…':'取消任务'}}</button>
            <button v-else-if="inspecting" class="outline" @click="scan"><RefreshCw/>重新扫描</button>
            <button v-if="inspecting&&!large" class="primary" :disabled="!!busy||!selected.length||!report" @click="ask"><Trash2/>清理所选 {{selected.length||''}}</button>
          </div>
        </header>
        <p v-if="error" class="error pg-note" role="alert">{{error}}</p>
        <p v-if="message" class="pg-note" role="status">{{message}}</p>
        <div v-if="progress" class="pg-note">{{progress.message}} · {{progress.percent}}%<progress max="100" :value="progress.percent"/></div>
        <Preferences v-if="page==='偏好设置'" :options="options" :busy="!!busy" @save="save"/>
        <section v-else-if="page==='清理记录'" class="pg-panel">
          <header><h2>最近 30 次操作</h2><button v-if="records.length" class="outline" @click="updateHistory([])">清空记录</button></header>
          <p>{{historyWarning||'仅在本机保存数量与空间统计，不记录文件名或路径。'}}</p>
          <p v-if="!records.length" class="blank">还没有清理记录</p>
          <div v-for="r in records" :key="r.time" class="line">
            <div class="info"><strong>{{dateLabel(r.time)}} · {{r.cancelled?'已取消':r.failed?'部分失败':'完成'}}</strong><small>成功 {{r.success}} · 失败 {{r.failed}} · 跳过 {{r.skipped}}</small></div>
            <div>移入废纸篓 {{bytes(r.trash)}}<small>容器缓存 {{bytes(r.pruned)}}</small></div>
          </div>
        </section>
        <template v-else>
          <section v-if="page==='智能清理'" class="pg-panel overview">
            <div class="metrics">
              <div><small>已扫描范围</small><h2>可回收 {{bytes(total)}}</h2></div>
              <div><small>可清理</small><strong>{{available.length}} 项</strong></div>
              <div><small>磁盘可用</small><strong>{{report?.free_bytes==null?'—':bytes(report.free_bytes)}}</strong></div>
            </div>
            <template v-if="report?.disk_bytes&&report.free_bytes!=null">
              <progress :value="used" max="100" aria-label="磁盘已用"/>
              <footer><small>磁盘已用 {{used}}% · 共 {{bytes(report.disk_bytes)}}</small><small>上次扫描 {{dateLabel(report.scanned_at)}}</small></footer>
            </template>
          </section>
          <section class="pg-panel">
            <header>
              <h2><FileBox/>{{large?'仅供查看':'扫描结果'}} <small>{{visible.length<filtered.length?visible.length+'/':''}}{{filtered.length}} 项</small></h2>
              <div class="tools">
                <button v-if="!large" class="outline" :disabled="!!busy||!selectable.length"
                  :title="allSelected?'取消全选':'全选当前显示的 '+selectable.length+' 个可清理项目'"
                  @click="toggleAll">{{allSelected?'取消全选':'全选'}}</button>
                <label class="search"><Search/><input v-model="query" aria-label="搜索结果" type="search" placeholder="名称或路径"/></label>
                <template v-if="large">
                  <select v-model="minimum" aria-label="最小文件大小"><option v-for="n in [10,100,500,1024]" :key="n" :value="n">≥ {{n===1024?'1 GB':n+' MB'}}</option></select>
                  <select v-model="fileKind" aria-label="文件类型"><option v-for="kind in ['全部类型','影音','图片','压缩包','文档','其他']" :key="kind">{{kind}}</option></select>
                </template>
                <select v-if="large||page==='安装包'" v-model="older" aria-label="修改时间"><option :value="0">不限时间</option><option v-for="n in [30,90,365]" :key="n" :value="n">{{n}} 天前</option></select>
              </div>
            </header>
            <div v-if="categories.length>1" class="breakdown">
              <button v-for="[key,n] in categories" :key="key" :aria-label="'筛选'+key" :aria-pressed="category===key"
                @click="category=category===key?'':key">{{key}} <b>{{bytes(n)}}</b></button>
            </div>
            <p v-if="guidance" class="tip">{{guidance}} <button @click="navigate('偏好设置')">设置范围</button></p>
            <p v-if="report?.skipped||report?.truncated" class="pg-warn">{{report.skipped?'已跳过 '+report.skipped+' 个受保护或不可读的位置。':''}}{{report.truncated?'已达到扫描上限，请缩小范围。':''}}</p>
            <p v-if="busy&&!progress" class="blank" role="status">{{busy}}</p>
            <p v-else-if="!filtered.length&&!error" class="blank">当前范围没有匹配项目</p>
            <div v-for="t in sleeping?[]:visible" :key="t.id" class="line">
              <label class="target">
                <input v-if="!large" type="checkbox" v-model="ids" :value="t.id" :disabled="!!busy||!canClean(t)"/>
                <span class="info">
                  <strong>{{t.name}}</strong><span class="category">{{t.category}}</span>
                  <small v-if="t.path" class="path">{{t.path}}</small>
                  <small v-if="large||t.category==='安装包'">修改于 {{dateLabel(t.modified)}} · {{large?fileType(t.name):'安装包'}}</small>
                  <small v-else>{{t.detail||t.description}}</small>
                </span>
              </label>
              <div class="size">{{t.available?bytes(t.size_bytes):'不可用'}}
                <small :class="{'pg-warn':t.review&&!large}">{{!t.available?'不可用':!t.cleanable?'只读':t.method==='prune'?'不可撤销':t.review?'需核对':'可再生'}}</small>
              </div>
              <button v-if="t.path&&t.method!=='prune'" :disabled="!!busy" :aria-label="'显示位置 '+t.name" title="在文件管理器中显示" @click="reveal(t)"><FolderOpen/></button>
            </div>
            <button v-if="limit<filtered.length" class="outline" @click="limit+=60">显示更多</button>
            <footer v-if="!large" class="hint"><ShieldCheck/>所有项目默认不选。文件移入废纸篓后，清空废纸篓才会释放空间。</footer>
          </section>
        </template>
      </div>
    </main>
    <ConfirmDialog :open="confirming" title="核对清理范围" action="确认清理" danger
      :disabled="!!busy||!confirmed" @cancel="confirming=false" @confirm="clean">
      <p>已选 {{selected.length}} 项，预计释放 {{bytes(size(selected))}}。请关闭相关应用，确认目录中没有需要保留的文件。</p>
      <div class="preview">
        <div v-for="t in selected" :key="t.id" class="line">
          <div class="info"><strong>{{t.name}}</strong><small>{{t.path}}</small><small :class="{'pg-warn':t.method==='prune'}">{{t.method==='prune'?'直接清理，无法恢复':'移入废纸篓'}}</small></div>
          <span>{{bytes(t.size_bytes)}}</span>
        </div>
      </div>
      <small>移入废纸篓后仍占用磁盘空间。取消任务只能停止后续操作。</small>
      <label v-if="anyReview" class="ack"><input type="checkbox" v-model="reviewed"/>我已逐项核对路径与清理范围</label>
      <label v-if="anyPrune" class="ack pg-warn"><input type="checkbox" v-model="prune"/>确认永久清理所选容器环境中的构建缓存</label>
    </ConfirmDialog>
  </div>
</template>

<style scoped>
.breakdown{display:flex;flex-wrap:wrap;gap:7px;margin-bottom:12px}
.junk .breakdown button{background:var(--canvas);border:1px solid var(--border);font-size:12px;padding:4px 9px;color:var(--muted)}
.breakdown b{font-weight:580;color:var(--ink)}
.junk .breakdown button:is(:hover,[aria-pressed=true]){border-color:var(--accent);background:var(--soft);color:var(--accent)}
.overview .metrics{justify-content:flex-start;gap:clamp(28px,6vw,90px)}
.overview strong,.overview h2{font-size:21px;margin-top:3px;display:block;font-variant-numeric:tabular-nums}
.overview h2,.tip button{color:var(--accent)}
.overview progress{width:100%;height:8px;margin-top:18px}
.overview footer{margin-top:6px;padding-top:0;border:0}
.junk .search,select{display:flex;align-items:center;gap:6px;border:1px solid var(--border);border-radius:8px;padding:7px 10px;color:var(--ink);background:var(--canvas);font:inherit;font-size:13px}
.junk .search input[type=search]{width:136px;color:inherit;background:transparent;border:0;font:inherit;min-height:20px;padding:0}
.search svg{color:var(--muted);width:15px}
.target,.ack{display:flex;align-items:center;gap:12px;min-width:0;flex:1;cursor:pointer}
.junk .ack{display:flex;margin-top:12px}
.target .path{user-select:text;direction:ltr;unicode-bidi:isolate}
.target small{margin-top:3px}
.size{text-align:right;flex:none;font-variant-numeric:tabular-nums}
.category{background:var(--hover);color:var(--muted);padding:2px 7px;border-radius:6px;margin-left:8px;font-size:11px}
.hint{justify-content:flex-start;color:var(--muted);font-size:12px}
.hint svg{color:var(--success)}
.preview{overflow:auto;max-height:36vh;margin-block:12px}
.blank{text-align:center;padding:35px 0}
.tip{line-height:1.65}
</style>
