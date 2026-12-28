<script lang="ts">
import {createWidgetSource} from '../../src/widgetSource'
import {createApi} from '../../src/api'
interface Overview {
  running:boolean
  minutes:number
  failed:boolean
  latest:{time:number, reachable:number, total:number, tun:boolean|null}|null
}

const api=createApi('health')
const useSummary=createWidgetSource('health',()=>api<Overview>('overview'),
  next=>next.running ? 3000 : next.minutes ? 30000 : 0)
</script>
<script setup lang="ts">
const props=defineProps<{started:boolean, visible:boolean}>()
const {summary, failure}=useSummary(props)
</script>
<template>
  <p v-if="!started">打开本机体检后可查看检测结果</p>
  <p v-else-if="failure" class="error">暂时无法读取体检状态</p>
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
