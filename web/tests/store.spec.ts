import {test, expect} from '@playwright/test'
import registry from '../../registry/registry.json' with {type:"json"}

test.beforeEach(async({page})=>{
  page.on('pageerror',error=>{throw error})
  await page.addInitScript(({plugins})=>{
    const calls:string[]=[]
    const links:unknown[]=[]
    const installed=plugins.map(p=>({...p,entry:p.id,enabled:p.id!=='cache',available:true,startup:false,started:false}))
    Object.assign(window,{calls,links,__TAURI__:{
      event:{listen:async()=>()=>{}},
      core:{invoke:async(command:string,args:any)=>{
        calls.push(command)
        if(command==='host_list_plugins')return installed
        if(command==='host_store_catalog'){
          calls.push(args.mode)
          const remote=args.mode!=='local'
          const entries=plugins.map(p=>({...p,installedVersion:p.version,
            update:remote&&p.id==='cache',version:remote&&p.id==='cache'?'0.2.0':p.version,
            permissions:p.capabilities,addedPermissions:[],incompatibility:null}))
          if(remote)entries.push({...entries[0],id:'sample.demo',name:'Demo',official:false,repository:'sample/demo',
            runtime:'web',installedVersion:null,update:false,incompatibility:'需要插件 API v2',
            release:{tag:'sample.demo-v1.0.0',assets:[]}} as any)
          return {source:args.mode==='local'?'bundled':args.mode==='private'?'github':'cache',entries,
            checkedAt:remote?1700000000:null,warning:args.mode==='public'?'无法读取公开索引':null}
        }
        if(command==='host_open_github')links.push(args)
        if(command==='proxygo_overview')return {hosts:0,connected:0,pending:0,up:0,down:0}
        if(command==='health_action')return {history:[],minutes:0,running:false}
      }}
    }})
  },registry)
  await page.goto('/')
  await expect(page.getByRole('link',{name:'插件商店'})).toBeVisible()
})

test('lazy store, filters and offline / CLI version checks',async({page},testInfo)=>{
  expect(await page.evaluate(()=>(window as any).calls)).not.toContain('host_store_catalog')
  await page.getByRole('link',{name:'插件商店'}).click()
  await expect(page.getByText(/内置索引/)).toBeVisible()
  await expect(page.getByRole('article')).toHaveCount(5)
  expect(await page.evaluate(()=>(window as any).calls)).toContain('local')
  await page.screenshot({path:testInfo.outputPath('store.png')})
  await page.getByLabel('插件分类').selectOption('网络')
  await expect(page.getByRole('article')).toHaveCount(2)
  await page.getByLabel('搜索商店').fill('ssh')
  await expect(page.getByRole('article')).toHaveCount(1)
  await page.getByLabel('插件分类').selectOption('')
  await page.getByLabel('搜索商店').fill('')
  await page.getByRole('button',{name:'检查更新'}).click()
  await expect(page.getByRole('alert')).toContainText('无法读取公开索引')
  await page.getByRole('button',{name:'有更新'}).click()
  await expect(page.getByRole('article')).toHaveCount(1)
  await page.getByRole('button',{name:'缓存清理 详情'}).click()
  const modal=page.getByRole('dialog')
  await expect(modal).toContainText('0.1.0')
  await expect(modal).toContainText('0.2.0')
  await expect(modal).toContainText('cache-cleanup')
  await modal.getByText('查看源码').click()
  await page.keyboard.press('Escape')
  await page.getByRole('button',{name:'CLI 检查'}).click()
  await expect(page.getByRole('alert')).toHaveCount(0)
  await page.getByRole('button',{name:'社区'}).click()
  await page.getByRole('button',{name:'Demo 详情'}).click()
  await expect(modal).toContainText('需要插件 API v2')
  await expect(modal.getByText('打开插件')).toHaveCount(0)
  await modal.getByText('查看发布页').click()
  expect(await page.evaluate(()=>(window as any).links)).toEqual([
    {repository:'wcode-wzx/toolbox',plugin:'cache'},{repository:'sample/demo',tag:'sample.demo-v1.0.0'}])
})
test('bottom credit remains accessible and links to the project',async({page})=>{
  await expect(page.getByRole('button',{name:'https://github.com/wcode-wzx/toolbox',exact:true})).toBeVisible()
  await page.setViewportSize({width:1024,height:640})
  await expect(page.getByRole('button',{name:'https://github.com/wcode-wzx/toolbox',exact:true})).toBeInViewport({ratio:1})
  const author=page.getByRole('button',{name:/作者 wcode-wzx/})
  await expect(author).toBeInViewport({ratio:1})
  await author.hover()
  await expect(page.getByRole('tooltip')).toContainText('github.com/wcode-wzx/toolbox')
  await author.click()
  await expect(page.getByRole('dialog')).toContainText('https://github.com/wcode-wzx/toolbox')
  await page.getByText('打开 GitHub').click()
  expect(await page.evaluate(()=>(window as any).links)).toEqual([{repository:'wcode-wzx/toolbox'}])
  await page.keyboard.press('Escape')
  await page.getByRole('link',{name:'插件商店'}).click()
  await page.getByRole('button',{name:'缓存清理 详情'}).click()
  await page.getByRole('button',{name:'启用并打开'}).click()
  await expect(page).toHaveURL(/#\/plugin\/cache$/)
  expect(await page.evaluate(()=>(window as any).calls)).toContain('host_configure_plugin')
})
