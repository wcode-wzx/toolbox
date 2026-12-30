<script setup lang="ts">
import {computed, onBeforeUnmount, ref, watch} from 'vue'
import {ArrowLeft, ArrowLeftRight, ArrowRight, Check, Clipboard, Copy, Keyboard, MousePointer2, Plug, Unplug, ShieldCheck} from 'lucide-vue-next'
import {createApi} from '../../src/api'
import {runtime} from '../../src/activity'
import ToolPage from '../../src/ToolPage.vue'
import Notice from '../../src/Notice.vue'

type Edge = 'left' | 'right'
type Target = {destination:string, edge:Edge, clipboard:boolean}
type ClipboardState = 'off'|'starting'|'on'|'unavailable'|'failed'
type Snapshot = {phase:'idle'|'connecting'|'local'|'remote'|'permission'|'error', target:Target|null, access:boolean, error:string|null, appPath?:string, workerPath?:string, hostAccess?:boolean, shortcutConflict?:boolean, bidirectional?:boolean, clipboard?:ClipboardState}
const props = defineProps<{active:boolean}>()
const invoke = createApi('keyshare')
const snapshot = ref<Snapshot>()
const destination = ref('')
const edge = ref<Edge>('right')
const pending = ref(false)
const fault = ref('')
const phase = computed(() => snapshot.value?.phase ?? 'idle')
const linked = computed(() => ['connecting','local','remote'].includes(phase.value))
const remote = computed(() => phase.value==='remote')
const connected = computed(() => phase.value==='local'||remote.value)
const clip = computed(() => connected.value ? snapshot.value?.clipboard ?? 'off' : 'off')
const sharing = computed(() => clip.value==='on'||clip.value==='starting')
const preferenceKey = 'toolbox.keyshare.clipboard'
const clipPreference = ref(true)
try {clipPreference.value = localStorage.getItem(preferenceKey)!=='off'} catch { /* session only */ }
const checked = computed(() => connected.value ? sharing.value : clipPreference.value)
function toggleClipboard(){
  const enabled = !checked.value
  clipPreference.value = enabled
  try {localStorage.setItem(preferenceKey,enabled?'on':'off')} catch { /* session only */ }
  if(connected.value) void request('clipboard',{enabled})
}
const clipLabel = computed(() => ({
  off: connected.value ? '已关闭' : clipPreference.value ? '连接后自动开启' : '连接后保持关闭',
  starting:'正在连接剪贴板…', on:'双向同步中',
  unavailable:'Ubuntu 剪贴板不可用，请检查 GTK 3 和桌面会话后重试。',
  failed:'剪贴板连接中断，请重新开启。键鼠仍可用。'
})[clip.value])
const bothWays = computed(() => connected.value && snapshot.value?.bidirectional)
const macSide = computed(() => edge.value==='left'?'左':'右')
const ubuntuSide = computed(() => edge.value==='left'?'右':'左')
const label = computed(() => ({idle:'未连接', connecting:'正在连接', local:'已连接 · 控制 Mac', remote:'正在控制 Ubuntu', permission:'等待 Mac 授权', error:'连接已停止'})[phase.value])
const setup = 'sudo apt install openssh-server acl\nsudo systemctl start ssh\nsudo modprobe uinput\nsudo setfacl -m "u:$(id -un):w" /dev/uinput'
const copied = ref(false)
const needsAccess = computed(() => snapshot.value?.access===false && !linked.value)
const permissionPath = computed(() => snapshot.value?.hostAccess ? snapshot.value?.workerPath : snapshot.value?.appPath)
const pathCopied = ref(false)
async function copyPath(){
  if(!permissionPath.value) return
  try {await navigator.clipboard.writeText(permissionPath.value); pathCopied.value=true}
  catch {fault.value='复制失败，请手动选择授权路径'}
}
watch(permissionPath,()=>{pathCopied.value=false})
async function copySetup(){
  try {await navigator.clipboard.writeText(setup); copied.value=true}
  catch {fault.value='无法复制，请手动选择下方命令'}
}

let revision = 0
let refreshAfterAction = false
async function request(op:'connect'|'disconnect'|'switch'|'status'|'access'|'verify'|'clipboard', target?:Target|{enabled:boolean}) {
  if (!props.active) return
  if (pending.value) {
    if(op==='status') refreshAfterAction=true
    return
  }
  const ticket = ++revision
  pending.value = op!=='status'
  if(pending.value) fault.value=''
  try {
    const result = op==='verify' ? await invoke<Snapshot>('status',{verify:true}) : await invoke<Snapshot>(op,target)
    if(ticket!==revision) return
    if(result.target && (result.phase==='local'||result.phase==='remote'||result.phase==='connecting'||!destination.value)){
      destination.value=result.target.destination
      edge.value=result.target.edge
    }
    snapshot.value=result
  } catch(e) {
    if(ticket===revision) fault.value=String(e)
  } finally {
    if(ticket===revision) {
      pending.value=false
      if(refreshAfterAction){refreshAfterAction=false;refresh()}
    }
  }
}
function connect(){
  if(!linked.value && destination.value.trim())
    void request('connect',{destination:destination.value.trim(), edge:edge.value, clipboard:clipPreference.value})
}
function refresh(){void request('status')}
// Clipboard availability can change while the host's input status stays local.
watch(()=>props.active && sharing.value ? clip.value : 'off',(state,_,onCleanup)=>{
  if(state==='off') return
  const timer = window.setInterval(refresh,state==='starting'?150:1500)
  onCleanup(()=>window.clearInterval(timer))
})
watch(()=>[props.active,runtime.keyshare],()=>{
  if(props.active) refresh()
  else {revision++; pending.value=false; refreshAfterAction=false; fault.value=''; copied.value=false}
},{immediate:true})
watch(()=>props.active,active=>{
  if(active) window.addEventListener('focus',refresh)
  else window.removeEventListener('focus',refresh)
},{immediate:true})
onBeforeUnmount(()=>{revision++;window.removeEventListener('focus',refresh)})
</script>

<template>
  <ToolPage title="键鼠共享" data-id="keyshare">
    <template #icon><Keyboard/></template>
    <template #actions>
      <span class="ks-status" :class="{live:linked && phase!=='connecting'}" role="status">{{label}}</span>
    </template>
    <Notice v-if="fault" class="pg-note" error @close="fault=''">{{fault}}</Notice>
    <Notice v-else-if="snapshot?.error" class="pg-note" error persistent>{{snapshot.error}}</Notice>
    <section class="pg-panel">
      <header>
        <h2>屏幕排列</h2>
        <div class="ks-options" role="group" aria-label="Ubuntu 所在位置">
          <button v-for="side in (['left','right'] as const)" :key="side" :disabled="linked||pending"
            :aria-pressed="edge===side" @click="edge=side">Ubuntu 在{{side==='left'?'左':'右'}}侧</button>
        </div>
      </header>
      <div class="ks-layout" :class="{reverse:edge==='left'}">
        <div class="ks-device" :class="{current:!remote}">
          <div class="ks-screen mac"><MousePointer2 v-if="!remote"/></div>
          <strong>Mac</strong>
        </div>
        <div v-if="bothWays" class="ks-crossing"><ArrowLeftRight class="ks-arrow"/>双向切换</div>
        <component v-else :is="edge==='left'?ArrowLeft:ArrowRight" class="ks-arrow"/>
        <div class="ks-device" :class="{current:remote}">
          <div class="ks-screen ubuntu"><MousePointer2 v-if="remote"/></div>
          <strong>Ubuntu</strong>
        </div>
      </div>
      <p class="ks-tip">
        {{linked ? '按' : '连接后按'}} <kbd>Fn</kbd> + <kbd>Tab</kbd>
        {{remote ? '返回 Mac，保持连接。' : '切到 Ubuntu，再按一次返回 Mac。'}}
      </p>
      <p v-if="snapshot?.shortcutConflict && phase==='local'" class="ks-tip pg-warn">
        Fn + Tab 注册失败，可能已被占用。可点击「切到 Ubuntu」或从屏幕边缘切入。
      </p>
      <p v-if="bothWays" class="ks-tip">移到 Mac {{macSide}}边缘切入，移到 Ubuntu {{ubuntuSide}}边缘返回。键盘跟随鼠标。</p>
      <p v-else-if="connected" class="ks-tip">未检测到可用的 X11 光标。移到 Mac {{macSide}}边缘切入，用 Fn + Tab 返回。</p>
      <p v-else class="ks-tip">移到 Mac {{macSide}}边缘切入。连接后自动检测 Ubuntu 是否支持从边缘返回。</p>
      <p v-if="remote" class="ks-tip">紧急返回 <kbd>Control</kbd> + <kbd>Option</kbd> + <kbd>Esc</kbd></p>
      <form @submit.prevent="connect">
        <label>Ubuntu SSH 地址
          <input v-model="destination" placeholder="用户名@192.168.1.20 或 SSH 别名" :disabled="linked||pending"
            maxlength="255" spellcheck="false" autocomplete="off" autocapitalize="off" />
        </label>
        <button v-if="phase==='local'" type="button" class="primary" :disabled="pending" @click="request('switch')">
          <MousePointer2/>切到 Ubuntu
        </button>
        <button v-if="linked" type="button" class="danger" :disabled="pending" @click="request('disconnect')">
          <Unplug/>{{phase==='connecting'?'取消连接':'断开连接'}}
        </button>
        <button v-else class="primary" type="submit" :disabled="pending||!destination.trim()"><Plug/>连接 Ubuntu</button>
      </form>
      <small v-if="needsAccess" class="pg-warn">尚未确认 Mac 键鼠权限。点击「连接 Ubuntu」会先检查实际权限，检查通过后才会连接。</small>
      <small v-else>仅在切到 Ubuntu 后转发键鼠输入。隐藏窗口后连接仍会保持。</small>
      <div class="ks-clipboard">
        <div>
          <div class="ks-clip-title">
            <Clipboard/><strong>共享剪贴板</strong>
            <span role="status" :class="{live:clip==='on','pg-warn':clip==='unavailable'||clip==='failed'}">{{clipLabel}}</span>
          </div>
          <small id="ks-clip-detail">仅同步开启后新复制的文字和图片（≤ 8 MiB），可能含敏感信息。断开后停止同步，保留开关设置。</small>
          <small v-if="clip==='on'">Mac 用 ⌘ C / V，Ubuntu 用 Ctrl + C / V，Ubuntu 终端加按 Shift。</small>
        </div>
        <button type="button" role="switch" aria-label="共享剪贴板" aria-describedby="ks-clip-detail" :aria-checked="checked"
          :disabled="pending||phase==='connecting'" @click="toggleClipboard"/>
      </div>
    </section>
    <section class="pg-panel">
      <header>
        <h2><ShieldCheck/>连接准备</h2>
        <span v-if="snapshot?.access" class="pg-inline live"><Check/>Mac 键鼠权限可用</span>
        <div v-else class="tools">
          <button type="button" :disabled="pending" @click="request('verify')">重新检查</button>
          <button class="primary" :disabled="pending" @click="request('access')">打开辅助功能设置</button>
        </div>
      </header>
      <div v-if="needsAccess" class="ks-access">
        <p v-if="snapshot?.hostAccess">当前 Toolbox 已获授权，但键鼠共享进程尚未获得权限。请检查下方的 plugin-keyshare。</p>
        <p v-else>请在「隐私与安全性 → 辅助功能」中允许下方这份应用。若有多个同名版本，请核对路径。</p>
        <div v-if="permissionPath" class="ks-code">
          <code>{{permissionPath}}</code>
          <button @click="copyPath"><Check v-if="pathCopied"/><Copy v-else/>{{pathCopied?'已复制路径':'复制路径'}}</button>
        </div>
        <p>若列表中找不到，点「＋」，按 <kbd>⌘ ⇧ G</kbd> 粘贴路径并添加。授权后点「重新检查」。若仍无效，从托盘退出并重新打开本应用。</p>
      </div>
      <details>
        <summary>如何设置 Ubuntu 和 SSH？</summary>
        <p>在 Ubuntu 桌面用同一个登录账号打开终端，运行以下命令。它们会安装并启动 SSH 服务，允许该用户向系统发送虚拟输入。请仅在可信设备上操作。</p>
        <div class="ks-code"><pre>{{setup}}</pre><button @click="copySetup"><Check v-if="copied"/><Copy v-else/>{{copied?'已复制':'复制命令'}}</button></div>
        <p>在 Mac 终端先用 <code>ssh 用户名@主机</code> 核对主机指纹，确认密钥登录无需输入密码。自定义端口可在 <code>~/.ssh/config</code> 中设置。</p>
        <p>Ubuntu 重启后需重新运行最后两行。用完先断开，再在 Ubuntu 执行 <code>sudo setfacl -x "u:$(id -un)" /dev/uinput</code> 撤销授权。</p>
        <p>剪贴板需要 Ubuntu 的 python3-gi 和 gir1.2-gtk-3.0，支持 X11 和可访问剪贴板的 XWayland。文件和富文本格式不会同步。</p>
      </details>
    </section>
  </ToolPage>
</template>

<style scoped>
.ks-status,.live{display:inline-flex;align-items:center;gap:7px;font-size:13px}
.ks-status:not(.live){color:var(--muted)}
.ks-status::before{content:'';width:8px;height:8px;background:currentColor;border-radius:50%}
.ks-options{display:flex;gap:3px;background:var(--hover);padding:3px;border-radius:10px}
.ks-options button{min-height:28px;padding:4px 12px;color:var(--muted)}
.ks-options button[aria-pressed=true]{color:var(--accent);background:var(--surface);box-shadow:var(--shadow);opacity:1}
.ks-layout{display:flex;align-items:center;justify-content:center;gap:clamp(14px,4vw,55px);padding:22px 0 12px}
.reverse{flex-direction:row-reverse}
.ks-device{text-align:center;width:clamp(118px,21vw,200px)}
.ks-screen{position:relative;aspect-ratio:1.72;border:4px solid #384153;border-radius:10px;margin-bottom:18px}
.ks-screen::before,.ks-screen::after{content:'';position:absolute;left:50%;transform:translateX(-50%);background:#818b9b}
.ks-screen::before{width:14%;height:11px;bottom:-14px}
.ks-screen::after{width:34%;height:3px;bottom:-15px;border-radius:3px}
.ks-screen svg{position:absolute;width:24px;height:24px;top:38%;left:45%;color:#fff;fill:#1d2027;filter:drop-shadow(0 2px 3px #0004)}
.mac{background:radial-gradient(ellipse at 90% -20%,#9edee7 18%,#5089df 53%,transparent 54%),linear-gradient(34deg,#244590,#5a88e5 48%,#323fb3 49%)}
.ubuntu{background:radial-gradient(ellipse at 105% 130%,#ef7843 12%,#ce3f53 57%,transparent 58%),linear-gradient(135deg,#502c60 30%,#aa3760 70%)}
.current strong{color:var(--accent)}
.ks-device:not(.current) .ks-screen{opacity:.73}
.ks-arrow{width:28px;height:28px;color:var(--accent)}
.ks-crossing{display:grid;justify-items:center;gap:5px;color:var(--accent);font-size:12px;white-space:nowrap}
.ks-tip{text-align:center;line-height:2}
kbd,code{font:12px ui-monospace,monospace;color:var(--ink);background:var(--hover);border-radius:5px;padding:3px 5px;overflow-wrap:anywhere}
kbd{border:1px solid var(--border)}
form{border-top:1px solid var(--border);display:flex;align-items:end;gap:12px;flex-wrap:wrap;padding-top:16px;margin:18px 0 8px}
form label{flex:1;min-width:220px}
form button{min-height:37px}
.ks-clipboard{display:flex;align-items:center;justify-content:space-between;gap:14px;padding-top:13px;margin-top:13px;border-top:1px solid var(--border)}
.ks-clip-title{display:flex;align-items:center;gap:7px;font-size:14px;flex-wrap:wrap}
.ks-clip-title span{font-size:12px}
.ks-clip-title span:not(.live,.pg-warn){color:var(--muted)}
.ks-clipboard small{display:block;line-height:1.55;margin-top:4px}
.ks-clipboard button{flex:none}
summary{font-size:14px;cursor:pointer}
details p{margin-top:12px;line-height:1.8}
.ks-code{background:var(--canvas);display:flex;align-items:start;justify-content:space-between;gap:8px;padding:12px;margin-top:10px;border-radius:10px;flex-wrap:wrap}
.ks-access p{line-height:1.8}
.ks-access .ks-code{align-items:center;margin-bottom:10px}
.ks-access code{flex:1;min-width:0;user-select:text}
pre{margin:0;font:13px/1.6 ui-monospace,monospace;white-space:pre-wrap;overflow-wrap:anywhere}
</style>
