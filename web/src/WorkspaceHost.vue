<script setup lang="ts">
import { useRoute } from 'vue-router'
import WorkspaceSlot from './WorkspaceSlot.vue'
import { useToolbox } from './store'
const route = useRoute()
const store = useToolbox()
defineProps<{ visible: boolean }>()
</script>

<template>
  <section class="workspaces">
    <template v-for="p in store.enabled" :key="p.id">
      <WorkspaceSlot v-if="store.loaded.includes(p.id)" :plugin="p" :active="visible && route.params.id === p.id" />
    </template>
  </section>
</template>
