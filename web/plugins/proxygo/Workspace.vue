<script setup lang="ts">
import { onMounted, onUnmounted, onDeactivated, onActivated, ref, watch } from 'vue'
import { createApi } from '../../src/api'
import { mountWorkspace } from './app'
import markup from './workspace.html?raw'
import base from './styles.css?inline'
import mirrors from './mirrors.css?inline'
import health from './local-health.css?inline'
import cache from './cache-cleanup.css?inline'
import theme from './theme.css?inline'

const props = defineProps<{active:boolean}>()
const container = ref<HTMLElement>()
let controller: ReturnType<typeof mountWorkspace> | undefined
let running = false
function setActive(active:boolean) {
  if (!controller || active === running) return
  running = active
  controller.setActive(active)
}
onMounted(() => {
  // Keep existing form IDs and selectors private while moving views to Vue.
  const root = container.value!.attachShadow({mode:'open'})
  const styles = document.createElement('style')
  styles.textContent = [base,mirrors,health,cache,theme].join('\n')
  root.innerHTML = markup
  root.prepend(styles)
  controller = mountWorkspace(root,createApi('proxygo'))
  setActive(props.active)
})
watch(() => props.active,setActive)
onActivated(() => setActive(props.active))
onDeactivated(() => setActive(false))
onUnmounted(() => controller?.dispose())
</script>
<template><div ref="container" class="proxygo-workspace" /></template>
