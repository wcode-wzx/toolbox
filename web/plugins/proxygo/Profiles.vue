<script setup lang="ts">
import {computed,ref} from 'vue'
import {session} from './session'
import {remote} from './remote'
import {defaults,library,names,providers,storageKey,templates,tools,type Tool,type Policy} from './library'
const s=session(),r=remote()
const list=ref(templates()),profile=ref({...list.value.find(v=>v.name===r.profile)||defaults[0]})
const dialog=ref<HTMLDialogElement>(),name=ref(''),error=ref('')
const custom=computed(()=>list.value.slice(defaults.length).some(v=>v.name===profile.value.name))
const ids=ref([r.host.id])
const picked=computed(()=>s.hosts.filter(h=>ids.value.includes(h.host.id)).map(h=>h.host))
function options(t:Tool){
  const repo=t==='apt'?r.report?.apt?.repo:'pypi'
  const rows:{label:string,value:Policy}[]=Object.entries(providers).map(([value,label])=>({value:value as Policy,label}))
  if(repo)for(const c of library(repo).custom)rows.push({value:{provider:'custom',repo,url:c.url},label:'自定义 · '+c.name})
  const v=profile.value[t]
  if(typeof v!=='string'&&!rows.some(c=>typeof c.value!=='string' && c.value.url===v.url && c.value.repo===v.repo))
    rows.push({value:v,label:'自定义 · '+v.url})
  return rows
}
async function save(action:'new'|'update'|'delete'){
  const next=list.value.slice(defaults.length).filter(item=>item.name!==profile.value.name||action==='new')
  if(action==='delete'){
    if(!await s.ask('删除模板「'+profile.value.name+'」？','仅删除本机模板，已应用的配置保持不变。','删除'))return
  }else{
    if(action==='new'&&(!name.value||list.value.some(p=>p.name===name.value)))return error.value='请输入未使用的模板名称'
    next.push({...profile.value,name:action==='new'?name.value:profile.value.name})
  }
  try {
    localStorage.setItem(storageKey,JSON.stringify(next))
    list.value=templates()
    profile.value={...action==='delete'?defaults[0]:next[next.length-1]}
    r.profile=profile.value.name
    dialog.value?.close()
    s.notify(action==='delete'?'已删除本机模板':'已保存本机模板')
  }catch(e){if(action==='new')error.value=String(e);else s.notify(String(e),true)}
}
</script>
<template>
  <section class="pg-panel">
    <header><h2>配置方案</h2>
      <div class="tools">
        <button v-if="custom" class="error" @click="save('delete')">删除模板</button>
        <button v-if="custom" @click="save('update')">保存修改</button>
        <button class="outline" @click="error=name='';dialog?.showModal()">另存为模板</button>
      </div>
    </header>
    <select :value="profile.name" aria-label="选择环境模板" @change="r.profile=($event.target as HTMLSelectElement).value;profile={...list.find(p=>p.name===r.profile)!}">
      <option v-for="item in list" :key="item.name">{{item.name}}</option>
    </select>
    <div class="pg-grid"><label v-for="t in tools" :key="t">{{names[t]}} 选源策略
      <select v-model="profile[t]"><option v-for="c in options(t)" :key="c.label" :value="c.value">{{c.label}}</option></select>
    </label></div>
    <p>自动优选会在每台服务器上验证官方源和国内镜像，选择直连延迟最低的可用地址。</p>
  </section>
  <section class="pg-panel">
    <header><h2>目标主机<small>{{picked.length}}</small></h2><button @click="ids=picked.length===s.hosts.length?[]:s.hosts.map(h=>h.host.id)">{{picked.length===s.hosts.length?'清空选择':'全选主机'}}</button></header>
    <label class="line" v-for="{host} in s.hosts" :key="host.id">
      <input type="checkbox" :value="host.id" v-model="ids"/>
      <span class="info"><strong>{{host.name}}</strong> · {{host.username}}@{{host.host}}:{{host.port}}</span>
      <span>pip · {{host.id===r.host.id && r.venv?r.venv:'当前用户'}}</span>
    </label>
    <footer><p>通过 SSH 预检，确认后仅写入勾选项。</p>
      <button class="primary" :disabled="!picked.length||tools.every(t=>profile[t]==='skip')" @click="s.run('正在预检…',()=>r.preflight(profile,picked))">预检变更</button>
    </footer>
  </section>
  <dialog ref="dialog"><form @submit.prevent="save('new')">
    <h3>另存为环境模板</h3><p>仅保存选源策略，服务器、凭据、环境路径和测速结果均会省略。</p>
    <label>模板名称<input maxlength="40" required v-model.trim="name"/></label><p class="error">{{error}}</p>
    <footer class="actions"><button type="button" @click="dialog?.close()">取消</button><button class="primary">保存模板</button></footer>
  </form></dialog>
</template>
