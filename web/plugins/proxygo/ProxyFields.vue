<script setup lang="ts">
import type {ProxyEndpoint} from './session'
defineProps<{proxy:ProxyEndpoint}>()
</script>
<template>
  <label>协议类型<select v-model="proxy.kind"><option value="http">HTTP</option><option value="https">HTTPS</option><option value="socks5">SOCKS5</option></select></label>
  <label>代理地址<input v-model.trim="proxy.host" required/></label>
  <label>代理端口<input v-model.number="proxy.port" type="number" min="1" max="65535" required/></label>
</template>
