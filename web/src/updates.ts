import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { host } from './api'
import { useToolbox } from './store'

export const nativeIds=['proxygo','frameport','codex','health','cache','keyshare'] as const
export type NativeId=typeof nativeIds[number]
export const native=(id:string):id is NativeId=>nativeIds.some(key=>key===id)
type Channel = 'stable'|'beta'
export interface ComponentRow {
  id:'toolbox'|NativeId
  name:string
  version:string
  previous:string|null
  target:string|null
  warning:string|null
  requires:string|null
  removed:boolean
  downloaded:boolean
  notes:string|null
  size:number|null
}
interface Report {checked:number, channel:Channel, rows:ComponentRow[]}
export const actions={download:'下载',install:'更新',rollback:'回滚',remove:'卸载',restore:'重新安装'}
export type Action=keyof typeof actions
const key='toolbox.updates.v1'
function preferences(){
  try {return JSON.parse(localStorage.getItem(key)||'{}')||{}} catch {return {}}
}
export const useUpdates=defineStore('updates',()=>{
  const store=useToolbox()
  const saved=preferences()
  const channel=ref<Channel>(saved.channel==='beta'?'beta':'stable')
  const auto=ref(saved.auto!==false)
  const download=ref(saved.download===true)
  const report=ref<Report>()
  const count=computed(()=>report.value?.rows.filter(row=>row.target&&!row.removed).length||0)
  const pending=ref(''), failure=ref(''), message=ref('')
  watch([channel,auto,download],([channel,auto,download])=>{
    try {localStorage.setItem(key,JSON.stringify({channel,auto,download}))}
    catch {failure.value='更新偏好保存失败'}
  })
  const available=computed(()=>report.value?.rows.filter(row=>!row.removed&&row.target&&!row.requires)
    .sort((a,b)=>Number(a.id==='toolbox')-Number(b.id==='toolbox'))??[])
  async function execute(row:ComponentRow,action:Action){
    report.value=await host<Report>('apply_update',{request:{id:row.id,action,
      channel:channel.value,version:row.version,target:action==='rollback'?row.previous:row.target}})
    if(action!=='download'&&row.id!=='toolbox'){
      store.unload(row.id)
      await store.load()
    }
  }
  async function apply(row:ComponentRow,action:Action){
    if(pending.value||store.packageJob)return
    pending.value=row.name+' · '+actions[action]+'中'
    failure.value=message.value=''
    store.packageJob=row.id
    try {
      await execute(row,action)
      message.value=row.name+' 已'+actions[action]
    } catch(e){failure.value=String(e)}
    finally {pending.value='';store.packageJob=''}
  }
  async function batch(rows:ComponentRow[]){
    if(pending.value||store.packageJob||!rows.length)return
    const completed:string[]=[]
    let current=''
    failure.value=message.value=''
    try {
      // Validate the full batch before switching the first plugin. Install the
      // desktop bundle last because a successful host update restarts the app.
      for(const action of ['download','install'] as const){
        for(const [index,row] of rows.entries()){
          current=row.name
          store.packageJob=row.id
          pending.value=actions[action]+' '+current+' · '+(index+1)+' / '+rows.length
          await execute(row,action)
          if(action==='install')completed.push(current)
        }
      }
      message.value='已更新 '+completed.join('、')
    }catch(e){
      failure.value=(completed.length?'已更新 '+completed.join('、')+'，可逐项回滚。':'尚未切换任何版本。')+current+' 更新中止，'+String(e)
    }finally{pending.value='';store.packageJob=''}
  }
  async function check(refresh=false,next=channel.value){
    if(pending.value)return
    if(next!==channel.value){channel.value=next; report.value=undefined}
    pending.value=refresh?'正在检查更新…':'正在读取版本…'
    failure.value=message.value=''
    try {
      report.value=await host<Report>('updates',{channel:next,refresh})
      return true
    } catch(e){failure.value=String(e);return false}
    finally {pending.value=''}
  }
  async function background(){
    if(!auto.value||pending.value)return
    if(!report.value&&!await check())return
    if(Date.now()/1000-(report.value?.checked||0)<86400)return
    if(!await check(true)||!download.value)return
    for(const row of report.value?.rows||[]){
      if(!auto.value||!download.value||failure.value)break
      if(row.target&&!row.removed&&!row.downloaded&&!row.requires)await apply(row,'download')
    }
  }
  let timer:number, interval:number, off:(()=>void)|undefined
  async function start(){
    timer=window.setTimeout(background,60000)
    interval=window.setInterval(background,3600000)
    off=await window.__TAURI__?.event.listen<{phase:string}>('host:update-progress',e=>{
      if(pending.value)pending.value=e.payload.phase+'…'
    }).catch(()=>undefined)
  }
  function stop(){clearTimeout(timer);clearInterval(interval);off?.()}
  return {start,stop,count,available,batch,channel,auto,download,report,pending,message,failure,check,apply}
})
