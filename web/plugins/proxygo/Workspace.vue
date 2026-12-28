<script setup lang="ts">
import {computed,ref,watch} from 'vue'
import {Activity,Boxes,Container,Download,Plus,RefreshCw,Server,Waypoints,X,ChevronLeft,LoaderCircle} from 'lucide-vue-next'
import {createSession,hostKey} from './session'
import Hosts from './Hosts.vue'
import HostForm from './HostForm.vue'
import ImportHosts from './ImportHosts.vue'
import Remote from './Remote.vue'
import './style.css'

const props=defineProps<{active:boolean}>()
const s=createSession(()=>props.active)
const menu=[
  {id:'hosts',name:'SSH 主机',icon:Server},
  {id:'connections',name:'连接监控',icon:Activity},
  {id:'mirrors',name:'镜像源管理',icon:Boxes},
  {id:'docker',name:'Docker 配置',icon:Container},
] as const
const detail=computed(()=>s.page==='edit'||s.page==='operations')
const remote=computed(()=>['operations','docker','mirrors'].includes(s.page))
const title=computed(()=>detail.value?s.page==='edit'?(s.id?'编辑主机':'新增主机'):s.current?.host.name:menu.find(m=>m.id===s.page)?.name)
const importing=ref(false), confirm=ref<HTMLDialogElement>(), scroll=ref<HTMLElement>()
watch(()=>s.question,q=>q?confirm.value?.showModal():confirm.value?.close(),{flush:'post'})
watch(()=>[s.page,s.id],()=>scroll.value?.scrollTo(0,0),{flush:'post'})
function selectHost(e:Event) {
  const select=e.target as HTMLSelectElement
  const id=select.value
  select.value=s.id
  s.go(s.page,id)
}
</script>
<template>
  <div class="pg plugin-workspace proxygo-workspace" data-id="proxygo">
    <aside class="plugin-nav">
      <div class="plugin-brand"><div class="app-icon"><Waypoints/></div><h3>ProxyGo</h3></div>
      <button v-for="m in menu" :key="m.id"
        :aria-current="(detail?'hosts':s.page)===m.id?'page':undefined"
        :disabled="!!s.busy" @click="s.go(m.id)">
        <component :is="m.icon"/>{{m.name}}<small v-if="m.id==='hosts'">{{s.hosts.length}}</small>
        <small v-if="m.id==='connections' && s.connected" class="live">{{s.connected}}</small>
      </button>
      <div class="pg-bottom">
        <span class="badge" :class="{live:s.connected}">{{s.connected}} / {{s.hosts.length}} 条隧道已连接</span>
        <p id="last-refresh">{{s.syncError?'同步失败':s.updated?'刚刚同步 · '+s.updated:'正在同步…'}}</p>
        <button v-if="s.page!=='hosts' && (s.page!=='edit'||s.id)" id="new-host" class="outline" :disabled="!!s.busy" @click="s.go('edit','')"><Plus/>新增主机</button>
      </div>
    </aside>
    <main ref="scroll" class="pg-scroll plugin-scroll">
      <div class="pg-page plugin-page">
        <header>
          <div class="pg-inline info">
            <button v-if="detail" title="返回主机列表" :disabled="!!s.busy" @click="s.go('hosts')"><ChevronLeft/></button>
            <h1 class="pg-ellipsis">{{title}}</h1>
            <span v-if="s.dirty" class="pg-tag">未保存</span>
          </div>
          <div class="tools" v-if="s.page==='hosts' || s.page==='connections'">
            <button class="outline" title="刷新主机状态" :disabled="s.refreshing" @click="s.refresh"><RefreshCw/>刷新</button>
            <template v-if="s.page==='hosts'">
              <button class="outline" @click="importing=true"><Download/>导入 SSH Config</button>
              <button class="primary" id="new-host" @click="s.go('edit','')"><Plus/>新增主机</button>
            </template>
          </div>
          <div v-if="remote && s.hosts.length" class="tools">
            <Server/><select aria-label="当前主机" :disabled="!!s.busy" :value="s.id" @change="selectHost">
              <option v-for="{host} in s.hosts" :value="host.id" :key="host.id">{{host.name}}</option>
            </select>
            <button class="outline" v-if="s.current" :disabled="!!s.busy" @click="s.go('edit')">编辑主机</button>
          </div>
          <button v-if="s.page==='edit'" class="primary" id="save-host" form="host-form" :disabled="!!s.busy">保存主机</button>
        </header>
        <div v-if="s.syncError" class="pg-note error">{{s.syncError}}<button :disabled="s.refreshing" @click="s.refresh">重试</button></div>
        <template v-if="s.page==='hosts'||s.page==='connections'">
          <Hosts v-if="s.updated" :key="s.page"/>
          <p v-else-if="!s.syncError" role="status">正在读取主机…</p>
        </template>
        <HostForm v-if="s.page==='edit'" :key="s.id"/>
        <div v-if="remote && !s.current" class="empty"><Server/><h3>先添加一台 SSH 主机</h3><p>保存后即可在这里选择主机。</p><button class="outline" @click="s.go('hosts')">管理主机</button></div>
        <Remote v-if="s.current" v-show="remote" :key="hostKey(s.current.host)" :item="s.current"/>
      </div>
    </main>
    <ImportHosts v-if="importing" @close="importing=false"/>
    <dialog ref="confirm" @cancel.prevent="s.question?.resolve(false)">
      <template v-if="s.question">
        <h3>{{s.question.title}}</h3><p>{{s.question.detail}}</p>
        <footer class="actions"><button @click="s.question.resolve(false)">取消</button>
          <button :class="s.question.danger?'danger':'primary'" @click="s.question.resolve(true)">{{s.question.action}}</button>
        </footer>
      </template>
    </dialog>
    <div v-if="s.notice || s.busy" class="pg-toast" :class="{error:s.notice?.error}" role="status">
      <LoaderCircle v-if="s.busy" class="pg-spin"/>{{s.notice?.text || s.busy}}
      <button v-if="s.notice" aria-label="关闭提示" @click="s.notice=undefined"><X/></button>
    </div>
  </div>
</template>
