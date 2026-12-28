<script setup lang="ts">
import {computed,ref,watch} from 'vue'
import {Network,Plus,Server,Trash2} from 'lucide-vue-next'
import {api,newHost,running,session,type Host} from './session'
import {templates} from './library'
import ProxyFields from './ProxyFields.vue'
import PortCheck from './PortCheck.vue'
const s=session()
const host=ref<Host>(s.current?JSON.parse(JSON.stringify(s.current.host)):newHost())
if(s.suggested) {host.value.remote_port=s.suggested;s.suggested=0;s.dirty=true}
const template=ref('')
const options=templates()
const payload=computed(()=>({...host.value,ssh_alias:null,identity_file:host.value.identity_file||null,ssh_config:host.value.ssh_config||null,proxy_jump:host.value.proxy_jump||null,applied_changes:[]}))
watch([host,template],()=>s.dirty=true,{deep:true})
function save(){
  s.run('正在保存主机…',async()=>{
    await api('save_host',{host:payload.value})
    await s.refresh()
    s.dirty=false
    s.id=host.value.id
    s.template=template.value
    s.page=template.value?'mirrors':'hosts'
    s.notify('主机已保存')
  })
}
</script>
<template>
  <form id="host-form" @submit.prevent="save">
    <fieldset :disabled="!!s.busy">
      <input type="hidden" id="id" :value="host.id"/>
      <section class="pg-panel">
        <header><h2><Server/>SSH 连接</h2><button v-if="s.current" type="button" class="outline" :disabled="s.dirty" @click="s.command(s.current,'test_ssh')">测试 SSH</button></header>
        <div class="pg-grid">
          <label>显示名称<input id="name" v-model.trim="host.name" placeholder="开发服务器" required/></label>
          <label>服务器地址<input id="host" v-model.trim="host.host" placeholder="server.example.com" required/></label>
          <label>用户名<input id="username" v-model.trim="host.username" placeholder="root" required/></label>
          <label>SSH 端口<input v-model.number="host.port" type="number" min="1" max="65535" required/></label>
          <label class="wide">私钥路径<input v-model.trim="host.identity_file" placeholder="留空使用 SSH Agent"/></label>
        </div>
        <details><summary>SSH 高级选项</summary><div class="pg-grid">
          <label>SSH Config 路径<input v-model.trim="host.ssh_config" placeholder="~/.ssh/config"/></label>
          <label>ProxyJump 跳板机<input v-model.trim="host.proxy_jump" placeholder="user@host:port"/></label>
        </div></details>
      </section>
      <section class="pg-panel">
        <header><h2><Network/>本机代理</h2><p>{{host.local_proxy.host}}:{{host.local_proxy.port}} → 127.0.0.1:{{host.remote_port}}</p></header>
        <div class="pg-grid pg-proxy"><ProxyFields :proxy="host.local_proxy"/>
          <label>远程监听端口<input id="remote-port" type="number" min="1" max="65535" required v-model.number="host.remote_port"/></label>
        </div>
        <PortCheck :protected-shell="host.applied_changes.some(c=>c.target==='shell')" :host="payload" :disabled="s.current && running(s.current)" @use="host.remote_port=$event"/>
      </section>
      <section class="pg-panel">
        <h2>连接策略</h2>
        <div class="line"><div class="info">启动时自动连接<p>启动 ProxyGo 时开启这台主机的隧道</p></div>
          <button type="button" role="switch" aria-label="启动时自动连接" :aria-checked="host.auto_connect" @click="host.auto_connect=!host.auto_connect"/>
        </div>
        <div class="line"><div class="info">自动重连<p>断线后逐步延长重试间隔，最长 60 秒</p></div>
          <button type="button" role="switch" aria-label="自动重连" :aria-checked="host.auto_reconnect" @click="host.auto_reconnect=!host.auto_reconnect"/>
        </div>
        <template v-if="!s.id">
          <label>初始化环境<select v-model="template"><option value="">仅保存主机</option><option v-for="p in options" :key="p.name">{{p.name}}</option></select></label>
          <p>选择模板后，保存时将通过 SSH 预检软件源。确认后才写入远程配置。</p>
        </template>
      </section>
      <section class="pg-panel">
        <header><h2>代理测试目标</h2><button type="button" class="outline" @click="host.proxy_tests.push({id:'test-'+Date.now(),icon:'●',name:'新测试',url:'https://'})"><Plus/>添加目标</button></header>
        <div v-for="(test,i) in host.proxy_tests" :key="test.id" class="pg-grid pg-tests">
          <label>图标<input v-model.trim="test.icon" maxlength="8"/></label><label>名称<input v-model.trim="test.name" maxlength="64" required/></label>
          <label>测试地址<input type="url" v-model.trim="test.url" maxlength="2048" required/></label>
          <button type="button" title="删除测试目标" @click="host.proxy_tests.splice(i,1)"><Trash2/></button>
        </div>
      </section>
      <footer class="actions"><button type="button" @click="s.go('hosts')">取消</button><button class="primary">保存主机</button></footer>
    </fieldset>
  </form>
</template>
