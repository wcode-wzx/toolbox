<script setup lang="ts">
import {RefreshCw} from 'lucide-vue-next'
import {summary,bytes,dateLabel} from './summary'
defineProps<{started:boolean}>()
</script>
<template>
  <p v-if="!started || !summary">打开垃圾清理后可查看扫描结果</p>
  <p v-else-if="summary.busy" role="status">{{summary.busy}}</p>
  <template v-else>
    <p v-if="summary.failed" class="error">请打开垃圾清理查看上次操作结果</p>
    <div v-else class="metrics">
      <span><b>{{bytes(summary.bytes)}}</b>预计可回收</span>
      <span><b>{{summary.free==null?'—':bytes(summary.free)}}</b>磁盘可用</span>
      <span><b>{{summary.count}} 项</b>可清理</span>
    </div>
    <footer>
      <span>上次扫描 {{dateLabel(summary.scannedAt)}}</span>
      <button v-if="summary.rescan" @click="summary.rescan()"><RefreshCw/>重新扫描</button>
    </footer>
  </template>
</template>
<style scoped>
footer{margin-top:10px;font-size:12px;color:var(--muted)}
button{color:var(--accent);min-height:24px;padding:2px}
button svg{width:14px;height:14px}
</style>
