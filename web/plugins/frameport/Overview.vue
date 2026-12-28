<script lang="ts">
import {createWidgetSource} from '../../src/widgetSource'
import {action, phases, type Status} from './api'
const useSummary=createWidgetSource('frameport',()=>action<Status>('status'), value=>value.job || value.auto ? 3000 : 30000)
</script>
<script setup lang="ts">
const props=defineProps<{started:boolean, visible:boolean}>()
const {summary, failure}=useSummary(props)
</script>
<template>
  <p v-if="!started">打开 Frameport 后可查看相机和传输状态</p>
  <p v-else-if="failure || summary?.error" class="error">{{failure || summary?.error}}</p>
  <p v-else-if="!summary">正在读取…</p>
  <div v-else class="metrics">
    <span><b>{{summary.demo?'演示相机':summary.info?.model || '未连接'}}</b>相机</span>
    <span><b>{{summary.browsing?'读卡中':summary.auto?'已开启':'已关闭'}}</b>自动同步</span>
    <span><b>{{summary.job ? phases[summary.job.phase] : '空闲'}}</b>传输任务</span>
  </div>
</template>
