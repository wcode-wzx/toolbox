import {expect,test,type Page} from '@playwright/test'

const click=(page:Page,name:string)=>page.getByRole('button',{name,exact:true}).click()
const argsFor=(page:Page,cmd:string)=>page.evaluate(cmd=>
  (window as any).calls.filter((v:any)=>v.cmd===cmd).map((v:any)=>v.args),cmd)

test.beforeEach(async({page})=>{
  page.on('pageerror',e=>{throw e})
  await page.addInitScript(()=>{
    const calls:{cmd:string,args:any}[]=[]
    const plugins=[['proxygo','ProxyGo'],['health','本机体检'],['cache','缓存清理']].map(([id,name])=>({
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
          case 'cache_scan':return {scan_id:42,scanned_at:1700100100,targets:[
            {id:'a',name:'构建缓存',path:'Docker context: demo-A',available:true,cleanable:true,size_bytes:2048},
            {id:'b',name:'不可清理',available:true,cleanable:false,size_bytes:500}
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
  await click(page,'打开 缓存清理')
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
  await click(page,'打开 缓存清理')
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
  for(const name of ['网络体检','缓存概览']){
    await page.getByRole('dialog').locator('.line').filter({hasText:name}).getByRole('button',{name:'添加'}).click()
  }
  await click(page,'完成')
  const widgets=page.locator('.widget-grid')
  await expect(widgets).toContainText('打开本机体检后可查看检测结果')
  await expect(widgets).toContainText('打开缓存清理后可查看扫描结果')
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
  await click(page,'缓存概览')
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
  await page.getByRole('switch',{name:'缓存清理'}).click()
  await click(page,'确认停用')
  await expect(widgets.locator('.widget')).toHaveCount(1)
  await page.getByRole('switch',{name:'缓存清理'}).click()
  await page.keyboard.press('Escape')
  await expect(widgets).toContainText('打开缓存清理后可查看扫描结果')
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
  await click(page,'打开 缓存清理')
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
  await click(page,'打开 缓存清理')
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
  await click(page,'打开 缓存清理')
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
  await click(page,'打开 缓存清理')
  await click(page,'取消任务')
  await expect(page.getByRole('alert')).toContainText('操作已取消')
  await page.getByRole('link',{name:'首页'}).click()
  await page.getByRole('link',{name:'缓存清理'}).click()
  await expect(page.getByRole('alert')).toContainText('操作已取消')
  await click(page,'重新扫描')
  await expect(page.getByText('可回收 2.0 KB')).toBeVisible()
})

test('task center follows a hidden cleanup, blocks release, cancels and clears history',async({page},info)=>{
  await click(page,'打开 缓存清理')
  await page.getByRole('checkbox',{name:/构建缓存/}).check()
  await click(page,'清理所选 1')
  await click(page,'确认清理')
  await expect(page.getByText(/清理中 · 50%/)).toBeVisible()
  await page.getByRole('link',{name:'任务中心'}).click()
  await expect(page.locator('.center progress')).toHaveAttribute('value','50')
  await page.screenshot({path:info.outputPath('tasks.png')})
  await click(page,'运行诊断')
  await expect(page.getByRole('button',{name:'释放 缓存清理'})).toBeDisabled()
  await click(page,'任务')
  await click(page,'取消任务')
  await expect(page.getByText('当前没有正在执行的任务')).toBeVisible()
  expect(await argsFor(page,'cache_cancel')).toHaveLength(1)
  await expect(page.locator('.record').last()).toContainText('缓存清理')
  await click(page,'清空记录')
  await expect(page.locator('.record')).toHaveCount(0)
  await page.getByRole('link',{name:'缓存清理'}).click()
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
