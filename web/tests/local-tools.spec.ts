import {expect,test,type Page} from '@playwright/test'

const click=(page:Page,name:string)=>page.getByRole('button',{name,exact:true}).click()
const argsFor=(page:Page,cmd:string)=>page.evaluate(cmd=>
  (window as any).calls.filter((v:any)=>v.cmd===cmd).map((v:any)=>v.args),cmd)

test.beforeEach(async({page})=>{
  page.on('pageerror',e=>{throw e})
  await page.addInitScript(()=>{
    const calls:{cmd:string,args:any}[]=[]
    const plugins=[['proxygo','ProxyGo'],['health','本机体检'],['cache','垃圾清理']].map(([id,name])=>({
      id,name,entry:id,available:true,enabled:id!=='proxygo',started:false,platforms:['macos'],version:'0.1.0'
    }))
    const report={time:1700100100,exit:{ip:'198.51.100.42',country:'US'},resolver:'203.0.113.10',mode:'rule',
      selection:'private-node',hijack:['udp'],tun:true,port:7890,sites:[{name:'GitHub',route:'test-route',status:200,ms:152}]}
    let minutes=0,hasReport=false
    const listeners=new Map<string,Function>()
    Object.defineProperty(navigator,'clipboard',{value:{writeText:(text:string)=>Object.assign(window,{copied:text})}})
    Object.assign(window,{calls,listeners,__TAURI__:{
      event:{listen:async(name:string,fn:Function)=>{listeners.set(name,fn);return ()=>listeners.delete(name)}},
      core:{invoke:async(cmd:string,args:any)=>{
        calls.push({cmd,args:args&&JSON.parse(JSON.stringify(args))})
        switch(cmd){
          case 'host_list_plugins':return plugins
          case 'host_open_plugin':case 'host_configure_plugin':return
          case 'health_action':
            if(args.request.action==='run'){minutes=args.request.minutes;hasReport=true}
            if(args.request.action==='stop')minutes=0
            if(args.request.action==='clear')hasReport=false
            return {minutes,history:hasReport?[report]:[],running:false}
          case 'health_overview':return {minutes,running:false,failed:false,
            latest:hasReport?{time:report.time,tun:true,reachable:1,total:1}:null}
          case 'cache_scan':return {protection:1,free_bytes:128*1024**3,disk_bytes:512*1024**3,scan_id:42,scanned_at:1700100100,targets:[
            {id:'a',category:'开发缓存',method:'trash',name:'构建缓存',path:'Docker context: demo-A',available:true,cleanable:true,size_bytes:2048},
            {id:'b',category:'开发缓存',method:'trash',name:'不可清理',available:true,cleanable:false,size_bytes:500}
          ]}
          case 'cache_cancel':(window as any).finish(true);return
          case 'cache_clean':
            listeners.get('cache:progress')?.({payload:{percent:50,message:'清理中'}})
            if(await new Promise(resolve=>Object.assign(window,{finish:resolve})))return {items:[],cancelled:true,total_bytes:0}
            return {items:[{name:'构建缓存',success:false,detail:'模拟失败'}],total_bytes:0}
          default:throw Error('Unexpected command '+cmd)
        }
      }}
    }})
  })
  await page.setViewportSize({width:1024,height:640})
  await page.goto('/')
  await expect(page.getByRole('button',{name:'启用 ProxyGo'})).toBeVisible()
})
test.afterEach(async({page})=>{
  expect(await page.evaluate(()=>(window as any).calls.filter((v:any)=>v.cmd.startsWith('proxygo_')))).toEqual([])
  expect(await page.locator('.plugin-workspace:visible .plugin-scroll, .home:visible').evaluate(e=>e.scrollWidth-e.clientWidth)).toBeLessThanOrEqual(1)
})

test('health runs independently, masks IPs and restores history on return',async({page},info)=>{
  await page.emulateMedia({colorScheme:'dark'})
  await click(page,'打开 本机体检')
  await expect(page.getByRole('heading',{name:'本机体检'})).toBeVisible()
  await click(page,'检测设置')
  await page.getByLabel('控制器端口').fill('9090')
  await click(page,'本次运行使用')
  await click(page,'开始体检')
  await expect(page.getByText('198.51.•••.•••')).toBeVisible()
  await expect(page.getByRole('button',{name:'立即复测'})).toBeEnabled()
  expect(await argsFor(page,'health_action')).toMatchObject([{request:{action:'read'}},{request:{action:'run',settings:{controller_port:9090}}}])
  await page.screenshot({path:info.outputPath('health-dark.png')})
  await click(page,'显示 IP')
  await expect(page.getByText('198.51.100.42')).toBeVisible()
  await click(page,'复制脱敏报告')
  const report=await page.evaluate(()=>(window as any).copied)
  expect(report).toContain('HTTP 200')
  expect(report).not.toMatch(/private-node|test-route|198\.51|203\.0/)
  await page.getByRole('link',{name:'首页'}).click()
  await click(page,'打开 垃圾清理')
  await expect(page.getByRole('checkbox',{name:/构建缓存/})).toBeVisible()
  await page.getByRole('link',{name:'本机体检'}).click()
  await expect(page.getByText('198.51.•••.•••')).toBeVisible()
  await click(page,'清空记录')
  await expect(page.getByRole('button',{name:'开始体检'})).toBeEnabled()
})
test('health scheduling starts and stops without activating cache',async({page})=>{
  await click(page,'打开 本机体检')
  await page.getByLabel('监测频率').selectOption('5')
  await click(page,'开始监测')
  await click(page,'停止监测')
  await expect(page.getByLabel('监测频率')).toHaveValue('0')
  expect(await argsFor(page,'health_action')).toMatchObject([
    {request:{action:'read'}},{request:{action:'run',minutes:5}},{request:{action:'stop'}}
  ])
  expect(await argsFor(page,'host_open_plugin')).toEqual([{id:'health'}])
})
test('cache requires confirmation, reports progress, rescans and releases listener',async({page},info)=>{
  await click(page,'打开 垃圾清理')
  await expect(page.getByRole('checkbox',{name:/不可清理/})).toBeDisabled()
  await expect(page.getByText('可回收 2.0 KB')).toBeVisible()
  await page.getByRole('checkbox',{name:/构建缓存/}).check()
  await page.screenshot({path:info.outputPath('cache.png')})
  const clean=page.getByRole('button',{name:/清理所选/})
  await clean.click()
  await click(page,'取消')
  expect(await argsFor(page,'cache_clean')).toEqual([])
  await clean.click()
  await click(page,'确认清理')
  await expect(page.getByText(/清理中 · 50%/)).toBeVisible()
  await expect(clean).toBeDisabled()
  await page.evaluate(()=>(window as any).finish())
  await expect(page.getByText(/模拟失败/)).toBeVisible()
  expect(await argsFor(page,'cache_clean')).toEqual([{request:{scan_id:42,ids:['a']}}])
  expect(await argsFor(page,'cache_scan')).toHaveLength(2)
  expect(await page.evaluate(()=>(window as any).listeners.has('cache:progress'))).toBe(false)
  expect(await argsFor(page,'host_open_plugin')).toEqual([{id:'cache'}])
})

test('local widgets are opt-in and only show aggregate results from opened tools',async({page},info)=>{
  await expect(page.locator('.widget')).toHaveCount(0)
  await click(page,'添加小组件')
  for(const name of ['网络体检','清理概览']){
    await page.getByRole('dialog').locator('.line').filter({hasText:name}).getByRole('button',{name:'添加'}).click()
  }
  await click(page,'完成')
  const widgets=page.locator('.widget-grid')
  await expect(widgets).toContainText('打开本机体检后可查看检测结果')
  await expect(widgets).toContainText('打开垃圾清理后可查看扫描结果')
  expect(await page.evaluate(()=>(window as any).calls.map((c:any)=>c.cmd))).toEqual(['host_list_plugins'])
  const home=page.getByRole('link',{name:'首页'})
  await click(page,'网络体检')
  await page.getByLabel('监测频率').selectOption('15')
  await click(page,'开始监测')
  await expect(page.getByText('198.51.•••.•••')).toBeVisible()
  await home.click()
  await expect(widgets).toContainText('1 / 1')
  await expect(widgets).toContainText('15 分钟')
  await expect(widgets).not.toContainText(/private-node|test-route|198\.51|203\.0/)
  await click(page,'清理概览')
  await expect(page.getByText('可回收 2.0 KB')).toBeVisible()
  await home.click()
  await expect(widgets).toContainText('2.0 KB')
  await expect(widgets).toContainText('1 项')
  await expect(widgets).not.toContainText('构建缓存')
  await expect.poll(async()=>(await argsFor(page,'health_overview')).length).toBeGreaterThanOrEqual(2)
  expect(await argsFor(page,'health_action')).toHaveLength(2)
  expect(await argsFor(page,'cache_scan')).toHaveLength(1)
  expect(await argsFor(page,'cache_clean')).toEqual([])
  await widgets.screenshot({path:info.outputPath('widgets.png')})
  await page.emulateMedia({colorScheme:'dark'})
  await expect(page.locator('html')).toHaveAttribute('data-theme','dark')
  await widgets.screenshot({path:info.outputPath('widgets-dark.png')})
  await click(page,'管理插件')
  await page.getByRole('switch',{name:'垃圾清理'}).click()
  await click(page,'确认停用')
  await expect(widgets.locator('.widget')).toHaveCount(1)
  await page.getByRole('switch',{name:'垃圾清理'}).click()
  await page.keyboard.press('Escape')
  await expect(widgets).toContainText('打开垃圾清理后可查看扫描结果')
  await page.reload()
  await expect(widgets.locator('.widget')).toHaveCount(2)
  await expect(widgets).not.toContainText('2.0 KB')
  expect(await argsFor(page,'health_overview')).toHaveLength(0)
  expect(await argsFor(page,'cache_scan')).toHaveLength(0)
})

test('inactive plugin tile needs explicit enable and exit warnings stack above confirmation',async({page},info)=>{
  await page.locator('article[data-id=proxygo] h3').click()
  expect(await argsFor(page,'host_configure_plugin')).toEqual([])
  await click(page,'启用 ProxyGo')
  expect(await argsFor(page,'host_configure_plugin')).toHaveLength(1)
  await click(page,'打开 垃圾清理')
  await page.getByRole('checkbox',{name:/构建缓存/}).check()
  await click(page,'清理所选 1')
  const dialog=page.getByRole('dialog')
  await expect(dialog).toContainText('Docker context: demo-A')
  await expect(dialog).toContainText('预计释放 2.0 KB')
  await page.screenshot({path:info.outputPath('confirm.png')})
  await page.evaluate(()=>(window as any).listeners.get('host:exit-blocked')({payload:'模拟任务尚未完成'}))
  await expect(page.getByRole('alertdialog')).toContainText('模拟任务尚未完成')
  await click(page,'知道了')
  await expect(dialog).toBeVisible()
  await click(page,'取消')
  expect(await argsFor(page,'cache_clean')).toEqual([])
})

test('cache cancellation clears the consumed plan and needs a new scan',async({page})=>{
  await click(page,'打开 垃圾清理')
  await page.getByRole('checkbox',{name:/构建缓存/}).check()
  await click(page,'清理所选 1')
  await click(page,'确认清理')
  await expect(page.getByText(/清理中 · 50%/)).toBeVisible()
  await click(page,'取消任务')
  await expect(page.getByRole('alert')).toContainText('清理已取消')
  await expect(page.getByRole('button',{name:/清理所选/})).toBeDisabled()
  await click(page,'重新扫描')
  await expect(page.getByRole('checkbox',{name:/构建缓存/})).not.toBeChecked()
  expect(await argsFor(page,'cache_cancel')).toHaveLength(1)
  expect(await argsFor(page,'cache_clean')).toHaveLength(1)
})

test('stale confirmation requires a fresh scan and a fresh selection',async({page})=>{
  await page.evaluate(()=>{
    const core=(window as any).__TAURI__.core, invoke=core.invoke
    core.invoke=async(cmd:string,args:any)=>{
      if(cmd==='cache_clean') throw Error('清理目标已变化，请重新扫描并确认')
      return invoke(cmd,args)
    }
  })
  await click(page,'打开 垃圾清理')
  await page.getByRole('checkbox',{name:/构建缓存/}).check()
  await click(page,'清理所选 1')
  await click(page,'确认清理')
  await expect(page.getByRole('alert')).toContainText('清理目标已变化')
  await expect(page.getByRole('checkbox')).toHaveCount(0)
  await click(page,'重新扫描')
  await expect(page.getByRole('checkbox',{name:/构建缓存/})).not.toBeChecked()
  await expect(page.getByRole('button',{name:/清理所选/})).toBeDisabled()
})

test('a cancelled scan stays stopped after returning to the workspace',async({page})=>{
  await page.evaluate(()=>{
    const core=(window as any).__TAURI__.core, invoke=core.invoke
    let stop:()=>void
    core.invoke=async(cmd:string,args:any)=>{
      if(cmd==='cache_cancel'){stop();return}
      if(cmd==='cache_scan' && !stop){
        await new Promise<void>(resolve=>stop=resolve)
        throw Error('操作已取消')
      }
      return invoke(cmd,args)
    }
  })
  await click(page,'打开 垃圾清理')
  await click(page,'取消任务')
  await expect(page.getByRole('alert')).toContainText('操作已取消')
  await page.getByRole('link',{name:'首页'}).click()
  await page.getByRole('link',{name:'垃圾清理'}).click()
  await expect(page.getByRole('alert')).toContainText('操作已取消')
  await click(page,'重新扫描')
  await expect(page.getByText('可回收 2.0 KB')).toBeVisible()
})

test('task center follows a hidden cleanup, blocks release, cancels and clears history',async({page},info)=>{
  await click(page,'打开 垃圾清理')
  await page.getByRole('checkbox',{name:/构建缓存/}).check()
  await click(page,'清理所选 1')
  await click(page,'确认清理')
  await expect(page.getByText(/清理中 · 50%/)).toBeVisible()
  await page.getByRole('link',{name:'任务中心'}).click()
  await expect(page.locator('.center progress')).toHaveAttribute('value','50')
  await page.screenshot({path:info.outputPath('tasks.png')})
  await click(page,'运行诊断')
  await expect(page.getByRole('button',{name:'释放 垃圾清理'})).toBeDisabled()
  await click(page,'任务')
  await click(page,'取消任务')
  await expect(page.getByText('当前没有正在执行的任务')).toBeVisible()
  expect(await argsFor(page,'cache_cancel')).toHaveLength(1)
  await expect(page.locator('.record').last()).toContainText('垃圾清理')
  await click(page,'清空记录')
  await expect(page.locator('.record')).toHaveCount(0)
  await page.getByRole('link',{name:'垃圾清理'}).click()
  await expect(page.getByRole('alert')).toContainText('清理已取消')
})

test('status events update cards and diagnostics without hidden reads or private details',async({page})=>{
  await click(page,'打开 本机体检')
  await expect(page.getByRole('heading',{name:'本机体检'})).toBeVisible()
  await page.getByRole('link',{name:'首页'}).click()
  const before=await argsFor(page,'health_action')
  await page.evaluate(()=>{
    const w=window as any
    const payload={health:{state:'running',detail:'private-node'}}
    w.listeners.get('host:status')({payload})
    const invoke=w.__TAURI__.core.invoke
    w.__TAURI__.core.invoke=(cmd:string,args:any)=>cmd==='host_runtime_status'?payload:invoke(cmd,args)
  })
  await expect(page.locator('.card[data-id=health] .badge')).toHaveText('运行中')
  await page.getByRole('link',{name:'任务中心'}).click()
  await click(page,'运行诊断')
  await click(page,'刷新状态')
  await click(page,'复制诊断摘要')
  const report=await page.evaluate(()=>(window as any).copied)
  expect(report).not.toContain('private-node')
  expect(JSON.parse(report)).toContainEqual(expect.objectContaining({id:'health',state:'running'}))
  expect(await argsFor(page,'health_action')).toEqual(before)
})

async function junkFixture(page:Page){
  await page.evaluate(()=>{
    localStorage.setItem('toolbox.cache.options.v1',JSON.stringify({downloads:true,projects:true,documents:true,containers:true,exclude:[]}))
    const core=(window as any).__TAURI__.core,invoke=core.invoke
    core.invoke=async(cmd:string,args:any)=>{
      if(!['cache_scan','cache_reveal','cache_clean'].includes(cmd))return invoke(cmd,args)
      ;(window as any).calls.push({cmd,args:JSON.parse(JSON.stringify(args))})
      if(cmd==='cache_scan'){
        const items=[
          ['pip','开发缓存','~/.cache/pip',500,'trash'],
          ['旧版.dmg','安装包','~/Downloads/旧版.dmg',250,'trash'],
          ['私人.mp4','大文件','~/Downloads/私人.mp4',900,'inspect'],
          ['相片.jpg','大文件','~/Desktop/相片.jpg',50,'inspect'],
          ['Chrome','应用缓存','~/Library/Caches/Google/Chrome/Default/Cache',300,'trash'],
          ['Demo / target','构建产物','~/Projects/Demo/target',1700,'trash'],
          ['Docker','容器工具','Docker context: demo-A',400,'prune'],
        ] as const
        return {protection:1,scan_id:88,scanned_at:1700100100,free_bytes:128*1024**3,disk_bytes:512*1024**3,
          targets:items.map(([name,category,path,mb,method],i)=>({id:String(i),name,category,path,size_bytes:mb*1024**2,
            available:true,review:i!==0,cleanable:method!=='inspect',method,modified:i===2?1700100000:1600100100}))}
      }
      if(cmd==='cache_clean')return {items:[{id:'1',name:'旧版.dmg',success:true,bytes_removed:250*1024**2}],total_bytes:250*1024**2,cancelled:false}
    }
  })
  await click(page,'打开 垃圾清理')
  await expect(page.getByText('128.0 GB')).toBeVisible()
}
test('select all respects filters and leaves cleanup confirmations unchecked',async({page})=>{
  await junkFixture(page)
  const checked=page.locator('.target input:checked')
  await expect(checked).toHaveCount(0)
  await click(page,'全选')
  await expect(checked).toHaveCount(5)
  await click(page,'清理所选 5')
  const dialog=page.getByRole('dialog')
  await expect(dialog.getByRole('checkbox',{checked:false})).toHaveCount(2)
  await expect(dialog.getByRole('button',{name:'确认清理'})).toBeDisabled()
  await click(page,'取消')
  await click(page,'取消全选')
  await expect(checked).toHaveCount(0)
  await page.getByLabel('搜索结果').fill('Chrome')
  await click(page,'全选')
  await expect(checked).toHaveCount(1)
  await page.getByLabel('搜索结果').clear()
  await expect(checked).toHaveCount(0)
  await click(page,'开发缓存')
  await click(page,'全选')
  await expect(checked).toHaveCount(3)
  await click(page,'重新扫描')
  await expect(page.locator('.target')).toHaveCount(3)
  await expect(checked).toHaveCount(0)
  expect(await argsFor(page,'cache_clean')).toEqual([])
})
test('select all skips disabled rows and newly loaded rows until selected again',async({page})=>{
  await page.evaluate(()=>{
    const core=(window as any).__TAURI__.core,invoke=core.invoke
    core.invoke=async(cmd:string,args:any)=>{
      const result=await invoke(cmd,args)
      if(cmd==='cache_scan')result.targets=Array.from({length:61},(_,i)=>({
        ...result.targets[0],id:String(i),name:'缓存 '+i,cleanable:i!==0,size_bytes:100-i
      }))
      return result
    }
  })
  await click(page,'打开 垃圾清理')
  const checked=page.locator('.target input:checked')
  await click(page,'全选')
  await expect(checked).toHaveCount(59)
  await click(page,'显示更多')
  await expect(checked).toHaveCount(59)
  await expect(page.getByRole('checkbox',{name:/缓存 60/})).not.toBeChecked()
  await click(page,'全选')
  await expect(checked).toHaveCount(60)
  await expect(page.getByRole('checkbox',{name:/缓存 0/})).not.toBeChecked()
  await click(page,'取消全选')
  await expect(checked).toHaveCount(0)
  await page.getByLabel('搜索结果').fill('缓存 0')
  await expect(page.getByRole('button',{name:'全选'})).toBeDisabled()
})
test('sensitive items require review and history contains only totals',async({page},info)=>{
  await junkFixture(page)
  await page.screenshot({path:info.outputPath('smart.png'),animations:'disabled'})
  await click(page,'筛选构建产物')
  await expect(page.locator('.target')).toHaveCount(1)
  await expect(page.locator('.target')).toContainText('Demo / target')
  await click(page,'安装包')
  const installer=page.getByRole('checkbox',{name:/旧版.dmg/})
  await expect(installer).not.toBeChecked()
  await installer.check()
  await page.getByLabel('搜索结果').fill('missing')
  await expect(page.getByRole('button',{name:/清理所选/})).toBeDisabled()
  await page.getByLabel('搜索结果').clear()
  await expect(installer).not.toBeChecked()
  await installer.check()
  await click(page,'清理所选 1')
  const dialog=page.getByRole('dialog')
  await expect(dialog).toContainText('~/Downloads/旧版.dmg')
  await expect(dialog.getByText('确认清理')).toBeDisabled()
  await dialog.getByRole('checkbox').check()
  await click(page,'确认清理')
  await expect(page.getByRole('status')).toContainText('已移入废纸篓 250.0 MB')
  expect(await argsFor(page,'cache_clean')).toEqual([{request:{scan_id:88,ids:['1'],confirm_review:true}}])
  await click(page,'清理记录')
  await expect(page.locator('.plugin-page')).toContainText('250.0 MB')
  expect(await page.evaluate(()=>localStorage.getItem('toolbox.cache.history.v1'))).not.toContain('旧版.dmg')
  await click(page,'清空记录')
  await expect(page.getByText('还没有清理记录')).toBeVisible()
})
test('large files are filterable and read-only, prune needs separate consent',async({page},info)=>{
  await junkFixture(page)
  await click(page,'大文件')
  await expect(page.getByText('私人.mp4',{exact:true})).toBeVisible()
  await expect(page.getByText('相片.jpg',{exact:true})).toHaveCount(0)
  await page.getByLabel('最小文件大小').selectOption('10')
  await page.getByLabel('文件类型').selectOption('图片')
  await page.getByLabel('修改时间').selectOption('30')
  await expect(page.getByText('私人.mp4',{exact:true})).toHaveCount(0)
  await expect(page.getByText('相片.jpg',{exact:true})).toBeVisible()
  await expect(page.getByRole('checkbox')).toHaveCount(0)
  await expect(page.getByRole('button',{name:/清理所选/})).toHaveCount(0)
  await expect(page.getByRole('button',{name:/全选/})).toHaveCount(0)
  await click(page,'显示位置 相片.jpg')
  expect(await argsFor(page,'cache_reveal')).toEqual([{id:'3',scan_id:88}])
  await page.emulateMedia({colorScheme:'dark'})
  await page.screenshot({path:info.outputPath('large-dark.png'),animations:'disabled'})
  await click(page,'开发缓存')
  await page.getByRole('checkbox',{name:/Docker/}).check()
  await click(page,'清理所选 1')
  const dialog=page.getByRole('dialog')
  await dialog.getByRole('checkbox',{name:/逐项/}).check()
  await expect(dialog.getByText('确认清理')).toBeDisabled()
  await dialog.getByRole('checkbox',{name:/永久/}).check()
  await expect(dialog.getByText('确认清理')).toBeEnabled()
  await click(page,'取消')
  expect(await argsFor(page,'cache_clean')).toEqual([])
})
test('scan scopes opt in, protect paths and persist, widget refresh only scans',async({page})=>{
  await click(page,'添加小组件')
  await page.getByRole('dialog').locator('.line').filter({hasText:'清理概览'}).getByRole('button',{name:'添加'}).click()
  await click(page,'完成')
  await click(page,'打开 垃圾清理')
  await click(page,'偏好设置')
  const scope=page.getByRole('switch',{name:'开发项目'})
  await expect(scope).toHaveAttribute('aria-checked','false')
  await scope.click()
  await page.getByLabel('保护路径').fill('~/../personal')
  await click(page,'保存并扫描')
  await expect(page.getByRole('alert')).toContainText('上级目录')
  expect(await argsFor(page,'cache_scan')).toHaveLength(1)
  await page.getByLabel('保护路径').fill('~/Projects/keep')
  await click(page,'保存并扫描')
  await expect(page.getByRole('heading',{name:'智能清理'})).toBeVisible()
  expect((await argsFor(page,'cache_scan'))[1].options).toMatchObject({projects:true,downloads:false,exclude:['~/Projects/keep']})
  await page.getByRole('link',{name:'首页'}).click()
  const widget=page.locator('[data-widget="cache/summary"]')
  await expect(widget).toContainText('128.0 GB')
  await expect(widget).not.toContainText(/旧版|私人|Projects|Chrome/)
  await widget.getByRole('button',{name:'重新扫描'}).click()
  await expect.poll(async()=>(await argsFor(page,'cache_scan')).length).toBe(3)
  expect(await argsFor(page,'cache_clean')).toHaveLength(0)
})
