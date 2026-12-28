<script setup lang="ts">
import {computed,onMounted,ref,watch} from 'vue'
import {X} from 'lucide-vue-next'
import {api,newHost,session,type ProxyEndpoint} from './session'
import ProxyFields from './ProxyFields.vue'
type Candidate={alias:string,username:string,hostname:string,port:number,proxy_jump?:string,warning?:string,existing_id?:string,importable:boolean}
type Row={candidate:Candidate,proxy:ProxyEndpoint,remote_port:number,fixed:boolean,selected:boolean}
const emit=defineEmits<{close:[]}>()
const s=session(),dialog=ref<HTMLDialogElement>(),path=ref('~/.ssh/config')
const proxy=ref(newHost().local_proxy),start=ref(18080),rows=ref<Row[]>([])
const detected=ref<{proxy:ProxyEndpoint,source:string}[]>([])
const busy=ref(''),error=ref('')
const selected=computed(()=>rows.value.filter(r=>r.selected))
const invalid=computed(()=>selected.value.some(r=>!r.remote_port || r.remote_port>65535))
watch(proxy,()=>{for(const row of selected.value) row.proxy={...proxy.value}},{deep:true})
watch([selected,start,()=>rows.value.map(r=>r.fixed?r.remote_port:0).join(',')],()=>{
  const used=new Set(s.hosts.map(h=>h.host.remote_port))
  for(const r of selected.value) if(r.fixed) used.add(r.remote_port)
  let next=Number(start.value)
  for(const r of selected.value) if(!r.fixed){
    while(used.has(next)) next++
    r.remote_port=next++
  }
})
onMounted(async()=>{
  dialog.value?.showModal()
  try {detected.value=await api('detect_proxies')}catch{ /* Manual entry remains available. */ }
})
async function run(action:'choose'|'scan'|'import'){
  if(busy.value) return
  busy.value=action
  error.value=''
  try {
    if(action==='choose') {
      path.value=await api('choose_ssh_config')
      rows.value=[]
    } else if(action==='scan'){
      rows.value=[]
      const data=await api<{path:string,hosts:Candidate[]}>('scan_ssh_config',{path:path.value})
      path.value=data.path
      rows.value=data.hosts.map(candidate=>{
        const h=s.hosts.find(h=>h.host.id===candidate.existing_id)?.host
        return {candidate,proxy:{...h?.local_proxy||proxy.value},remote_port:h?.remote_port||0,fixed:!!h,selected:candidate.importable&&!candidate.existing_id}
      })
      if(!rows.value.length)error.value='未找到具体的 Host 别名'
    } else {
      const items=selected.value.map(({candidate,proxy,remote_port})=>({candidate,proxy,remote_port,overwrite:!!candidate.existing_id}))
      const result=await api<{imported:number,skipped:number}>('import_ssh_hosts',{items})
      await s.refresh()
      s.notify('已导入 '+result.imported+' 台主机，跳过 '+result.skipped+' 台')
      emit('close')
    }
  }catch(e){error.value=String(e)}
  finally{busy.value=''}
}
</script>
<template>
  <dialog class="pg-large" ref="dialog" @cancel.prevent="!busy && emit('close')">
    <form @submit.prevent="run('import')"><fieldset :disabled="!!busy">
      <header><h2>从 SSH Config 导入</h2><button type="button" title="关闭" @click="emit('close')"><X/></button></header>
      <p>只扫描你信任的 SSH 配置文件。导入会保存路径，不会复制私钥内容。</p>
      <div class="pg-inline pg-end">
        <label class="info">SSH Config 路径<input v-model.trim="path" @input="rows=[]" required/></label>
        <button type="button" class="outline" @click="run('choose')">选择文件</button>
        <button type="button" class="outline" @click="run('scan')">{{busy==='scan'?'正在扫描…':'扫描主机'}}</button>
      </div>
      <h3>本机代理</h3>
      <div class="pg-inline"><button class="pg-tag" type="button" v-for="d in detected" :key="d.source+d.proxy.port" @click="proxy={...d.proxy}">{{d.proxy.kind}} {{d.proxy.host}}:{{d.proxy.port}} · {{d.source}}</button></div>
      <div class="pg-grid pg-proxy"><ProxyFields :proxy="proxy"/><label>起始远程端口<input v-model.number="start" required type="number" min="1" max="65535"/></label></div>
      <p>修改上方代理会同步到已选主机。展开的主机可单独调整。</p>
      <section v-for="r in rows" :key="r.candidate.alias" class="pg-import">
        <label class="pg-inline"><input type="checkbox" :disabled="!r.candidate.importable" v-model="r.selected"/>
          <strong>{{r.candidate.alias}}</strong>{{r.candidate.username}}@{{r.candidate.hostname}}:{{r.candidate.port}}
          {{r.candidate.proxy_jump?' · ProxyJump '+r.candidate.proxy_jump:''}}
          <span class="pg-warn" v-if="r.candidate.existing_id">勾选将更新已有主机</span>
        </label>
        <p class="pg-warn" v-if="r.candidate.warning">{{r.candidate.warning}}</p>
        <div v-if="r.selected" class="pg-grid pg-proxy"><ProxyFields :proxy="r.proxy"/>
          <label>远程端口<input type="number" required min="1" max="65535" v-model.number="r.remote_port" @input="r.fixed=true"/></label>
        </div>
      </section>
      <p v-if="error||invalid" class="error">{{error||'没有可用端口，请调整起始端口'}}</p>
      <footer class="actions"><p class="info">已选择 {{selected.length}} / {{rows.length}} 台主机</p>
        <button type="button" @click="emit('close')">取消</button>
        <button class="primary" :disabled="invalid||!selected.length">确认导入</button>
      </footer>
    </fieldset></form>
  </dialog>
</template>
