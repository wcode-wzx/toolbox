<script setup lang="ts">
import {ref, watch} from 'vue'
const props = defineProps<{open:boolean, title:string, action:string, danger?:boolean, disabled?:boolean}>()
const emit = defineEmits<{confirm:[], cancel:[]}>()
const dialog = ref<HTMLDialogElement>()
watch([dialog, () => props.open], ([el, open]) => {
  if (!el) return
  if (open && !el.open) el.showModal()
  else if (!open) el.close()
}, {flush:'post'})
</script>
<template>
  <dialog ref="dialog" :aria-label="title" @cancel.prevent="emit('cancel')">
    <h3>{{title}}</h3>
    <slot/>
    <footer class="actions">
      <button autofocus @click="emit('cancel')">取消</button>
      <button :class="danger?'danger':'primary'" :disabled="disabled" @click="emit('confirm')">{{action}}</button>
    </footer>
  </dialog>
</template>
