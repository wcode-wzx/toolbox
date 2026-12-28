<script setup lang="ts">
import {computed} from 'vue'
import {FolderOpen,ShieldCheck,SquareTerminal,FlaskConical} from 'lucide-vue-next'
import {action,type Model} from './api'
import type {Session} from './session'
const {s,m}=defineProps<{s:Session;m:Model}>()
const form=computed(()=>s.clientDraft!)
async function pick(){
  try {
    const draft=form.value
    const chosen=await action<string|null>('pick',s.payload({kind:'client'}))
    if (chosen && draft===form.value) draft.path=chosen
  }catch(e){s.error=String(e)}
}
</script>
<template>
  <div class="cx-panel">
    <h2><SquareTerminal/>桌面客户端</h2>
    <p>设置仅用于当前工作区。macOS 可选择 Codex.app 或集成 Codex 的 ChatGPT.app。</p>
    <div class="cx-toolbar">
      <input :value="form.path || '自动查找桌面客户端'" readonly aria-label="客户端路径">
      <button class="outline" :disabled="m.demo || !!s.busy" @click="pick"><FolderOpen/>选择客户端</button>
      <button :disabled="m.demo || !form.path || !!s.busy" @click="form.path=null">恢复默认</button>
    </div>
    <div class="line"><div><strong>切换后启动客户端</strong><p>使用当前工作区的两个状态目录启动。</p></div>
      <button role="switch" aria-label="切换后启动客户端" :disabled="m.demo || !!s.busy" :aria-checked="form.auto_start" @click="form.auto_start=!form.auto_start"/></div>
    <div class="line"><div><strong>切换前提示退出</strong><p>关闭后需手动退出正在运行的桌面端。</p></div>
      <button role="switch" aria-label="切换前提示退出" :disabled="m.demo || !!s.busy" :aria-checked="form.offer_quit" @click="form.offer_quit=!form.offer_quit"/></div>
    <div class="actions">
      <template v-if="s.clientDirty"><span class="cx-pill">未保存</span>
        <button class="outline" :disabled="!!s.busy" @click="s.discardClientDraft()">放弃修改</button>
      </template>
      <button class="primary" :disabled="m.demo || !!s.busy || !s.clientDirty" @click="s.run('client',{settings:{...form}})">保存客户端设置</button></div>
  </div>
  <div class="cx-panel">
    <h2><ShieldCheck/>登录与隐私</h2>
    <div class="line"><div><strong>刷新时自动保存当前登录</strong>
      <p>保存到本机私有目录，沿用独立版登录库。已手动移除的登录不会重新保存。</p></div>
      <button role="switch" aria-label="刷新时自动保存当前登录" :disabled="m.demo || !!s.busy" :aria-checked="m.autoSave" @click="s.run('autoSave',{enabled:!m.autoSave})"/></div>
    <div class="line"><div><strong>退出当前登录</strong><p>同时移除当前账号的本机登录副本，保留其他账号。</p></div>
      <button class="outline error" :disabled="m.demo || !!s.busy || !m.current" @click="s.run('logout')">退出登录</button></div>
    <div class="line"><div><strong>隔离示例</strong><p>可在临时目录中测试快照、恢复和撤销，离开时清理。</p></div>
      <button class="outline" :disabled="!!s.busy" @click="s.run(m.demo?'local':'demo')"><FlaskConical/>{{m.demo?'结束示例':'打开示例'}}</button></div>
  </div>
</template>
