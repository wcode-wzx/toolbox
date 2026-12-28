<script setup lang="ts">
import {computed} from 'vue'
import {session} from './session'
import {remote,siteKey,timing,type Row} from './remote'
import {names,tools} from './library'
const s=session(),r=remote()
const health=computed(()=>r.report?.health)
const fresh=computed(()=>health.value?.rows.filter(row=>!row.stale&&!row.partial)||[])
function choose(row:Row){
  if(!row.tool||row.stale||!row.choice||row.choice==='proxy')return
  const sample=row[row.choice]
  if(!sample||!r.report?.[row.tool].candidates.some(v=>v.url===sample.url))return
  r.choices[row.tool]=sample.url
  r.tool=row.tool
  r.tab='sources'
  s.notify('已选中体检推荐源，请检查后点击「预览应用」')
}
</script>
<template>
  <section class="pg-panel">
    <header><h2>服务器网络体检</h2>
      <button class="primary" @click="s.run('正在比较直连、代理与国内镜像…',()=>r.scan('health'))">{{health?'重新体检':'开始体检'}}</button>
    </header>
    <p>比较常用服务、APT 和 PyPI 的访问路径。{{r.connected?'使用当前 SSH 隧道测试代理。':'隧道未连接，将跳过代理测试。'}}</p>
    <template v-if="health">
      <p v-if="health.rows.some(row=>row.stale)" class="pg-warn">隧道状态已变化，过期结果需要复测。</p>
      <p>{{fresh.filter(row=>row.choice).length}} / {{fresh.length}} 个有效目标有可用路径 · {{health.proxy}}</p>
      <table>
        <thead><tr><th>目标</th><th>官方直连</th><th>通过代理</th><th>最快镜像</th><th>建议</th><th></th></tr></thead>
        <tbody><tr v-for="row in health.rows" :key="row.key">
          <td>{{row.name}}<small>{{row.stamp}}</small></td>
          <td :title="row.direct?.note">{{timing(row.direct)}}</td><td :title="row.proxy?.firstError||row.proxy?.note">{{timing(row.proxy)}}</td>
          <td>{{row.tool?row.best?timing(row.best):'无可用镜像':'—'}}<small>{{row.best?.name}}</small></td>
          <td><span v-if="row.stale||row.partial" class="pg-warn">{{row.stale?'已过期':'仅测代理'}}</span>
            <button class="pg-tag" v-else-if="row.tool && row.choice && row.choice!=='proxy'" @click="choose(row)">{{row.choice==='best'?row.best?.name:'官方直连'}}</button>
            <span v-else>{{row.choice==='proxy'?'使用代理':row.choice==='direct'?'直连':'未通过'}}</span>
          </td>
          <td><button :aria-label="'复测 '+row.name" @click="s.run('正在复测…',()=>r.scan('health',row))">复测</button></td>
        </tr></tbody>
      </table>
      <p>按首字节延迟推荐。Docker 注册表返回认证请求也算可达，未测试镜像拉取。</p>
    </template>
    <template v-else>
      <div v-for="t in r.host.proxy_tests.filter(t=>r.samples[siteKey(t.url)])" :key="t.id" class="line">
        <span>{{t.name}}</span>{{timing(r.samples[siteKey(t.url)])}}
      </div>
    </template>
    <footer><button @click="r.tab='profiles'">使用环境模板批量配置 →</button></footer>
  </section>
  <section v-if="health && r.report" class="pg-panel">
    <h2>配置诊断</h2>
    <div class="line" v-for="t in tools" :key="t">
      <strong>{{names[t]}}</strong>
      <p class="info">{{[r.report[t].error,r.report[t].blocked,r.report[t].pending&&'上次写入待核对',...(r.report[t].issues||[])].filter(Boolean).join(' · ')||'未发现冲突'}}</p>
      <button @click="r.tool=t;r.tab='sources'">查看配置</button>
    </div>
  </section>
</template>
