<script setup lang="ts">
import {computed,onBeforeUnmount,ref,shallowRef,watch,watchEffect} from 'vue'
import {HardDrive,RefreshCw,Trash2} from 'lucide-vue-next'
import {createApi} from '../../src/api'
import {bytes,summary} from './summary'
import ToolPage from '../../src/ToolPage.vue'
const props=defineProps<{active:boolean}>()
const api=createApi('cache')
const dialog=ref<HTMLDialogElement>()
type Target={id:string,name:string,available:boolean,cleanable:boolean,size_bytes:number,description:string,detail:string,path:string}
type Progress={percent:number,message:string}
const targets=shallowRef<Target[]>([]),ids=ref<string[]>([])
const busy=ref(''),scannedAt=ref(0),error=ref(''),progress=ref<Progress>()
const canClean=(t:Target)=>t.cleanable && t.available && t.size_bytes>0
const available=computed(()=>targets.value.filter(canClean))
const total=computed(()=>available.value.reduce((n,t)=>n+t.size_bytes,0))
async function scan() {
  busy.value='正在扫描…'
  error.value=''
  progress.value=undefined
  ids.value=[]
  try {
    const result=await api<{targets:Target[],scanned_at:number}>('scan')
    targets.value=result.targets
    scannedAt.value=result.scanned_at
  }catch(e){targets.value=[];scannedAt.value=0;error.value=String(e)}
  finally{busy.value=''}
}
watch(()=>props.active,active=>{
  if(!active)dialog.value?.close()
  else if(!scannedAt.value&&!busy.value)scan()
},{immediate:true})
let disposed=false
watchEffect(()=>{
  summary.value={busy:busy.value,failed:!!error.value,scannedAt:scannedAt.value,bytes:total.value,count:available.value.length}
})
onBeforeUnmount(()=>{disposed=true;summary.value=undefined})
const selected=computed(()=>available.value.filter(t=>ids.value.includes(t.id)))
async function clean(){
  dialog.value?.close()
  if(!props.active||busy.value||!selected.value.length)return
  const request={ids:selected.value.map(t=>t.id)}
  busy.value='正在清理…'
  progress.value={percent:0,message:'准备清理…'}
  error.value=''
  const unlisten=await window.__TAURI__?.event.listen<Progress>('cache:progress',e=>progress.value=e.payload).catch(()=>undefined)
  try {
    if(disposed)return
    const result=await api<{items:{success:boolean,name:string,detail:string}[],total_bytes:number}>('clean',{request})
    const failed=result.items.filter(t=>!t.success)
    if(disposed)return
    await scan()
    progress.value={percent:100,message:'已清理 '+bytes(result.total_bytes)}
    error.value=[error.value,...failed.map(t=>t.name+' · '+t.detail)].filter(Boolean).join('。')
  }catch(e){progress.value=undefined;error.value=String(e)}
  finally{busy.value='';unlisten?.()}
}
</script>
<template>
  <ToolPage title="缓存清理" data-id="cache">
    <template #icon><HardDrive/></template>
    <template #actions>
      <button class="outline" :disabled="!!busy" @click="scan"><RefreshCw/>重新扫描</button>
      <button class="primary" :disabled="!!busy||!ids.length" @click="dialog?.showModal()"><Trash2/>清理所选 {{ids.length||''}}</button>
    </template>
    <section class="pg-panel">
      <header><h2><HardDrive/>可回收 {{bytes(total)}}</h2><p>{{busy||'共 '+targets.length+' 项 · '+available.length+' 项可清理'}}</p></header>
      <div v-if="progress" class="pg-note">{{progress.message}} · {{progress.percent}}%<progress max="100" :value="progress.percent"/></div>
      <p v-if="error" class="error">{{error}}</p>
      <p v-if="!targets.length && !busy && !error">没有发现可扫描的缓存。</p>
      <label v-for="t in targets" :key="t.id" class="line">
        <input type="checkbox" v-model="ids" :value="t.id" :disabled="!!busy||!canClean(t)"/>
        <span class="info"><strong>{{t.name}}</strong><small>{{t.detail||t.description}}</small><small>{{t.path}}</small></span>
        {{t.available?bytes(t.size_bytes):'不可用'}}
      </label>
    </section>
    <dialog ref="dialog" aria-labelledby="cache-confirm">
      <h3 id="cache-confirm">清理选中的缓存？</h3>
      <p>将清理 {{selected.map(t=>t.name).join('、')}}。Docker、Kiri 只处理构建缓存，其他项目只删除缓存文件。</p>
      <footer class="actions">
        <button @click="dialog?.close()">取消</button>
        <button class="danger" :disabled="!!busy||!selected.length" @click="clean">确认清理</button>
      </footer>
    </dialog>
  </ToolPage>
</template>
