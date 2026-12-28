<script setup lang="ts">
import { useRoute } from 'vue-router'
import { ui, useToolbox } from './store'
const route = useRoute()
const store = useToolbox()
defineProps<{ visible: boolean }>()
</script>

<template>
  <section class="workspaces">
    <template v-for="p in store.enabled" :key="p.id">
      <component v-if="store.loaded.includes(p.id)" v-show="route.params.id === p.id"
        :is="ui(p).page" :active="visible && route.params.id === p.id" />
    </template>
  </section>
</template>
