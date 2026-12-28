import {computed,inject,ref,provide,reactive,watch,onBeforeUnmount,type InjectionKey} from 'vue'
import {api,endpoint,hostKey,session,type Entry,type Host} from './session'
import {names,tools,type Tool,type Source,type Profile} from './library'
export interface SourceData {
  current:string, repo:string, scope:string, candidates:Source[], error?:string, issues:string[], blocked?:string, managed:boolean,pending:boolean
  recovery?:{kind:'owner'|'modified'|'backup'|'pending',path?:string,directory?:string,backup?:string,expected?:string}
  layers:[string,string][], history:{time:number,event:string}[],origins?:{key:string,file:string,line:number}[],overrides?:string[]
}
export type Sample={name?:string,url:string,ms:number,kbps?:number,firstError?:string,error?:string,note?:string,skipped?:boolean}
export interface Row {
  key:string,name:string,url?:string,tool?:Tool,direct?:Sample,proxy?:Sample,best?:Sample,mirrors:Sample[],choice?:'direct'|'best'|'proxy',
  stale?:boolean,partial?:boolean,stamp?:string
}
interface Report {apt:SourceData,pip:SourceData,info:{system:string,arch:string,suite:string},health?:{tunnel:boolean,proxy:string,rows:Row[]}}
type Mode='set'|'restore'|'clean'|'reset'
type Proposal={tool:Tool,token?:string,url?:string,changes?:string[],warnings?:string[],status?:string,message?:string,ms?:number,source?:string,scope?:string}
type Plan=Proposal & {host:Host,venv:string,mode:Mode,selected:boolean,system?:string}
const time=()=>new Date().toLocaleTimeString([],{hour:'2-digit',minute:'2-digit'})
export const siteKey=(url:string)=>/^https?:\/\/[^/?#]+$/.test(url)?url+'/':url
export const timing=(r?:Sample)=>!r||r.skipped?'未测试':(r.error||r.ms+' ms')+(r.firstError?r.error?' · 已重试':' · 重试成功':'')
const key:InjectionKey<ReturnType<typeof createRemote>>=Symbol('remote')
export const remote=()=>inject(key)!
export function createRemote(get:()=>Entry) {
  const s=session(),item=computed(get),host=computed(()=>item.value.host)
  const id=host.value.id,identity=hostKey(host.value)
  const tab=ref<'sources'|'health'|'profiles'>('sources'), tool=ref<Tool>('apt'),venv=ref('')
  const report=ref<Report>(),scanned=ref(''),interrupted=ref(false),tunnel=ref(false)
  const samples=ref<Record<string,Sample>>({}),results=ref<Record<string,Record<string,Sample>>>({})
  const choices=ref<Partial<Record<Tool,string>>>({})
  const plans=ref<Plan[]>([]), preview=ref(''), summary=ref(''), batch=ref(false)
  const connected=computed(()=>item.value.status==='connected')
  const signature=computed(()=>JSON.stringify([item.value.status,item.value.connected_at,item.value.disconnected_at,item.value.reconnect_count]))
  let disposed=false,revision=0
  const valid=(h:Host)=>s.hosts.some(x=>hostKey(x.host)===hostKey(h))&&!s.syncError
  const here=()=>!disposed && s.id===id && hostKey(host.value)===identity
  function expire(){
    revision++
    samples.value={}
    results.value={}
    for(const row of report.value?.health?.rows||[]) row.stale=true
  }
  watch(signature,expire,{flush:'sync'})
  watch(()=>s.syncError,error=>{if(error)expire()})
  onBeforeUnmount(()=>{disposed=true;expire()})
  async function request<T>(action:string,fields:Record<string,unknown>={},hostId=id) {
    try {return await api<T>('mirror_operation',{id:hostId,request:{action,tool:tool.value,venv:venv.value,...fields}})}
    catch(e){
      const lost=/ssh[:： ]+(?:命令超时|退出码|connect|could not resolve)|连接中断|远端未返回完整|connection (closed|reset|timed out)|broken pipe|permission denied \(publickey/i
      if(hostId===id && lost.test(String(e)))interrupted.value=true
      throw e
    }
  }
  function remember(row:Row){
    if(row.url && row.proxy&&!row.proxy.skipped)samples.value[siteKey(row.url)]=row.proxy
    if(row.tool && !tunnel.value) {
      const saved=results.value[row.tool]||={}
      for(const sample of [row.direct,...row.mirrors]) if(sample)saved[sample.url]=sample
    }
  }
  async function scan(action:'scan'|'health'='scan',focus?:Row){
    const start=revision
    if(action==='scan'){report.value=undefined;results.value={}}
    const next=await request<Report>(action,{focus:focus?.key})
    await s.refresh()
    if(!here()||s.syncError)throw Error('主机已变化或状态读取失败，请重新扫描')
    interrupted.value=false
    if(next.health && (start!==revision||next.health.tunnel!==connected.value))throw Error('隧道状态发生变化，请重新体检')
    if(focus){
      const health=next.health, previous=report.value?.health
      if(!previous||!health||health.rows.length!==1||health.rows[0].key!==focus.key||
        (health.proxy&&previous.proxy&&health.proxy!==previous.proxy))throw Error('配置已变化，请重新体检')
      previous.rows=previous.rows.map(row=>row.key===focus.key?{...health.rows[0],stamp:time()}:row)
      previous.tunnel=health.tunnel
      previous.proxy=health.proxy
      remember(health.rows[0])
      return
    }
    report.value=next
    scanned.value=time()
    results.value={}
    tunnel.value=false
    for(const row of next.health?.rows||[])remember(row)
  }
  async function reconnect(){
    await api('test_ssh',{id})
    await scan()
    tab.value='sources'
    tool.value=tools.find(t=>report.value?.[t].recovery)||tool.value
    s.notify('SSH 已连通，已重新扫描，未重试写入')
  }
  async function quick(targetId?:string){
    const start=revision, tested=new Set<string>()
    for(const target of host.value.proxy_tests){
      if(!here()||!connected.value||!s.active||revision!==start)return
      const key=siteKey(target.url)
      if((targetId&&target.id!==targetId)||tested.has(key))continue
      tested.add(key)
      const sample=await api<Sample>('test_proxy_target',{id,targetId:target.id}).catch((e):Sample=>({url:target.url,error:String(e),ms:0}))
      await s.refresh()
      if(!here()||s.syncError||revision!==start)return
      samples.value[key]=sample
      const row=report.value?.health?.rows.find(r=>r.url&&siteKey(r.url)===key)
      if(!row)continue
      const health=report.value!.health!
      health.tunnel=true
      health.proxy=endpoint(host.value)
      row.proxy=sample
      row.stamp=time()
      if(row.stale||row.partial) Object.assign(row,{stale:false,partial:true,choice:undefined,direct:undefined})
      else {
        const direct=row.direct&&!row.direct.error
        row.choice=!sample.error && (!direct||sample.ms<row.direct!.ms)?'proxy':direct?'direct':undefined
      }
    }
  }
  async function test(urls:string[]){
    const start=revision
    const data=await request<{results:Sample[]}>('test',{urls,tunnel:tunnel.value})
    if(revision!==start)throw Error('隧道状态已变化，请重新测速')
    const saved=results.value[tool.value]||={}
    for(const result of data.results)saved[result.url]=result
  }
  // Only keep a write plan for the displayed host, scope and confirmed preview.
  function show(title:string,rows:Plan[],multi:boolean){
    if(!here()||!s.active||s.page!=='mirrors')return
    batch.value=multi
    plans.value=rows.map(p=>multi && p.status!=='ready'?{...p,token:undefined}:p)
    summary.value=''
    preview.value=title
  }
  async function prepare(mode:Mode,url=''){
    const rows:Plan[]=[]
    for(const t of mode==='reset'?tools:[tool.value]){
      if(!s.active||!here())return
      const scope=t==='pip'?venv.value:''
      const fields={mode,tool:t,url,venv:scope}
      try {
        const plan=await request<Proposal>('preview',fields)
        rows.push({...plan,...fields,source:plan.url,host:host.value,selected:!!plan.token})
      }catch(e){
        if(mode!=='reset')throw e
        rows.push({...fields,host:host.value,message:String(e),selected:false})
      }
    }
    show({set:'应用镜像',clean:'清理配置',restore:'恢复原配置',reset:'恢复默认软件源'}[mode],rows,false)
  }
  async function preflight(profile:Profile,picked:Host[]){
    const policies=Object.fromEntries(tools.map(t=>[t,typeof profile[t]==='string'?{provider:profile[t]}:profile[t]]))
    const rows:Plan[]=[]
    for(const [i,h] of picked.entries()){
      if(!s.active||!here())return
      s.busy='正在预检 '+(i+1)+' / '+picked.length+' · '+h.name
      const path=h.id===id?venv.value:''
      try {
        const data=await request<{plans:Proposal[],info:Report['info']}>('preflight',{policies,venv:path},h.id)
        for(const p of data.plans)rows.push({...p,system:data.info.system,host:h,venv:path,mode:'set',selected:p.status==='ready'&&!!p.token})
      }catch(e){rows.push({tool:'apt',host:h,venv:path,mode:'set',status:'blocked',message:String(e),selected:false})}
    }
    show('模板变更 · '+profile.name,rows,true)
  }
  async function apply(manual=false){
    const chosen=plans.value.filter(p=>p.selected && p.token && (!manual||p.tool==='apt'))
    preview.value=''
    if(!chosen.length)return
    await s.refresh()
    const stopped=new Set<string>()
    const messages=plans.value.filter(p=>!p.selected).map(p=>
      p.host.name+' · '+names[p.tool]+' · '+(p.message||'未勾选，已跳过'))
    for(const p of chosen){
      const h=p.host,label=h.name+' · '+names[p.tool]
      if(!here()||!s.active||s.page!=='mirrors'){messages.push('页面已切换，后续项目未执行');break}
      if(!valid(h)||stopped.has(h.id)){messages.push(label+' · 已跳过，请重新预检');continue}
      const fields={mode:p.mode,tool:p.tool,url:p.url||'',token:p.token,venv:p.venv}
      if(manual){
        const response=await request<{command:string}>('manual',fields,h.id)
        await s.copy(response.command,'已复制 APT 命令。请在管理员终端审阅执行后重新扫描。')
        return
      }
      s.busy='正在应用并验证 '+label+'…'
      try {
        const result=await request<{message:string}>('apply',fields,h.id)
        messages.push(label+' · '+result.message+(p.tool==='apt'&&p.mode==='restore'?'，请重新运行 apt-get update':''))
        if(h.id===id)delete choices.value[p.tool]
      }catch(e){
        messages.push(label+' · 失败 · '+String(e))
        if(batch.value)stopped.add(h.id)
      }
    }
    if(here()){
      await s.refresh()
      if(chosen.some(p=>p.host.id===id)){
        try{await scan()}catch{messages.push('请重新扫描以核对结果')}
      }
    }
    summary.value=messages.join('\n')
  }
  const state=reactive({profile:'',item,host,tab,tool,venv,report,scanned,interrupted,tunnel,samples,results,choices,plans,preview,summary,batch,
    connected,scan,reconnect,quick,test,prepare,preflight,apply})
  provide(key,state)
  return state
}
