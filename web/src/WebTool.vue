<script setup lang="ts">
import { ref } from 'vue'
import { Check, Copy, Play, ShieldCheck, Trash2 } from 'lucide-vue-next'
import { host, type Plugin } from './api'
const props=defineProps<{plugin:Plugin,active:boolean}>()
const input=ref('')
const output=ref('')
const busy=ref(false)
const failure=ref('')
const copied=ref(false)
async function run(){
  if (busy.value) return
  busy.value=true
  copied.value=false
  failure.value=''
  output.value=''
  try {
    output.value=await host<string>('run_web_plugin',{id:props.plugin.id,version:props.plugin.version,input:input.value})
  } catch(e) {failure.value=String(e)}
  finally {busy.value=false}
}
async function copy(){
  try {await navigator.clipboard.writeText(output.value);copied.value=true}
  catch {failure.value='无法访问剪贴板，请手动复制结果'}
}
</script>

<template>
  <div class="home">
    <div class="canvas">
      <header class="page-title">
        <div><h1>{{plugin.name}}</h1><p>{{plugin.description}}</p></div>
        <span class="subtle"><ShieldCheck/>Web 沙箱 · v{{plugin.version}}</span>
      </header>
      <div class="panes">
        <section class="card">
          <header><h2>输入</h2>
            <button :disabled="busy" @click="input='';output='';failure=''"><Trash2/>清空</button></header>
          <textarea v-model="input" aria-label="输入文本" placeholder="在这里输入文本" spellcheck="false"
            :disabled="busy" @keydown.meta.enter.prevent="run" @keydown.ctrl.enter.prevent="run"/>
          <button class="primary" :disabled="busy" @click="run"><Play/>{{busy?'处理中…':'运行'}}</button>
        </section>
        <section class="card">
          <header><h2>结果</h2><button :disabled="!output" @click="copy"><component :is="copied?Check:Copy"/>{{copied?'已复制':'复制'}}</button></header>
          <textarea aria-label="运行结果" :value="output" readonly placeholder="运行后在这里查看结果"/>
        </section>
      </div>
      <p v-if="failure" class="error" role="alert">{{failure}}</p>
      <p class="hint">仅在本机处理文本，输入和输出各限 256 KiB。按 ⌘ / Ctrl + Enter 运行。</p>
    </div>
  </div>
</template>

<style scoped>
.panes{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:18px}
textarea{box-sizing:border-box;resize:vertical;background:var(--canvas);border:1px solid var(--border);border-radius:9px;min-height:200px;height:38vh;color:var(--ink);font:14px/1.6 ui-monospace,monospace;padding:14px;outline-color:var(--accent);flex:1}
textarea::placeholder{color:var(--muted)}
.primary{margin-top:14px;align-self:flex-end;min-width:96px}
.subtle{display:flex;align-items:center;gap:6px}
.hint,.error{margin-top:16px}
</style>
