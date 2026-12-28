<script setup lang="ts">
import {computed,onBeforeUnmount,ref,watch} from 'vue'
import {HardDrive,RefreshCw,Trash2} from 'lucide-vue-next'
import {api,bytes,session} from './session'
type Target={id:string,name:string,available:boolean,cleanable:boolean,size_bytes:number,description:string,detail:string,path:string}
type Progress={percent:number,message:string}
const s=session(),targets=ref<Target[]>([]),ids=ref<string[]>([])
const busy=ref(''),scanned=ref(false),error=ref(''),progress=ref<Progress>()
const available=computed(()=>targets.value.filter(t=>t.cleanable && t.available && t.size_bytes))
const total=computed(()=>available.value.reduce((n,t)=>n+t.size_bytes,0))
async function scan() {
  busy.value='正在扫描…'
  error.value=''
  progress.value=undefined
  ids.value=[]
  try {
    targets.value=(await api<{targets:Target[]}>('cache_scan')).targets
    scanned.value=true
  }catch(e){targets.value=[];error.value=String(e)}
  finally{busy.value=''}
}
watch(()=>s.active && s.page==='cache',v=>{if(v&&!scanned.value&&!busy.value)scan()},{immediate:true})
let disposed=false
onBeforeUnmount(()=>disposed=true)
async function clean(){
  const selected=available.value.filter(t=>ids.value.includes(t.id))
  if(!selected.length||!await s.ask('清理选中的缓存？','将清理 '+selected.map(t=>t.name).join('、')+'。Docker、Kiri 只处理构建缓存，其他项目只删除缓存文件。','确认清理'))return
  busy.value='正在清理…'
  progress.value={percent:0,message:'准备清理…'}
  error.value=''
  const unlisten=await window.__TAURI__?.event.listen<Progress>('proxygo:cache-progress',e=>progress.value=e.payload).catch(()=>undefined)
  try {
    if(disposed)return
    const result=await api<{items:{success:boolean,name:string,detail:string}[],total_bytes:number}>('cache_clean',{request:{ids:selected.map(t=>t.id)}})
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
  <section>
    <Teleport to="#pg-actions" v-if="s.page==='cache'">
      <button class="outline" :disabled="!!busy" @click="scan"><RefreshCw/>重新扫描</button>
      <button class="primary" :disabled="!!busy||!ids.length" @click="clean"><Trash2/>清理所选 {{ids.length||''}}</button>
    </Teleport>
    <section class="pg-panel">
      <header><h2><HardDrive/>可回收 {{bytes(total)}}</h2><p>{{busy||'共 '+targets.length+' 项 · '+available.length+' 项可清理'}}</p></header>
      <div v-if="progress" class="pg-note">{{progress.message}} · {{progress.percent}}%<progress max="100" :value="progress.percent"/></div>
      <p v-if="error" class="error">{{error}}</p>
      <p v-if="!targets.length && !busy && !error">没有发现可扫描的缓存。</p>
      <label v-for="t in targets" :key="t.id" class="line">
        <input type="checkbox" v-model="ids" :value="t.id" :disabled="!!busy||!available.includes(t)"/>
        <span class="info"><strong>{{t.name}}</strong><small>{{t.detail||t.description}}</small><small>{{t.path}}</small></span>
        {{t.available?bytes(t.size_bytes):'不可用'}}
      </label>
    </section>
  </section>
</template>
