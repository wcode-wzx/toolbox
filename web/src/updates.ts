import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { host } from './api'
import { useToolbox } from './store'

type Channel = 'stable'|'beta'
export interface ComponentRow {
  id:'toolbox'|'health'|'cache'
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
  async function apply(row:ComponentRow,action:Action){
    if(pending.value)return
    pending.value=row.name+' · '+actions[action]+'中'
    failure.value=message.value=''
    try {
      report.value=await host<Report>('apply_update',{request:{id:row.id,action,
        channel:channel.value,version:row.version,target:action==='rollback'?row.previous:row.target}})
      if(action!=='download'&&row.id!=='toolbox'){
        store.release(row.id)
        await store.load()
      }
      message.value=row.name+' 已'+actions[action]
    } catch(e){failure.value=String(e)}
    finally {pending.value=''}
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
  return {start,stop,count,channel,auto,download,report,pending,message,failure,check,apply}
})
