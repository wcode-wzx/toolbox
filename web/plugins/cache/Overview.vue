<script setup lang="ts">
import {summary,bytes} from './summary'
defineProps<{started:boolean}>()
const clock=(seconds:number)=>new Date(seconds*1000).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit',hour12:false})
</script>
<template>
  <p v-if="!started || !summary">打开缓存清理后可查看扫描结果</p>
  <p v-else-if="summary.busy">{{summary.busy}}</p>
  <p v-else-if="summary.failed" class="error">部分操作失败，请打开缓存清理查看详情</p>
  <div v-else class="metrics" :title="'最近扫描 · '+new Date(summary.scannedAt*1000).toLocaleString('zh-CN')">
    <span><b>{{bytes(summary.bytes)}}</b>可回收空间</span>
    <span><b>{{summary.count}} 项</b>可清理</span>
    <span><b>{{summary.scannedAt?clock(summary.scannedAt):'—'}}</b>最近扫描</span>
  </div>
</template>
