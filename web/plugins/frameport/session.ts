import {runtime} from '../../src/activity'
import {computed, onActivated, onDeactivated, reactive, ref, shallowRef, watch} from 'vue'
import {action, pending, type Profile, type Status, type CameraInfo} from './api'
import {groupPhotos, identity, missing, type Album, type Photo, type Mark} from './photos'

export type Page = 'connect'|'local'|'card'|'tasks'|'settings'

export function useSession(visible:()=>boolean) {
  const mounted = ref(true)
  onActivated(() => mounted.value=true)
  onDeactivated(() => mounted.value=false)
  const active = computed(() => mounted.value && visible())
  const page = ref<Page>('connect')
  const status = shallowRef<Status>()
  const info = computed(() => status.value?.info)
  const job = computed(() => status.value?.job)
  const pixcake = computed(()=>status.value?.pixcake)
  const naming = shallowRef<'live'|{ids:string[],local:boolean,send:true}>()
  watch([active, page, ()=>info.value?.source, ()=>status.value?.demo],()=>{naming.value=undefined})
  const transferring = computed(() => pending(job.value))
  const busy = ref('')
  const error = ref('')
  const hint = ref('')
  const cache = ref<number>()
  const rows = shallowRef<Photo[]>([])
  const local = ref(false)
  const pictures = computed(()=>groupPhotos(rows.value,local.value))
  const remaining = ref(0)
  const review = shallowRef(new Set<string>())
  const selection = ref(new Set<string>())
  const login = reactive({host:'',user:'',password:'',fingerprint:'',remember:true})
  const candidates = ref<string[]>([])
  const saved = ref<Profile|null>(null)
  const autoConnect = ref(localStorage.getItem('frameport.autoConnect')==='true')
  const preload = ref(localStorage.getItem('frameport.preload')!=='false')
  const attempting = ref(false)
  const retryAt = ref(0)
  let initialized=false, failures=0, healthAt=0, dirty=false, recovering=false, paused=false
  let snapshot:{source?:string; known:Set<string>; oldest:string; selection:Set<string>}|undefined
  watch(autoConnect, v => {
    localStorage.setItem('frameport.autoConnect',String(v))
    if (!v) stopRetry()
  })
  watch(preload, v => localStorage.setItem('frameport.preload',String(v)))

  async function run(label:string, fn:()=>Promise<void>) {
    if (busy.value) return
    busy.value=label
    error.value=hint.value=''
    try { await fn() }
    catch(e) { error.value=String(e) }
    finally { busy.value='' }
  }

  let revision=0
  async function refresh() {
    const ticket=++revision
    const previous=status.value
    const next=await action<Status>('status')
    if (ticket!==revision) return
    status.value=next
    if (previous?.browsing && !next.browsing && next.info?.legacy && page.value==='card' && !busy.value) leaveGallery()
    if (previous?.info && !next.info && next.error) {
      paused=!previous.auto
      recovering=true
      if (snapshot && !local.value) snapshot.selection=new Set(selection.value)
      if (!local.value) { page.value='connect'; rows.value=[] }
      if (autoConnect.value && saved.value && !previous.demo) retryAt.value=Date.now()
    }
    if (previous && (previous.revision!==next.revision || (pending(previous.job) && !pending(next.job)))) dirty=true
  }

  async function read(more=false, reset=false) {
    if (!local.value && transferring.value) return
    const result = await action<Photo[]|Album>(local.value?'library':more?'more':'list')
    const items = Array.isArray(result) ? result : result.items
    rows.value=more ? rows.value.concat(items) : items
    remaining.value=Array.isArray(result) ? 0 : result.remaining
    if (reset) selection.value.clear()
    const keys=new Set(rows.value.map(identity))
    for (const k of selection.value) if (!keys.has(k)) selection.value.delete(k)
    dirty=false
    if (!local.value) {
      if (snapshot && snapshot.source===info.value?.source && recovering) {
        const before=snapshot
        for (const k of before.selection) if (keys.has(k)) selection.value.add(k)
        review.value=missing(rows.value.filter(f => f.taken>=before.oldest),before.known,await action<Photo[]>('library'))
        if (review.value.size) hint.value='发现断线期间可能漏传的照片，请查看「待核对」。'
        if (!remaining.value || items.some(f => f.taken<before.oldest)) recovering=false
      }
      if (!recovering || !snapshot) {
        recovering=false
        snapshot={source:info.value?.source,known:keys,oldest:remaining.value ? rows.value.reduce((s,f)=>s<f.taken?s:f.taken,'9999') : '',selection:new Set()}
      }
      if (review.value.size) {
        const archived=await action<Photo[]>('library')
        const unsaved=missing(rows.value,new Set(),archived)
        review.value=new Set([...review.value].filter(id=>unsaved.has(id)))
      }
      await refresh()
    }
    // A later page can add the JPEG cover to an already-selected RAW.
    if (selection.value.size) {
      for (const p of pictures.value) {
        if (p.parts.length<2) continue
        for (const f of p.parts) {
          if (f.id!==p.id && selection.value.delete(identity(f))) selection.value.add(identity(p))
        }
      }
    }
  }
  async function navigate(dest:Page) {
    if (dest==='card' && !info.value) dest='connect'
    if (dest!=='card' && status.value?.browsing && !transferring.value) {
      await action('resume')
      await refresh()
    }
    page.value=dest
    if (dest==='settings') cache.value=await action<number>('cacheSize')
    if (dest!=='card' && dest!=='local') return
    const changed=local.value!==(dest==='local')
    if (changed) {
      rows.value=[]
      remaining.value=0
      selection.value.clear()
      local.value=!local.value
    }
    if ((transferring.value && !local.value) || (!changed && info.value?.legacy && status.value?.browsing && !dirty)) return
    await read()
  }
  const go = (dest:Page) => run('正在加载',()=>navigate(dest))
  const reload = (more=false) => run('正在读取照片',()=>read(more))
  async function profile() {
    saved.value=await action<Profile|null>('profile')
    if (saved.value) Object.assign(login,saved.value,{password:''})
    else hint.value='钥匙串中还没有保存的相机。'
  }
  const discover = () => run('正在搜索相机',async()=>{
    candidates.value=await action<string[]>('discover')
    if (candidates.value.length) login.host=candidates.value[0]
    else hint.value='未发现相机，可手动输入局域网 IP。'
  })
  async function connected(result:CameraInfo) {
    login.password=''
    if (result.saved) { saved.value=result.saved; Object.assign(login,result.saved) }
    if (result.source!==snapshot?.source) { snapshot=undefined; recovering=false }
    retryAt.value=failures=0
    rows.value=[]
    selection.value.clear()
    review.value=new Set()
    await refresh()
    await navigate(result.legacy || !active.value ? 'local' : 'card')
    if (result.saveError) error.value=result.saveError
  }
  function stopRetry() {
    retryAt.value=0
    attempting.value=false
  }
  function connect(demo=false) {
    stopRetry()
    return run('正在连接相机',async()=>{
      const result=await action<CameraInfo>(demo?'demo':'connect',demo?{}:{...login})
      if (!demo && !result.saved && login.password) saved.value=null
      await connected(result)
    })
  }
  async function trySaved() {
    attempting.value=true
    try {
      if (!saved.value) await profile()
      const p=saved.value
      if (!p || !attempting.value) return
      const dial=(host:string) => action<CameraInfo>('connect',{...p,host,password:'',remember:host!==p.host,pauseSync:recovering && paused})
      let result:CameraInfo|undefined
      try { result=await dial(p.host) }
      catch(first) {
        if (!attempting.value || /拒绝登录|钥匙串|重新输入密码/.test(String(first))) throw first
        for (const host of new Set(await action<string[]>('discover'))) {
          if (!attempting.value) return
          if (host===p.host) continue
          try { result=await dial(host); break }
          catch(e) { if (/拒绝登录|钥匙串|重新输入密码/.test(String(e))) throw e }
        }
        if (!result) throw first
      }
      if (!attempting.value) { await action('disconnect'); return }
      login.host=result.saved?.host || p.host
      await connected(result)
    } catch(e) {
      if (!attempting.value) return
      if (recovering && !info.value && !/拒绝登录|钥匙串|重新输入密码/.test(String(e))) {
        const delay=Math.min(60,5*2**failures++)
        retryAt.value=Date.now()+delay*1000
        hint.value='相机离线，'+delay+' 秒后重试。'
      } else { retryAt.value=0; throw e }
    } finally { attempting.value=false }
  }
  const retryNow = () => run('正在重新连接',trySaved)
  const disconnect = () => run('正在断开',async()=>{
    stopRetry()
    await action('disconnect')
    snapshot=undefined
    recovering=false
    rows.value=[]
    selection.value.clear()
    review.value=new Set()
    page.value='connect'
    await refresh()
  })
  const command = (op:string,data:Record<string,unknown>={}) => run('正在处理',async()=>{
    if (op==='clearCache') cache.value=await action<number>(op)
    else {
      if (op==='delete') {
        try { await action(op,data) }
        finally { await read(false,true) }
        hint.value='已从相机删除照片，未改动 Mac 上的文件。'
      } else await action(op,data)
      if (op==='forget') {
        saved.value=null
        autoConnect.value=false
        Object.assign(login,{host:'',user:'',password:'',fingerprint:''})
      }
      await refresh()
      if (op==='simulate' && !local.value) await read()
      if (op==='enqueue') { page.value='tasks'; dirty=true }
    }
  })

  function enqueue(ids:string[],send:boolean) {
    const data={ids,local:local.value,send}
    if (send && pixcake.value && !pixcake.value.project) {
      naming.value={...data,send:true}
      return
    }
    return command('enqueue',data)
  }
  function togglePixCake() {
    const link=pixcake.value
    if (!link) return
    if (link.live) return command('pixcakeLive',{enabled:false})
    if (!link.project) naming.value='live'
    else return command('pixcakeLive',{enabled:true,project:link.project})
  }
  function nameProject(project:string) {
    const request=naming.value
    if (!request || busy.value || transferring.value || !project) return
    naming.value=undefined
    return request==='live' ? command('pixcakeLive',{enabled:true,project}) :
      command('enqueue',{...request,project})
  }

  const importReviews = () => run('正在导入选片标记',async()=>{
    const stores = await action<Record<string,Record<string,Mark>>>('legacyReviews')
    let count=0
    for (const [key,marks] of Object.entries(stores)) {
      const old=JSON.parse(localStorage.getItem(key) || '{}')
      const fresh=Object.keys(marks).filter(k=>!(k in old))
      if (!fresh.length) continue
      localStorage.setItem(key,JSON.stringify({...marks,...old}))
      count+=fresh.length
    }
    hint.value=count ? '已导入 '+count+' 条选片标记。' : '没有找到可新增的独立版选片标记。'
  })

  function leaveGallery() {
    page.value='local'
    local.value=true
    selection.value.clear()
    rows.value=[]
    remaining.value=0
    dirty=true
  }
  // An unrelated error (e.g. saving a rating) must never keep the shutter locked.
  // Attempt once per hidden interval so a failed resume cannot loop on busy changes.
  let attemptedResume=false
  watch([active,busy,transferring,()=>status.value?.browsing],async([on,working,jobActive,browsing])=>{
    if(on || !browsing){attemptedResume=false;return}
    if(working || jobActive || attemptedResume)return
    attemptedResume=true
    busy.value='正在恢复拍摄'
    try {
      await action('resume')
      if(page.value==='card') leaveGallery()
      await refresh()
    } catch(e) {error.value='恢复拍摄失败，请重试或重新连接相机。'+String(e)}
    finally {busy.value=''}
  })
  let polling=false
  async function poll() {
    if (polling || busy.value || !active.value) return
    polling=true
    try {
      await refresh()
      if (busy.value || !active.value) return
      if (!initialized) {
        initialized=true
        if (transferring.value) return await go('tasks')
        if (info.value) return await go(info.value.legacy?'local':'card')
        if (autoConnect.value) return await run('正在自动连接',trySaved)
      }
      if (transferring.value) return
      if (retryAt.value && Date.now()>=retryAt.value) return await run('正在重新连接',trySaved)
      if (dirty && (page.value==='local' || page.value==='card' && !info.value?.legacy)) {
        dirty=false
        return await reload()
      }
      if (info.value && !status.value?.demo && (!status.value?.auto || status.value.browsing) && Date.now()>healthAt) {
        healthAt=Date.now()+8000
        await action('health')
      }
    } catch(e) { error.value=String(e) }
    finally { polling=false }
  }
  // Throttle progress bursts without delaying the final refresh indefinitely.
  watch(active,(on,_,cleanup)=>{
    if (!on) return
    let timer:number | undefined
    const stop=watch(()=>runtime.frameport,()=>{
      if (timer!==undefined) return
      timer=window.setTimeout(()=>{timer=undefined;poll()},250)
    })
    cleanup(()=>{stop();clearTimeout(timer)})
  },{immediate:true})
  const idle=computed(()=>!!status.value && !info.value && !transferring.value && !retryAt.value && !status.value.busy)
  watch([active,idle],([on,quiet],previous,cleanup)=>{
    if (!on) return
    if (!previous[0]) poll()
    const timer=window.setInterval(poll,quiet?30000:1000)
    cleanup(()=>clearInterval(timer))
  },{immediate:true})

  return reactive({active,page,status,info,job,transferring,busy,error,hint,cache,rows,pictures,local,remaining,review,selection,
    login,candidates,saved,autoConnect,preload,attempting,retryAt,go,reload,discover,connect,disconnect,stopRetry,retryNow,
    pixcake,naming,enqueue,togglePixCake,nameProject,
    importReviews,loadProfile:()=>run('正在读取钥匙串',profile),command})
}
export type Session = ReturnType<typeof useSession>
