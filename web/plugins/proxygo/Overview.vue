<script lang="ts">
import { ref } from 'vue'
import { createApi } from '../../src/api'
const api = createApi('proxygo')
const summary = ref<{hosts:number, connected:number, pending:number, up:number, down:number}>()
const failure = ref('')
let readers = 0
let generation = 0
let timer: number
function subscribe() {
  if (++readers > 1) return
  const current = ++generation
  async function read() {
    try {
      const data = await api<NonNullable<typeof summary.value>>('overview')
      if (current === generation) {
        summary.value = data
        failure.value = ''
      }
    } catch(e) { if (current === generation) failure.value = String(e) }
    if (current === generation) timer = window.setTimeout(read, 2000)
  }
  read()
}
function unsubscribe() {
  if (--readers === 0) {
    generation++
    clearTimeout(timer)
    summary.value = undefined
    failure.value = ''
  }
}
function rate(n:number) {
  return n < 1024 ? n+' B/s' : n < 1048576 ? (n/1024).toFixed(1)+' KB/s' : (n/1048576).toFixed(1)+' MB/s'
}
</script>
<script setup lang="ts">
import { onActivated, onDeactivated, watchEffect } from 'vue'
const props = defineProps<{kind:string, started:boolean, visible:boolean}>()
const active = ref(true)
onActivated(() => {active.value=true})
onDeactivated(() => {active.value=false})
watchEffect(cleanup => {
  if (active.value && props.visible && props.started) {
    subscribe()
    cleanup(unsubscribe)
  }
})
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
