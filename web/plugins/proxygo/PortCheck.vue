<script setup lang="ts">
import {computed} from 'vue'
import {session,hostKey,type Host} from './session'
const props=defineProps<{host:Host,automatic?:boolean,disabled?:boolean,protectedShell?:boolean}>()
defineEmits<{use:[port:number]}>()
const messages={available:'可以绑定',busy:'已被占用',denied:'没有绑定权限',reserved:'已由同一服务器的其他主机配置使用'}
const s=session()
const check=computed(()=>{
  const value=s.checks.get(props.host.id)
  return value?.key===hostKey(props.host)?value:undefined
})
const result=computed(()=>check.value?.result)
const pending=computed(()=>check.value && !check.value.error && !result.value)
</script>
<template>
  <div class="pg-inline">
    <button type="button" class="outline" :disabled="disabled||pending||!host.username||!host.host" @click="s.checkPort(host)">{{pending?'正在检测…':'检测远程端口'}}</button>
    <p v-if="check?.error" class="error">{{check.error}}</p>
    <p v-if="result">端口 {{result.port}} {{!result.verified && result.state==='available'?'未发现监听':messages[result.state]}}
      {{!result.verified?'· 仅检查监听列表':''}}{{automatic && result.state==='available'?' · 请检查 SSH 转发权限':''}}</p>
    <p v-if="result?.suggestion && protectedShell" class="pg-warn">更换端口前请移除并恢复 Shell 配置。</p>
    <button type="button" class="pg-tag" v-else-if="result?.suggestion" @click="$emit('use',result.suggestion)">使用建议端口 {{result.suggestion}}</button>
  </div>
</template>
