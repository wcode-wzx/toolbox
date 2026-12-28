<script setup lang="ts">
import {computed, nextTick, onBeforeUnmount, provide, ref, watch} from 'vue'
import {ui, useToolbox} from './store'
import {sleepingKey} from './activity'
import type {Plugin} from './api'

const props = defineProps<{plugin:Plugin, active:boolean}>()
const store = useToolbox()
const root = ref<HTMLElement>()
const id = props.plugin.id
const sleeping = computed(() => !props.active && !store.warm.includes(id))
provide(sleepingKey, sleeping)

// Keep the component tree (including drafts), let expensive views drop their rows and images.
const offsets = new Map<HTMLElement,number>()
function remember(event:Event) {
  if (!props.active || !(event.target instanceof HTMLElement)) return
  const node = event.target
  if (!offsets.has(node)) {
    for (const old of offsets.keys()) if (!root.value?.contains(old)) offsets.delete(old)
  }
  offsets.set(node,node.scrollTop)
}
watch(() => props.active, (active, _, cleanup) => {
  if (active) {
    store.touch(id)
    nextTick(() => {
      for (const [el, y] of offsets) {
        if (!root.value?.contains(el)) offsets.delete(el)
        else el.scrollTop = y
      }
    })
  } else {
    const timer = setTimeout(() => store.sleep(id), 120_000)
    cleanup(() => clearTimeout(timer))
  }
}, {immediate:true})
onBeforeUnmount(() => offsets.clear())
</script>

<template>
  <div ref="root" class="workspace-slot" v-show="active" @scroll.capture="remember">
    <component :is="ui(plugin).page" :active="active" v-bind="plugin.external?{plugin}:{}"/>
  </div>
</template>
