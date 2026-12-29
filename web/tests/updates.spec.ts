import {test,expect} from '@playwright/test'

test.beforeEach(async({page})=>{
  page.on('pageerror',e=>{throw e})
  await page.addInitScript(()=>{
    const calls:any[]=[]
    Object.assign(window,{calls,__TAURI__:{
      event:{listen:async()=>()=>{}},
      core:{invoke:async(cmd:string,args:any)=>{
        calls.push({cmd,args})
        if(cmd==='host_list_plugins')return []
        if(cmd==='host_updates'){
          if(args.refresh&&(window as any).offline)throw Error('无法读取更新清单')
          return {channel:args.channel,checked:args.refresh?Date.now()/1000:0,rows:[
            {id:'toolbox',name:'Toolbox',version:'0.1.0'},
            {id:'health',name:'本机体检',version:'0.1.0',target:'0.2.0',size:512000,notes:'修复调度'},
            {id:'cache',name:'垃圾清理',version:'0.1.0',target:'0.3.0',requires:'1.0.0'}
          ]}
        }
        if(cmd==='host_apply_update')throw Error('插件任务仍在执行')
        throw Error(cmd)
      }}
    }})
  })
  await page.goto('/#/updates')
  await expect(page.getByRole('heading',{name:'更新中心'})).toBeVisible()
})

test('compatible updates require confirmation and retain the running version on failure',async({page})=>{
  const health=page.locator('article[data-id=health]')
  await expect(page.locator('article[data-id=cache]')).toContainText('请先升级 Toolbox')
  await expect(page.getByText('立即更新')).toHaveCount(1)
  await health.getByText('立即更新').click()
  await page.getByRole('button',{name:'取消'}).click()
  expect(await page.evaluate(()=>(window as any).calls.some((c:any)=>c.cmd==='host_apply_update'))).toBe(false)
  await health.getByText('立即更新').click()
  await page.getByRole('button',{name:'确认更新'}).click()
  await expect(page.getByRole('alert')).toContainText('插件任务仍在执行')
  await expect(health).toHaveAttribute('data-version','0.1.0')
  await page.evaluate(()=>{(window as any).offline=true})
  await page.getByRole('button',{name:'检查更新'}).click()
  await expect(page.getByRole('alert')).toContainText('无法读取更新清单')
  await expect(health).toContainText('修复调度')
})

test('channel and opt-in settings persist in a compact window',async({page})=>{
  await page.setViewportSize({width:1024,height:640})
  await page.getByRole('button',{name:'测试版'}).click()
  await page.getByRole('switch',{name:'后台下载'}).click()
  await page.getByRole('switch',{name:'每天自动检查'}).click()
  await page.reload()
  await expect(page.getByRole('button',{name:'测试版'})).toHaveAttribute('aria-pressed','true')
  await expect(page.getByRole('switch',{name:'后台下载'})).toBeDisabled()
  await page.getByRole('switch',{name:'每天自动检查'}).click()
  await expect(page.getByRole('switch',{name:'后台下载'})).toBeChecked()
  expect(await page.locator('.update-center').evaluate(e=>e.scrollWidth<=e.clientWidth)).toBe(true)
})

test('a failed batch download prevents every install',async({page})=>{
  await page.evaluate(()=>{
    const w=window as any
    const old=w.__TAURI__.core.invoke
    w.__TAURI__.core.invoke=async(cmd:string,args:any)=>{
      if(cmd==='host_apply_update'){
        w.calls.push({cmd,args})
        if(args.request.id==='toolbox')throw Error('签名校验失败')
        return old('host_updates',{channel:'stable',refresh:false})
      }
      const result=await old(cmd,args)
      if(cmd==='host_updates')result.rows[0].target='0.2.0'
      return result
    }
  })
  await page.getByText('检查更新').click()
  await page.locator('[data-batch]').click()
  await expect(page.getByRole('dialog')).toContainText('本机体检')
  await page.locator('[data-batch-confirm]').click()
  await expect(page.getByRole('alert')).toContainText('尚未切换任何版本')
  expect(await page.evaluate(()=>(window as any).calls.filter((c:any)=>c.cmd==='host_apply_update')
    .map((c:any)=>[c.args.request.action,c.args.request.id]))).toEqual([['download','health'],['download','toolbox']])
})
