<script setup lang="ts">
import {LoaderCircle, X} from 'lucide-vue-next'
defineProps<{error?:boolean, pending?:boolean, persistent?:boolean}>()
defineEmits<{close:[]}>()
</script>
<template>
  <div :class="{error}" :role="error?'alert':'status'">
    <LoaderCircle v-if="pending" class="loading-icon"/>
    <slot/>
    <button v-if="!persistent" aria-label="关闭提示" @click="$emit('close')"><X/></button>
  </div>
</template>
