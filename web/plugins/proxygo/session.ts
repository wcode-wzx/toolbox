import {computed, inject, onActivated, onDeactivated, onBeforeUnmount, provide, reactive, ref, shallowRef, watch, type InjectionKey} from 'vue'
import {runtime} from '../../src/activity'
import {createApi} from '../../src/api'

export const api=createApi('proxygo')
export type ProxyEndpoint={kind:'http'|'https'|'socks5',host:string,port:number}
export interface Host {
  id:string, name:string, host:string, username:string, port:number
  identity_file:string|null, ssh_config:string|null, ssh_alias?:string|null, proxy_jump:string|null
  remote_port:number, local_proxy:ProxyEndpoint, auto_connect:boolean, auto_reconnect:boolean
  applied_changes:{target:string,pending?:boolean,owner_id?:string}[]
  proxy_tests:{id:string,name:string,icon:string,url:string}[], docker_registry_mirrors:string[]
}
export const states={connected:'已连接',connecting:'连接中',reconnecting:'重连中',stopped:'已断开',neverconnected:'未连接'}
export interface Entry {
  host:Host, status:keyof typeof states, error?:string, retry_in?:number, forward_failed?:boolean
  connected_at?:number, disconnected_at?:number, reconnect_count:number, history?:{reason:string}[]
  traffic?:{up:number,down:number,up_rate:number,down_rate:number,samples:{up:number,down:number}[],streams:number[],error?:string}
}
export const running=(item:Entry)=>['connected','connecting','reconnecting'].includes(item.status)
export const hostKey=(h:Host)=>JSON.stringify([h.id,h.host,h.port,h.username,h.identity_file,h.ssh_config,h.ssh_alias,h.proxy_jump,h.remote_port,h.local_proxy,h.proxy_tests])
export const endpoint=(h:Host)=>(h.local_proxy.kind==='socks5'?'socks5h':h.local_proxy.kind)+'://127.0.0.1:'+h.remote_port
export const environment=(h:Host)=>'export '+['https_proxy','http_proxy','all_proxy'].map(k=>k+'='+endpoint(h)).join(' ')
export interface PortResult {port:number,state:'available'|'busy'|'denied'|'reserved',verified:boolean,suggestion?:number}
export function bytes(n=0) {
  let i=0
  while(n>=1024 && i<4){ n/=1024; i++ }
  return n.toFixed(i?1:0)+' '+['B','KB','MB','GB','TB'][i]
}
export function newHost():Host {
  return {
    id:'host-'+Date.now(),name:'',host:'',port:22,username:'',identity_file:null,ssh_config:null,proxy_jump:null,
    remote_port:18080,local_proxy:{kind:'http',host:'127.0.0.1',port:7890},auto_connect:false,auto_reconnect:true,
    applied_changes:[],docker_registry_mirrors:[],
    proxy_tests:[{id:'google',name:'Google',icon:'G',url:'https://www.google.com/generate_204'},{id:'github',name:'GitHub',icon:'⌘',url:'https://github.com/'}]
  }
}
export type Page='hosts'|'edit'|'operations'|'connections'|'mirrors'|'docker'
type Confirmation={title:string,detail:string,action:string,danger:boolean,resolve:(ok:boolean)=>void}
const key:InjectionKey<ReturnType<typeof createSession>>=Symbol('ProxyGo')
export const session=()=>inject(key)!
export function createSession(visible:()=>boolean) {
  const mounted=ref(true)
  const active=computed(()=>mounted.value && visible())
  const page=ref<Page>('hosts'), hosts=shallowRef<Entry[]>([]), id=ref('')
  const current=computed(()=>hosts.value.find(item=>item.host.id===id.value))
  const connected=computed(()=>hosts.value.filter(h=>h.status==='connected').length)
  const suggested=ref(0), dirty=ref(false), busy=ref(''), syncError=ref(''), updated=ref(''), template=ref('')
  const notice=ref<{text:string,error:boolean}>(), question=ref<Confirmation>()
  const checks=reactive(new Map<string,{key:string,result?:PortResult,error?:string}>())
  async function checkPort(host:Host) {
    const check=reactive<{key:string,result?:PortResult,error?:string}>({key:hostKey(host)})
    checks.set(host.id,check)
    try { check.result=await api<PortResult>('check_remote_port',{host}) }
    catch(e){check.error=String(e)}
  }
  const starting=new Set<string>()
  const refreshing=ref(false)
  let dismiss:number, version=0
  function notify(text:string,error=false) {
    clearTimeout(dismiss)
    notice.value={text,error}
    dismiss=window.setTimeout(()=>notice.value=undefined,6500)
  }
  function ask(title:string,detail:string,action:string,danger=true) {
    if (!active.value || question.value) return Promise.resolve(false)
    return new Promise<boolean>(resolve=>{
      question.value={title,detail,action,danger,resolve:ok=>{question.value=undefined;resolve(ok)}}
    })
  }
  async function copy(value:string,text='已复制到剪贴板') {
    try { await navigator.clipboard.writeText(value) }
    catch {
      const input=document.createElement('textarea')
      input.value=value
      document.body.append(input)
      input.select()
      try { if (!document.execCommand('copy')) throw Error() }
      catch { notify('无法写入剪贴板，请检查复制权限',true); return }
      finally { input.remove() }
    }
    notify(text)
  }
  async function readHosts(light:boolean) {
    if (light) {
      const cached = new Map(hosts.value.map(item=>[item.host.id,item.host]))
      const states = await api<(Omit<Entry,'host'> & {id:string})[]>('host_states',{detailed:page.value==='connections'})
      if (states.length===cached.size && states.every(row=>cached.has(row.id))) {
        return states.map(row=>({...row,host:cached.get(row.id)!}))
      }
    }
    return api<Entry[]>('list_hosts')
  }
  async function refresh(light=false) {
    const request=++version
    refreshing.value=true
    try {
      const items=await readHosts(light)
      if (request!==version) return
      hosts.value=items
      if(['mirrors','docker'].includes(page.value)&& !id.value && items.length)id.value=items[0].host.id
      syncError.value=''
      const byId = checks.size || starting.size ? new Map(items.map(item=>[item.host.id,item])) : undefined
      for(const key of checks.keys()){
        const item=byId?.get(key)
        if((!item && page.value!=='edit') || (item && running(item)))checks.delete(key)
      }
      for(const item of items) {
        if(active.value && item.forward_failed && checks.get(item.host.id)?.key!==hostKey(item.host))checkPort(item.host)
      }
      updated.value=new Date().toLocaleTimeString([],{hour:'2-digit',minute:'2-digit'})
      for (const key of starting) {
        const item=byId?.get(key)
        if (item?.status==='connecting') continue
        starting.delete(key)
        if (item) notify(item.host.name+' · '+states[item.status]+(item.error?' · '+item.error:''),item.status!=='connected')
      }
    } catch(e) { if(request===version) syncError.value=String(e) }
    finally { if(request===version) refreshing.value=false }
  }
  async function go(next:Page,hostId=id.value) {
    if (busy.value || question.value || next===page.value && hostId===id.value) return
    if (dirty.value && !await ask('放弃未保存的修改？','离开后，当前主机的修改将丢失。','放弃修改')) return
    dirty.value=false
    template.value=''
    id.value=hostId
    if(['mirrors','docker'].includes(next)&&!current.value)id.value=hosts.value[0]?.host.id||''
    page.value=next
  }
  async function run(label:string,work:()=>Promise<void>) {
    if(busy.value) return
    notice.value=undefined
    busy.value=label
    try { await work() }
    catch(e){notify(String(e),true)}
    finally{busy.value=''}
  }
  function command(item:Entry,cmd:string,params:Record<string,unknown>={}) {
    const id=item.host.id
    return run('正在处理 '+item.host.name+'…',async()=>{
      const result=await api<string>(cmd,{id,...params}).catch(async error=>{
        // A failed start can still change the tunnel to Stopped, ending its polling loop.
        if (cmd==='start_tunnel' || cmd==='stop_tunnel') await refresh(true)
        throw error
      })
      if(cmd==='start_tunnel') { starting.add(id);notify('正在等待 SSH 远程转发确认…') }
      if(cmd==='stop_tunnel') { starting.delete(id);notify('SSH 隧道已停止') }
      if(result) notify(result)
      await refresh()
    })
  }
  async function changeShell(item:Entry,apply:boolean){
    const h=item.host
    const applied=h.applied_changes.find(c=>c.target==='shell')
    const legacy=applied&&!applied.pending&&!applied.owner_id
    const title=apply?(legacy?'升级为命令模式':'安装 Shell 命令'):'移除并恢复'
    if(!await ask(title+' · '+h.name,apply?'将更新远程 ~/.bashrc，安装 pg 和 upg 命令。旧版自动代理将被替换，已有终端需重新登录。':'核对配置归属，移除本机标记的配置块并保留外部修改。',title,!apply))return
    run('正在处理 Shell 配置…',async()=>{
      try {
        const result=await api<string>(apply?'apply_shell':'remove_shell',{id:h.id})
        notify(apply?'已安装。新终端用 pg 开启、upg 关闭，已有终端请先执行 source ~/.bashrc。':result)
      }catch(e){
        if(!String(e).startsWith('Shell 配置冲突'))throw e
        if(await ask('Shell 配置冲突',String(e),'复制环境变量',false))await copy(environment(h))
      }finally{await refresh()}
    })
  }
  onActivated(()=>mounted.value=true)
  onDeactivated(()=>mounted.value=false)
  watch(active,enabled=>{
    if(!enabled) { question.value?.resolve(false); return }
    if (page.value!=='edit' || !updated.value) refresh()
  },{immediate:true})
  function poll() {
    if (active.value && page.value!=='edit' && !refreshing.value && !busy.value && hosts.value.length) refresh(true)
  }
  watch(()=>runtime.proxygo,poll)
  watch([active,page,()=>hosts.value.some(running)],([on,view,live],previous,cleanup)=>{
    if (!on || view==='edit') return
    if (previous[0] && previous[1]!==view) poll()
    // Streaming metrics only need a fast clock in the connection monitor.
    if (!live) return
    const timer=window.setInterval(poll,view==='connections'?1000:3000)
    cleanup(()=>clearInterval(timer))
  },{immediate:true})
  onBeforeUnmount(()=>{mounted.value=false;question.value?.resolve(false);clearTimeout(dismiss);version++})
  const state=reactive({page,hosts,id,current,active,connected,updated,refreshing,syncError,suggested,dirty,busy,template,notice,question,
    ask,notify,copy,refresh,go,run,command,changeShell,checks,checkPort})
  provide(key,state)
  return state
}
