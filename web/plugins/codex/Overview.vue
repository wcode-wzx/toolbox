<script setup lang="ts">
import {onActivated,onDeactivated,ref,watch} from 'vue'
import {action,type Summary} from './api'
const props=defineProps<{started:boolean;visible:boolean}>()
const mounted=ref(true), summary=ref<Summary|null>(null)
onActivated(()=>mounted.value=true)
onDeactivated(()=>mounted.value=false)
watch(()=>mounted.value && props.started && props.visible,(on,_,cleanup)=>{
  if (!on) return
  let stopped=false, timer:number
  cleanup(()=>{stopped=true;clearTimeout(timer)})
  async function update(){
    const next=await action<Summary|null>('overview').catch(()=>null)
    if (!stopped){summary.value=next;timer=window.setTimeout(update,5000)}
  }
  update()
},{immediate:true})
</script>
<template>
  <p v-if="!started || !summary">打开账号管家后可查看本机账号和目录数量</p>
  <template v-else>
    <div class="metrics">
      <span><b>{{summary.total}}</b>{{summary.demo?'示例账号':'账号'}}</span>
      <span><b>{{summary.available}}</b>可切换</span>
      <span><b>{{summary.projects ?? '—'}}</b>当前目录</span>
    </div>
    <p v-if="summary.pending" class="error">工作区有未完成的操作</p>
  </template>
</template>
