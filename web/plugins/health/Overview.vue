<script setup lang="ts">
import {onActivated,onDeactivated,ref,watch} from 'vue'
import {createApi} from '../../src/api'

interface Overview {
  running:boolean
  minutes:number
  failed:boolean
  latest:{time:number, reachable:number, total:number, tun:boolean|null}|null
}

const props=defineProps<{started:boolean, visible:boolean}>()
const api=createApi('health')
const mounted=ref(true), summary=ref<Overview>(), failed=ref(false)
onActivated(()=>mounted.value=true)
onDeactivated(()=>mounted.value=false)

watch(()=>mounted.value && props.visible && props.started,(active,_,cleanup)=>{
  if(!active)return
  let stopped=false, timer:number
  cleanup(()=>{stopped=true;clearTimeout(timer)})
  async function update(){
    try{
      const next=await api<Overview>('overview')
      if(stopped)return
      summary.value=next
      failed.value=false
      if(next.running || next.minutes) timer=window.setTimeout(update,next.running?1500:5000)
    }catch{
      if(stopped)return
      failed.value=true
      timer=window.setTimeout(update,5000)
    }
  }
  update()
},{immediate:true})
</script>
<template>
  <p v-if="!started">打开本机体检后可查看检测结果</p>
  <p v-else-if="failed" class="error">暂时无法读取体检状态</p>
  <p v-else-if="!summary">正在读取…</p>
  <p v-else-if="summary.running">正在检测本机网络…</p>
  <p v-else-if="summary.failed" class="error">最近一次体检失败，请打开本机体检查看详情</p>
  <p v-else-if="!summary.latest">{{summary.minutes?'等待下一轮体检':'暂无记录，打开本机体检开始检测'}}</p>
  <div v-else class="metrics" :title="'最近体检 · '+new Date(summary.latest.time*1000).toLocaleString('zh-CN')">
    <span><b>{{summary.latest.total ? summary.latest.reachable+' / '+summary.latest.total : '—'}}</b>网站可达</span>
    <span><b>{{summary.latest.tun===null?'未知':summary.latest.tun?'已开启':'未开启'}}</b>TUN</span>
    <span><b>{{summary.minutes?summary.minutes+' 分钟':'未开启'}}</b>定时监测</span>
  </div>
</template>
