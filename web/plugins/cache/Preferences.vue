<script setup lang="ts">
import {ref} from 'vue'
import {scopes,type Options} from './model'
const props=defineProps<{options:Options,busy:boolean}>()
const emit=defineEmits<{save:[value:Options]}>()
const draft=ref({...props.options})
const protection=ref(props.options.exclude.join('\n'))
const error=ref('')
function submit(){
  const exclude=[...new Set(protection.value.split('\n').map(s=>s.trim()).filter(Boolean))]
  if(exclude.length>100||exclude.some(line=>!line.startsWith('~/')||line.length<=2||line.length>1024||line.split('/').includes('..')||/[*?]/.test(line))){
    error.value='最多 100 条路径。以 ~/ 开头，不支持通配符或上级目录。'
    return
  }
  emit('save',{...draft.value,exclude})
}
</script>
<template>
  <section class="pg-panel">
    <h2>扫描范围</h2>
    <p>默认检查开发缓存、浏览器和编辑器缓存、用户日志与临时文件。以下范围按需开启。</p>
    <div v-for="s in scopes" :key="s.key" class="line">
      <div class="info"><strong>{{s.label}}</strong><small>{{s.hint}}</small></div>
      <button role="switch" :aria-label="s.label" :aria-checked="draft[s.key]" :disabled="busy" @click="draft[s.key]=!draft[s.key]"/>
    </div>
  </section>
  <section class="pg-panel">
    <h2>保护路径</h2>
    <p>每行填写一个用户目录内的路径。包含保护项的目录会整体跳过。此设置仅用于文件扫描，不适用于容器命令。</p>
    <textarea v-model="protection" aria-label="保护路径" :disabled="busy" rows="4" placeholder="~/Projects/重要项目&#10;~/Downloads/保留"/>
    <p v-if="error" role="alert" class="error">{{error}}</p>
    <footer><small>保存后重新扫描，清空当前勾选。</small><button class="primary" :disabled="busy" @click="submit">保存并扫描</button></footer>
  </section>
</template>
<style scoped>
textarea{width:100%;resize:vertical;padding:10px;background:var(--canvas);border:1px solid var(--border);border-radius:9px;font:inherit;color:inherit}
small{line-height:1.65}
</style>
