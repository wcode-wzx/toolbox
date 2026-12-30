import {expect,test} from '@playwright/test'

test('keyboard sharing requires consent and follows background status',async({page},info)=>{
  await page.setViewportSize({width:1024,height:640})
  await page.addInitScript(()=>{
    const calls:string[]=[]
    let status:Function|undefined
    let snapshot:any={phase:'idle',access:false,target:null,error:null,
      hostAccess:false,appPath:'/Applications/Toolbox KeyShare.app',
      workerPath:'/Applications/Toolbox KeyShare.app/Contents/MacOS/plugin-keyshare'}
    Object.assign(window,{calls,clip:(value:string)=>{snapshot.clipboard=value},change:(phase:string,bidirectional=true)=>{
      if(snapshot.phase==='connecting' && phase==='local'){
        if(typeof snapshot.target.clipboard!=='boolean')throw Error('missing clipboard preference')
        snapshot.clipboard=snapshot.target.clipboard?'starting':'off'
      }
      snapshot={...snapshot,phase,bidirectional}
      status?.({payload:{keyshare:{state:'running',detail:phase}}})
    },__TAURI__:{
      event:{listen:async(name:string,fn:Function)=>{if(name==='host:status')status=fn;return ()=>{}}},
      core:{invoke:async(cmd:string,args:any)=>{
        calls.push(cmd)
        switch(cmd){
          case 'host_list_plugins': return [{id:'keyshare',name:'键鼠共享',version:'0.3.2',entry:'keyshare',enabled:true,available:true,started:false,platforms:['macos']}]
          case 'host_open_plugin': return
          case 'keyshare_access': snapshot.hostAccess=true; break
          case 'keyshare_connect':
            if(!snapshot.access) {
              snapshot={...snapshot,phase:'permission',error:'Mac 未允许当前进程接管键鼠，尚未连接 Ubuntu。'}
            } else {
              snapshot={...snapshot,phase:'connecting',target:args}
            }
            break
          case 'keyshare_switch':
            if(snapshot.phase!=='local')throw Error('unexpected switch')
            // The worker acknowledges the request before the session thread switches.
            break
          case 'keyshare_clipboard':
            snapshot.clipboard=args.enabled?'starting':'off'
            break
          case 'keyshare_disconnect': snapshot.phase='idle'; snapshot.clipboard='off'; break
          case 'keyshare_status':
            if(args?.verify) snapshot={...snapshot,access:true,phase:'idle',error:null}
            break
          default: throw Error(cmd)
        }
        return structuredClone(snapshot)
      }}
    }})
  })
  await page.goto('/')
  const button=(name:string)=>page.getByRole('button',{name,exact:true})
  await button('打开 键鼠共享').click()
  await expect(page.locator('.ks-tip').first()).toContainText('Fn + Tab')
  await expect(page.locator('.ks-tip').first()).toContainText('再按一次返回 Mac')
  const address=page.getByLabel('Ubuntu SSH 地址')
  const clipboard=page.getByRole('switch',{name:'共享剪贴板'})
  await expect(clipboard).toBeEnabled()
  await expect(clipboard).toBeChecked()
  await expect(page.getByText('连接后自动开启')).toBeVisible()
  await clipboard.click()
  await expect(page.getByText('连接后保持关闭')).toBeVisible()
  await clipboard.click()
  await address.fill('   ')
  await expect(button('连接 Ubuntu')).toBeDisabled()
  await address.fill('demo@192.168.1.20')
  await expect(button('连接 Ubuntu')).toBeEnabled()
  await expect(page.locator('.ks-access code')).toHaveText('/Applications/Toolbox KeyShare.app')
  await button('连接 Ubuntu').click()
  await expect(page.getByRole('alert')).toContainText('尚未连接 Ubuntu')
  await expect(button('连接 Ubuntu')).toBeEnabled()
  await button('打开辅助功能设置').click()
  await expect(page.locator('.ks-access code')).toContainText('/Contents/MacOS/plugin-keyshare')
  await page.screenshot({path:info.outputPath('permission.png')})
  await button('重新检查').click()
  await expect(page.getByText('Mac 键鼠权限可用')).toBeVisible()
  await expect(page.getByRole('alert')).toHaveCount(0)
  await expect(address).toHaveValue('demo@192.168.1.20')
  await button('Ubuntu 在左侧').click()
  await expect(button('Ubuntu 在左侧')).toHaveAttribute('aria-pressed','true')
  await page.screenshot({path:info.outputPath('keyshare.png')})
  await address.press('Enter')
  await expect(button('取消连接')).toBeVisible()
  await expect(clipboard).toBeDisabled()
  await expect(address).toBeDisabled()
  await button('取消连接').click()
  await button('连接 Ubuntu').click()
  await expect(button('取消连接')).toBeVisible()
  await expect(button('切到 Ubuntu')).toHaveCount(0)
  await page.evaluate(()=>(window as any).change('local'))
  await expect(page.locator('.ks-status')).toHaveText('已连接 · 控制 Mac')
  await expect(page.getByText('双向切换')).toBeVisible()
  await expect(page.getByText('移到 Mac 左边缘切入，移到 Ubuntu 右边缘返回。键盘跟随鼠标。')).toBeVisible()
  await expect(clipboard).toBeChecked()
  expect(await page.evaluate(()=>(window as any).calls)).not.toContain('keyshare_clipboard')
  await expect(page.getByText('正在连接剪贴板…')).toBeVisible()
  await page.evaluate(()=>(window as any).clip('on'))
  await expect(page.getByText('双向同步中')).toBeVisible()
  await expect(clipboard).toBeChecked()
  await page.screenshot({path:info.outputPath('connected.png')})
  for(const colorScheme of ['dark','light'] as const){
    await page.emulateMedia({colorScheme})
    await expect(clipboard.locator('*')).toHaveCount(0)
    await expect.poll(()=>clipboard.evaluate(el=>{
      const knob=getComputedStyle(el,'::after')
      const x=new DOMMatrixReadOnly(knob.transform==='none'?'':knob.transform).m41
      const padding=parseFloat(getComputedStyle(el).paddingLeft)
      return x>0 && x+parseFloat(knob.width)+2*padding<=el.clientWidth
    })).toBe(true)
    await page.locator('.ks-clipboard').screenshot({path:info.outputPath('switch-'+colorScheme+'.png')})
  }
  await button('切到 Ubuntu').click()
  expect(await page.evaluate(()=>(window as any).calls)).toContain('keyshare_switch')
  await page.evaluate(()=>(window as any).change('remote'))
  await expect(page.locator('.ks-status')).toHaveText('正在控制 Ubuntu')
  await expect(clipboard).toBeChecked()
  await expect(page.locator('.ks-tip').first()).toContainText('Fn + Tab 返回 Mac，保持连接')
  await expect(page.getByText('紧急返回')).toBeVisible()
  await expect(button('切到 Ubuntu')).toHaveCount(0)
  await page.evaluate(()=>(window as any).change('local',false))
  await expect(page.locator('.ks-status')).toHaveText('已连接 · 控制 Mac')
  await expect(page.getByText('双向切换')).toHaveCount(0)
  await expect(page.getByText(/未检测到可用的 X11 光标/)).toBeVisible()
  await expect(button('切到 Ubuntu')).toBeEnabled()
  await page.evaluate(()=>(window as any).clip('failed'))
  await expect(page.getByText(/剪贴板连接中断/)).toBeVisible()
  await expect(clipboard).not.toBeChecked()
  await clipboard.click()
  await expect(clipboard).toBeChecked()
  await clipboard.click()
  await expect(clipboard).not.toBeChecked()
  await page.emulateMedia({colorScheme:'dark'})
  await page.getByText('如何设置 Ubuntu 和 SSH？').click()
  await expect(page.locator('pre')).toContainText('modprobe uinput')
  expect(await page.locator('.plugin-scroll').evaluate(e=>e.scrollWidth-e.clientWidth)).toBeLessThanOrEqual(1)
  await button('断开连接').click()
  await expect(clipboard).toBeEnabled()
  await expect(clipboard).not.toBeChecked()
  await expect(address).toBeEnabled()
  expect(await page.evaluate(()=>(window as any).calls.filter((c:string)=>c==='keyshare_connect'))).toHaveLength(3)
  await page.reload()
  await expect(page.getByRole('heading',{name:'键鼠共享'})).toBeVisible()
  await expect(clipboard).not.toBeChecked()
  await button('重新检查').click()
  await address.fill('demo@192.168.1.20')
  await button('连接 Ubuntu').click()
  await expect(button('取消连接')).toBeVisible()
  await page.evaluate(()=>(window as any).change('local'))
  await expect(page.getByText('已关闭',{exact:true})).toBeVisible()
  await expect(clipboard).not.toBeChecked()
})
