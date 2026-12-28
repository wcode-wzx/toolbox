<script lang="ts">
import {createWidgetSource} from '../../src/widgetSource'
import {action,type Summary} from './api'
const useSummary=createWidgetSource('codex',()=>action<Summary|null>('overview'), 30000)
</script>
<script setup lang="ts">
const props=defineProps<{started:boolean, visible:boolean}>()
const {summary, failure}=useSummary(props)
const percent=(value:number|null)=>value==null?'—':value+'%'
</script>
<template>
  <p v-if="failure" class="error">暂时无法读取账号状态</p>
  <p v-else-if="started && summary===undefined">正在读取…</p>
  <p v-else-if="!started || !summary">打开账号管家后可查看周额度和五小时额度</p>
  <template v-else>
    <div class="metrics" title="各账号剩余百分比之和，包含未重置的缓存额度">
      <span><b>{{summary.total}}</b>{{summary.demo?'示例账号':'账号'}}</span>
      <span><b>{{percent(summary.weeklyRemaining)}}</b>周额度</span>
      <span><b>{{percent(summary.fiveHourRemaining)}}</b>五小时额度</span>
    </div>
    <p class="cx-summary">
      <span>可切换 {{summary.available}} · 当前目录 {{summary.projects ?? '—'}}</span>
      <span>{{summary.weeklyRemaining==null && summary.fiveHourRemaining==null?'暂无有效额度，请刷新':'剩余合计（含缓存）'}}</span>
    </p>
    <p v-if="summary.pending" class="error">工作区有未完成的操作</p>
  </template>
</template>
<style scoped>
.cx-summary{display:flex;justify-content:space-between;flex-wrap:wrap;gap:4px 12px;margin-top:10px;font-size:12px}
</style>
