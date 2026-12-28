<script lang="ts">
import {createWidgetSource} from '../../src/widgetSource'
import {createApi} from '../../src/api'
const api = createApi('proxygo')
interface Summary {hosts:number, connected:number, pending:number, up:number, down:number}
const useSummary=createWidgetSource('proxygo',()=>api<Summary>('overview'), value=>value.connected || value.pending ? 2000 : 30000)
function rate(n:number) {
  return n < 1024 ? n+' B/s' : n < 1048576 ? (n/1024).toFixed(1)+' KB/s' : (n/1048576).toFixed(1)+' MB/s'
}
</script>
<script setup lang="ts">
const props=defineProps<{started:boolean, visible:boolean, kind:string}>()
const {summary, failure}=useSummary(props)
</script>
<template>
  <p v-if="!started">打开 ProxyGo 后可查看状态</p>
  <p v-else-if="failure" class="error">{{failure}}</p>
  <p v-else-if="!summary">正在读取…</p>
  <div v-else-if="kind==='connections'" class="metrics">
    <div><b>{{summary.connected}} / {{summary.hosts}}</b>已连接</div>
    <div><b>{{summary.pending}}</b>连接中</div>
  </div>
  <div v-else class="metrics"><div><b>↑ {{rate(summary.up)}}</b>上传</div><div><b>↓ {{rate(summary.down)}}</b>下载</div></div>
</template>
