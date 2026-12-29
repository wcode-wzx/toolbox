<script setup lang="ts">
import BroomIcon from './BroomIcon.vue'
import {useTask} from '../../src/activity'
import ConfirmDialog from '../../src/ConfirmDialog.vue'
import {useSleeping} from '../../src/activity'
const sleeping = useSleeping()
import {computed,onBeforeUnmount,ref,shallowRef,watch,watchEffect} from 'vue'
import {HardDrive,RefreshCw,Trash2} from 'lucide-vue-next'
import {createApi} from '../../src/api'
import {bytes,summary} from './summary'
import ToolPage from '../../src/ToolPage.vue'
const props=defineProps<{active:boolean}>()
const api=createApi('cache')
const confirming=ref(false)
type Target={id:string,name:string,available:boolean,cleanable:boolean,size_bytes:number,description:string,detail:string,path:string}
type Progress={percent:number,message:string}
const targets=shallowRef<Target[]>([]),ids=ref<string[]>([])
const scanId=ref(0),cancelling=ref(false),attempted=ref(false)
const busy=ref(''),scannedAt=ref(0),error=ref(''),progress=ref<Progress>()
const canClean=(t:Target)=>t.cleanable && t.available && t.size_bytes>0
const available=computed(()=>targets.value.filter(canClean))
const total=computed(()=>available.value.reduce((n,t)=>n+t.size_bytes,0))
function invalidate() {
  targets.value=[]
  ids.value=[]
  scanId.value=scannedAt.value=0
}
useTask('cache',()=>busy.value ? {
  label:cancelling.value?'正在取消…':busy.value, percent:progress.value?.percent,
  cancel:cancelling.value?undefined:cancel
}:undefined)
let preparing=false
async function cancel(){
  if(cancelling.value || !busy.value)return
  cancelling.value=true
  if(preparing)return
  try { await api('cancel') }
  catch(e){if(busy.value){error.value=String(e);cancelling.value=false}}
}
async function scan() {
  attempted.value=true
  busy.value='正在扫描…'
  cancelling.value=false
  error.value=''
  progress.value=undefined
  invalidate()
  try {
    const result=await api<{targets:Target[],scanned_at:number,scan_id:number}>('scan')
    targets.value=result.targets
    scanId.value=result.scan_id
    scannedAt.value=result.scanned_at
  }catch(e){error.value=String(e)}
  finally{busy.value='';cancelling.value=false}
}
watch(()=>props.active,active=>{
  if(!active)confirming.value=false
  else if(!attempted.value&&!busy.value)scan()
},{immediate:true})
let disposed=false
watchEffect(()=>{
  summary.value={busy:busy.value,failed:!!error.value,scannedAt:scannedAt.value,bytes:total.value,count:available.value.length}
})
onBeforeUnmount(()=>{disposed=true;summary.value=undefined})
const selected=computed(()=>available.value.filter(t=>ids.value.includes(t.id)))
const estimate=computed(()=>selected.value.reduce((n,t)=>n+t.size_bytes,0))
async function clean(){
  confirming.value=false
  if(!props.active||busy.value||!selected.value.length||!scanId.value)return
  const request={scan_id:scanId.value,ids:selected.value.map(t=>t.id)}
  busy.value='正在清理…'
  progress.value={percent:0,message:'正在核对清理目标…'}
  error.value=''
  preparing=true
  const unlisten=await window.__TAURI__?.event.listen<Progress>('cache:progress',e=>progress.value=e.payload).catch(()=>undefined)
  preparing=false
  try {
    if(disposed)return
    if(cancelling.value){
      progress.value=undefined
      error.value='已取消，未执行清理。'
      return
    }
    const result=await api<{items:{success:boolean,name:string,detail:string}[],total_bytes:number,cancelled:boolean}>('clean',{request})
    if(disposed)return
    if(result.cancelled){
      invalidate()
      progress.value=undefined
      error.value='清理已取消。已执行的操作无法撤销，请重新扫描确认结果。'
      return
    }
    const failed=result.items.filter(t=>!t.success)
    const skipped=request.ids.length-result.items.length
    await scan()
    const notes=[...failed.map(t=>t.name+' · '+t.detail),skipped>0?'其余 '+skipped+' 项未执行':'',error.value]
    error.value=notes.filter(Boolean).join('。')
    if(!failed.length)progress.value={percent:100,message:'已清理 '+bytes(result.total_bytes)}
  }catch(e){
    invalidate()
    progress.value=undefined
    error.value=String(e)
  }finally{busy.value='';cancelling.value=false;unlisten?.()}
}
</script>
<template>
  <ToolPage title="缓存清理" data-id="cache">
    <template #icon><BroomIcon/></template>
    <template #actions>
      <button v-if="busy" class="outline" :disabled="cancelling" @click="cancel">{{cancelling?'正在取消…':'取消任务'}}</button>
      <button v-else class="outline" @click="scan"><RefreshCw/>重新扫描</button>
      <button class="primary" :disabled="!!busy||!ids.length||!scanId" @click="confirming=true"><Trash2/>清理所选 {{ids.length||''}}</button>
    </template>
    <section class="pg-panel">
      <header><h2><HardDrive/>可回收 {{bytes(total)}}</h2><p>{{busy||'共 '+targets.length+' 项 · '+available.length+' 项可清理'}}</p></header>
      <div v-if="progress" class="pg-note">{{progress.message}} · {{progress.percent}}%<progress max="100" :value="progress.percent"/></div>
      <p v-if="error" class="error" role="alert">{{error}}</p>
      <p v-if="!targets.length && !busy && !error">没有发现可扫描的缓存。</p>
      <label v-for="t in sleeping ? [] : targets" :key="t.id" class="line">
        <input type="checkbox" v-model="ids" :value="t.id" :disabled="!!busy||!canClean(t)"/>
        <span class="info"><strong>{{t.name}}</strong><small>{{t.detail||t.description}}</small><small>{{t.path}}</small></span>
        {{t.available?bytes(t.size_bytes):'不可用'}}
      </label>
    </section>
    <ConfirmDialog :open="confirming" title="清理选中的缓存？" action="确认清理" danger
      :disabled="!!busy||!selected.length" @cancel="confirming=false" @confirm="clean">
      <p class="estimate">已选 {{selected.length}} 项，预计释放 {{bytes(estimate)}}。请核对清理位置。</p>
      <div class="line" v-for="t in selected" :key="t.id">
        <div class="info"><strong>{{t.name}}</strong><small>{{t.path}}</small></div>
        <span>{{bytes(t.size_bytes)}}</span>
      </div>
      <p>Docker、Kiri 仅清理构建缓存。取消任务会停止后续操作，已清理的内容无法恢复。</p>
    </ConfirmDialog>
  </ToolPage>
</template>
<style scoped>
.estimate{margin-bottom:12px}
</style>
