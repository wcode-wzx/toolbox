<script setup lang="ts">
import {onActivated, onDeactivated, ref, watch} from 'vue'
import {action, phases, type Status} from './api'
const props = defineProps<{started:boolean; visible:boolean}>()
const mounted = ref(true)
onActivated(() => mounted.value=true)
onDeactivated(() => mounted.value=false)
const state = ref<Status>()
const error = ref('')
watch(() => mounted.value && props.started && props.visible, (active, _, cleanup) => {
  if (!active) return
  let stopped = false
  let timer:number
  cleanup(() => { stopped=true; clearTimeout(timer) })
  async function update() {
    try {
      const result = await action<Status>('status')
      if (stopped) return
      state.value=result
      error.value=result.error
    } catch(e) { if (!stopped) error.value=String(e) }
    if (!stopped) timer=window.setTimeout(update, 3000)
  }
  update()
}, {immediate:true})
</script>
<template>
  <p v-if="!started">打开 Frameport 后可查看相机和传输状态</p>
  <p v-else-if="error" class="error">{{error}}</p>
  <div v-else-if="state" class="metrics">
    <span><b>{{state.demo?'演示相机':state.info?.model || '未连接'}}</b>相机</span>
    <span><b>{{state.browsing?'读卡中':state.auto?'已开启':'已关闭'}}</b>自动同步</span>
    <span><b>{{state.job ? phases[state.job.phase] : '空闲'}}</b>传输任务</span>
  </div>
</template>
