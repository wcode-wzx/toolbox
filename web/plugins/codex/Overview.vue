<script lang="ts">
import {createWidgetSource} from '../../src/widgetSource'
import {action,type Summary} from './api'
const useSummary=createWidgetSource('codex',()=>action<Summary|null>('overview'), 30000)
</script>
<script setup lang="ts">
const props=defineProps<{started:boolean, visible:boolean}>()
const {summary, failure}=useSummary(props)
</script>
<template>
  <p v-if="failure" class="error">暂时无法读取账号状态</p>
  <p v-else-if="started && summary===undefined">正在读取…</p>
  <p v-else-if="!started || !summary">打开账号管家后可查看本机账号和目录数量</p>
  <template v-else>
    <div class="metrics">
      <span><b>{{summary.total}}</b>{{summary.demo?'示例账号':'账号'}}</span>
      <span><b>{{summary.available}}</b>可切换</span>
      <span><b>{{summary.projects ?? '—'}}</b>当前目录</span>
    </div>
    <p v-if="summary.pending" class="error">工作区有未完成的操作</p>
  </template>
</template>
