<script setup lang="ts">
import {runtime} from '../../src/activity'
import Notice from '../../src/Notice.vue'
import {useSleeping} from '../../src/activity'
const sleeping = useSleeping()
import {computed,onBeforeUnmount,ref,shallowRef,watch} from 'vue'
import {Copy,Eye,EyeOff,Globe,Network,Server,Settings2,Stethoscope,X} from 'lucide-vue-next'
import {createApi} from '../../src/api'
import ToolPage from '../../src/ToolPage.vue'
interface Site { name:string, ms?:number, status?:number, rule?:string, route?:string, error?:string }
interface Exit {ip:string,country:string}
interface Report {
  time:number,mode:string,api_error?:string,port:number,port_override:boolean,tun:boolean|null,auto_route:boolean|null
  hijack:string[],selection:string,exit?:Exit,system_checked:boolean,system_exit?:Exit,system_error?:string,
  system_resolver?:string,system_dns_error?:string,resolver?:string,dns_error?:string,ecs:boolean,sites:Site[]
}
interface Snapshot {history:Report[],running:boolean,minutes:number,error?:string}
const props=defineProps<{active:boolean}>()
const api=createApi('health')
const notice=ref('')
let dismiss:number
const snapshot=shallowRef<Snapshot>({history:[],running:false,minutes:0})
const selected=ref(0), revealed=ref(false),pending=ref(false),dirty=ref(false),minutes=ref(0),error=ref('')
const current=computed(()=>snapshot.value.history[selected.value])
const sites=computed<Site[]>(()=>current.value?.sites.length?current.value.sites:['Cloudflare','Google','GitHub','百度'].map(name=>({name})))
const max=computed(()=>Math.max(1,...sites.value.map(item=>item.ms||0)))
const visible=computed(()=>props.active)
const wait=computed(()=>snapshot.value.running?'检测中…':'待检测')
const locked=computed(()=>pending.value||snapshot.value.running)
const defaults=()=>({controller_port:null as number|null,proxy_port:null as number|null,token:'',check_system:false})
const dialog=ref<HTMLDialogElement>(),draft=ref(defaults()),settings=ref(defaults())
const stamp=(r:Report)=>new Date(r.time*1000).toLocaleString('zh-CN')
const mode=(r:Report)=>({rule:'规则',global:'全局',direct:'直连'}[r.mode]||'未知')
const checked=(r:Report)=>r.tun===null?'TUN 未知':r.tun?'TUN 已开启':'TUN 未开启'
const reach=(r:Report)=>r.sites.length?r.sites.filter(site=>!site.error).length+' / '+r.sites.length+' 可达':'未测网站'
const routeName=(value:string)=>value==='DIRECT'?'直连':value==='REJECT'?'拒绝':value
function address(ip?:string) {
  if(!ip)return '—'
  if(revealed.value)return ip
  return ip.includes(':')?ip.split(':').slice(0,2).join(':')+':••••':ip.split('.').slice(0,2).join('.')+'.•••.•••'
}
const routeChanges = (r:Report, prev?:Report) => r.sites.filter(site => {
  const before = prev?.sites.find(s => s.name === site.name)?.route
  return before && site.route && (before === 'DIRECT') !== (site.route === 'DIRECT')
}).map(site => site.name)
const abnormal = (r:Report,prev?:Report) => !!(r.port_override || r.api_error || r.dns_error || r.system_error || r.system_dns_error || !r.port ||
  routeChanges(r,prev).length ||
  r.tun === false || (r.tun && (!r.hijack.length || r.auto_route === false)) ||
  r.sites.some(s => s.error) || ['DIRECT','REJECT'].includes(r.selection))
function notes(r:Report, prev?:Report) {
  const warnings = [], changes = []
  if (r.api_error) warnings.push('内核信息不可用 · ' + r.api_error)
  if (r.port_override) warnings.push('指定端口与内核报告的端口不同。节点和 DNS 仅代表该控制器，本轮不关联网站分流。')
  if (!r.port) warnings.push('未找到 HTTP / Mixed 端口，请在检测设置中填写。')
  if (r.tun === false) warnings.push('TUN 未开启，未指定代理的应用可能使用系统网络。')
  else if (r.tun && !r.hijack.length) warnings.push('内核未报告 DNS 劫持规则，请检查 TUN 设置。')
  if (r.tun && r.auto_route === false) warnings.push('自动路由已关闭，请确认系统流量是否由 TUN 接管。')
  if (r.dns_error) warnings.push('DNS 测试未完成 · ' + r.dns_error)
  if (['DIRECT','REJECT'].includes(r.selection)) warnings.push('当前默认策略为' + routeName(r.selection) + '，请核对代理组。')
  if (r.system_checked) {
    if (r.system_dns_error) warnings.push('本机 DNS 对照失败 · ' + r.system_dns_error)
    if (r.system_resolver) changes.push('本机 dig 解析器 ' + address(r.system_resolver) +
      (r.resolver ? (r.resolver === r.system_resolver ? '，与内核一致' : '，与内核不同。可能是解析器轮换或分流差异，请结合规则核对。') : ''))
    if (r.system_error) warnings.push('系统出口对照失败 · ' + r.system_error)
    else if (r.system_exit) changes.push('系统出口 ' + address(r.system_exit.ip) + ' · ' + r.system_exit.country +
      (r.exit ? (r.exit.ip === r.system_exit.ip ? '，与代理端口一致' : '，与代理端口不同') : ''))
  }
  if (prev) {
    const paths = routeChanges(r, prev)
    if (paths.length) warnings.push(paths.join('、') + ' 的直连 / 代理路径与上一轮不同，请核对分流规则。')
    const changed = [[r.selection,prev.selection,'默认节点'],[r.exit?.ip,prev.exit?.ip,'公网出口'],[r.resolver,prev.resolver,'DNS 出口']]
      .filter(([a,b]) => a && b && a !== b).map(x => x[2])
    if (changed.length) changes.push('较上一轮变化 · ' + changed.join('、'))
  }
  if (r.ecs) changes.push('检测到 EDNS Client Subnet，解析器向测试服务传递了部分客户端网段。')

  return {warnings,changes}
}
const advice=computed(()=>current.value?notes(current.value,snapshot.value.history[selected.value+1]):null)
async function copy(){
  const r=current.value
  if(!r) return
  // Allowlist fields instead of trying to redact arbitrary node and rule names.
  const report = ['Toolbox · 本机体检 · ' + new Date(r.time*1000).toLocaleString('zh-CN'),
      [mode(r),checked(r),reach(r)].join(' · '),
      '控制器 ' + (r.api_error ? '未连接' : '已连接') + ' · DNS 出口 ' + (r.resolver ? '已采集' : '未采集') +
        ' · 公网出口 ' + (r.exit?.country || '未采集'),
      ...(r.system_resolver && r.resolver ? ['本机与内核解析器' + (r.system_resolver === r.resolver ? '一致' : '不同')] : []),
      ...(r.ecs ? ['检测到 EDNS Client Subnet'] : []),
      ...r.sites.map(s => [s.name,s.error?'请求失败':'HTTP ' + s.status,s.ms == null ? '—' : s.ms + ' ms',
        !s.route ? '未采集' : ['DIRECT','REJECT'].includes(s.route) ? routeName(s.route) : '代理'].join(' · '))];
  const text=report.join('\n')
  let copied=false
  try { await navigator.clipboard.writeText(text); copied=true }
  catch {
    const input=document.createElement('textarea')
    input.value=text
    document.body.append(input)
    input.select()
    try { copied=document.execCommand('copy') } catch { copied=false }
    finally { input.remove() }
  }
  if(disposed || !props.active)return
  notice.value=copied?'已复制报告，已省略 IP、节点名和密钥':'无法写入剪贴板，请检查复制权限'
  clearTimeout(dismiss)
  dismiss=window.setTimeout(()=>notice.value='',5000)
}

let timer:number,version=0,disposed=false
async function send(action:'read'|'run'|'stop'|'clear') {
  const id=++version
  clearTimeout(timer)
  pending.value=action!=='read'
  const request=action==='run'?{action,settings:settings.value,minutes:minutes.value}:{action}
  try {
    const next=await api<Snapshot>('action',{request})
    if(id!==version)return
    if(action!=='read'||next.history[0]?.time!==snapshot.value.history[0]?.time) selected.value=0
    snapshot.value=next
    if(action==='run')dirty.value=false
    if(action==='stop'||next.minutes) minutes.value=next.minutes
    error.value=''
  }catch(e){if(id===version)error.value=String(e)}
  finally{
    if(id===version){
      pending.value=false
      if(!disposed && visible.value && (snapshot.value.running||snapshot.value.minutes||error.value && action==='read'))
        timer=window.setTimeout(()=>send('read'),snapshot.value.running?2000:30000)
    }
  }
}
watch(()=>runtime.health,()=>{
  if (visible.value && !pending.value) send('read')
})
watch(visible,v=>{
  if(!v){clearTimeout(timer);revealed.value=false;notice.value='';dialog.value?.close()}
  else if(!pending.value)send('read')
},{immediate:true})
onBeforeUnmount(()=>{disposed=true;clearTimeout(timer);clearTimeout(dismiss)})
function save(){
  settings.value={...draft.value,controller_port:Number(draft.value.controller_port)||null,proxy_port:Number(draft.value.proxy_port)||null}
  dirty.value=true
  dialog.value?.close()
}
</script>
<template>
  <ToolPage title="本机体检" data-id="health">
    <template #icon><Stethoscope/></template>
    <template #actions>
      <button class="outline" :disabled="locked||!!snapshot.minutes" @click="draft={...settings};dialog?.showModal()"><Settings2/>检测设置</button>
      <select v-model.number="minutes" :disabled="locked||!!snapshot.minutes" aria-label="监测频率">
        <option :value="0">仅本次</option><option v-for="n in [5,15,30,60]" :key="n" :value="n">每 {{n}} 分钟</option>
      </select>
      <button class="outline" v-if="snapshot.minutes" :disabled="pending" @click="send('stop')">停止监测</button>
      <button class="primary" :disabled="locked" @click="send('run')">{{snapshot.running?'检测中…':minutes&&!snapshot.minutes?'开始监测':current?'立即复测':'开始体检'}}</button>
    </template>
    <p v-if="error||snapshot.error" class="pg-note error">{{error||snapshot.error}}</p>
    <header><p>{{snapshot.running?'正在检测本机网络…':dirty?'设置已更新，等待检测':current?(selected?'历史记录 · ':'最近检测 · ')+stamp(current):'自动识别本机 Mihomo，无需 SSH 隧道'}}</p>
      <div class="tools"><button :disabled="!current" @click="revealed=!revealed"><EyeOff v-if="revealed"/><Eye v-else/>{{revealed?'隐藏 IP':'显示 IP'}}</button>
        <button :disabled="!current" @click="copy"><Copy/>复制脱敏报告</button></div>
    </header>
    <div class="pg-cards">
      <section class="pg-panel"><p><Server/>默认节点</p><h3>{{current?routeName(current.selection)||'未识别':wait}}</h3><p>{{current?mode(current)+'模式 · '+checked(current):'自动识别 Clash Verge'}}</p></section>
      <section class="pg-panel"><p><Globe/>公网出口</p><h3>{{current?address(current.exit?.ip):wait}}</h3><p>{{current?.exit?'Cloudflare · '+current.exit.country:'通过本机代理端口检测'}}</p></section>
      <section class="pg-panel"><p><Network/>DNS 出口</p><h3>{{current?address(current.resolver):wait}}</h3><p>{{current?.tun && current.hijack.length?'DNS 劫持 · '+current.hijack.join('、'):'Akamai TXT · 解析器地址'}}</p></section>
    </div>
    <div v-if="advice?.warnings.length" class="pg-note pg-warn">{{advice.warnings.join(' ')}}</div>
    <div v-if="advice?.changes.length" class="pg-note">{{advice.changes.join(' ')}}</div>
    <section class="pg-panel">
      <header><h2>网站连通性</h2><span class="pg-tag">{{current?reach(current):'4 个目标'}}</span></header>
      <table><thead><tr><th>目标</th><th>实际分流 / 规则</th><th>响应</th><th>首字节延迟</th></tr></thead>
        <tbody><tr v-for="site in sites" :key="site.name"><td>{{site.name}}</td>
          <td>{{site.route?routeName(site.route):current?'未采集':'—'}}<small>{{site.rule}}</small></td>
          <td :class="{error:site.error,live:site.status&&!site.error}">{{site.error||(site.status?'HTTP '+site.status:'—')}}</td>
          <td><progress v-if="site.ms" :value="site.ms" :max="max"/> {{site.ms==null?'—':site.ms+' ms'}}</td>
        </tr></tbody>
      </table>
      <p>{{current?(current.port?'127.0.0.1:'+current.port:'未找到代理端口')+' · 短连接可能无法采集到规则':'通过本机 HTTP / Mixed 代理端口发出请求。'}}</p>
    </section>
    <section class="pg-panel"><header><h2>历史记录</h2><button :disabled="!current||locked" @click="send('clear')">清空记录</button></header>
      <p v-if="!current">检测后可回看每一轮的出口、分流和耗时。</p>
      <button v-for="(r,i) in sleeping ? [] : snapshot.history" :key="r.time" class="pg-record" :aria-pressed="selected===i" @click="selected=i;($event.currentTarget as HTMLElement).closest('.pg-scroll')?.scrollTo(0,0)">
        <span class="badge" :class="abnormal(r,snapshot.history[i+1])?'pg-warn':'live'">{{stamp(r)}}</span>
        <span>{{routeName(r.selection)||'未识别'}}</span><span>{{address(r.resolver)}}</span><span>{{reach(r)}}</span>
      </button>
    </section>
    <dialog ref="dialog" @close="draft=defaults()">
      <form @submit.prevent="save">
        <header><h2>本机检测设置</h2><button type="button" title="关闭" @click="dialog?.close()"><X/></button></header>
        <p>macOS 自动识别 Clash Verge。其他客户端可填写 127.0.0.1 上的控制器端口和密钥。</p>
        <div class="pg-grid">
          <label>控制器端口<input v-model.number="draft.controller_port" type="number" min="1" max="65535" :required="!!draft.token" placeholder="自动识别"/></label>
          <label>控制器密钥<input v-model="draft.token" type="password" maxlength="1024" autocomplete="off" placeholder="仅本次运行"/></label>
          <label class="wide">HTTP / Mixed 代理端口<input v-model.number="draft.proxy_port" type="number" min="1" max="65535" placeholder="读取内核配置"/></label>
        </div>
        <label class="pg-inline"><input type="checkbox" v-model="draft.check_system"/>对照系统公网出口和 macOS DNS</label>
        <p>不指定代理访问 Cloudflare，macOS 还会用 dig 查询 Akamai。若 TUN 未接管流量，测试服务可能看到真实公网 IP，系统 DNS 也会收到测试域名。</p>
        <footer class="actions"><button type="button" @click="draft=defaults()">恢复自动识别</button><button class="primary">本次运行使用</button></footer>
      </form>
    </dialog>
    <Notice v-if="notice" class="pg-toast" @close="notice=''">{{notice}}</Notice>
  </ToolPage>
</template>
<style scoped>
.pg-cards{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:14px}
.pg-cards svg{color:var(--accent);vertical-align:middle;margin-right:8px}
.pg-cards h3{font-size:19px;margin:8px 0 3px}
.pg .pg-record{display:grid;text-align:left;grid-template-columns:1.4fr 1fr 1fr .8fr;width:100%;padding:10px;white-space:normal;overflow-wrap:anywhere}
.pg-record[aria-pressed=true]{background:var(--soft)}
.pg-toast{left:50%}
@media(max-width:1140px){.pg-cards .pg-panel{padding:14px}}
</style>
