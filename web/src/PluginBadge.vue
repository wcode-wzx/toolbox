<script setup lang="ts">
import {computed} from 'vue'
import type {Plugin} from './api'
import {reason, useToolbox} from './store'
import {runtime, tasks} from './activity'
const props = defineProps<{plugin:Plugin}>()
const store = useToolbox()
const label = computed(() => {
  const p = props.plugin
  if (store.opening.has(p.id)) return '启动中'
  if (!p.enabled || !p.available || p.error || !p.started) return reason(p)
  if (tasks.value[p.id]) return '执行中'
  return {running:'运行中', error:'需检查', busy:'执行中', idle:'空闲'}[runtime[p.id]?.state ?? 'idle']
})
</script>
<template>
  <span class="badge" :title="runtime[plugin.id]?.detail" :class="{
    live:plugin.started && !plugin.error,
    failed:plugin.error || runtime[plugin.id]?.state==='error',
    working:!!tasks[plugin.id]
  }">{{label}}</span>
</template>
