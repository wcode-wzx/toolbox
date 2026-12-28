import {test, expect, type Page} from '@playwright/test'

const commands = (page: Page) => page.evaluate(() => (window as any).commands as string[])
test.beforeEach(async ({ page }) => {
  page.on('pageerror',error => {throw error})
  await page.addInitScript(() => {
    const commands: string[] = []
    Object.assign(window, {
      commands,
      __TAURI__: {
        event: {listen: async () => () => {}},
        core: {invoke: async (command:string,args:any) => {
          commands.push(command)
          switch(command){
            case 'host_list_plugins': return [
              {id:'proxygo', name:'ProxyGo', description:'SSH 反向代理隧道、远程镜像源体检与 Docker 配置', version:'0.2.1',
                platforms:['macos','windows'], entry:'proxygo', enabled:true, available:true, startup:true, started:false, background:true},
              {id:'frameport', name:'Frameport', description:'索尼 α6700 无线照片同步、选片与导入', version:'0.2.0', platforms:['macos'], entry:'frameport', available:true, enabled:true, started:false, background:true},
              {id:'codex', name:'Codex 账号管家', description:'多账号切换、工作区快照与恢复', version:'0.16.0', platforms:['macos','linux'], entry:'codex',available:true,enabled:true,started:false,background:false},
              {id:'health', name:'本机体检', description:'Clash/Mihomo 本机网络、DNS 和分流体检', version:'0.1.0', platforms:['macos','windows','linux'], entry:'health',available:true,enabled:true,started:false,background:true},
              {id:'cache', name:'缓存清理', description:'扫描和清理本机开发工具缓存', version:'0.1.0', platforms:['macos','windows','linux'], entry:'cache',available:true,enabled:true,started:false,background:false}
            ]
            case 'host_startup_settings': return {autostart:false,tray:true}
            case 'host_set_autostart': return {autostart:args.enabled,tray:true}
            case 'host_configure_plugin':
            case 'host_open_plugin': return
            case 'proxygo_list_hosts': return []
            case 'health_action': return {history:[],minutes:0,running:false}
            case 'proxygo_overview': return {hosts:4,connected:2,pending:1,up:2048,down:1024}
            default: throw new Error('Unexpected command '+command)
          }
        }}
      }
    })
  })
  await page.goto('/')
  await expect(page.getByRole('link',{name:'Codex 账号管家'})).toBeVisible()
})
test('home, settings, layout and disable',async ({page},testInfo)=>{
  expect(await commands(page)).toEqual(['host_list_plugins'])
  await page.screenshot({path:testInfo.outputPath('home.png')})
  await page.getByRole('button',{name:'管理插件'}).click()
  const plugin = page.locator('dialog [data-id=proxygo]')
  await plugin.getByTitle('下移').click()
  await plugin.getByRole('checkbox').click()
  await expect(plugin.getByRole('checkbox')).not.toBeChecked()
  await plugin.getByRole('switch').click()
  await page.getByText('确认停用').click()
  await expect(plugin.getByRole('switch')).not.toBeChecked()
  await expect(page.getByRole('link',{name:'ProxyGo'})).toHaveCount(0)
  await plugin.getByRole('switch').click()
  await page.keyboard.press('Escape')
  await page.getByRole('button',{name:'设置'}).click()
  await page.getByText('深色').click()
  await page.getByRole('switch',{name:'登录时启动 Toolbox'}).click()
  await expect(page.getByRole('switch',{name:'登录时启动 Toolbox'})).toBeChecked()
  await page.reload()
  await expect(page.locator('html')).toHaveAttribute('data-theme','dark')
  await expect(page.locator('article h3').first()).toHaveText('Frameport')
  await page.screenshot({path:testInfo.outputPath('dark.png')})
})
test('draft and menu survive switching, polling follows visibility',async ({page},testInfo)=>{
  await page.getByRole('button',{name:'打开 ProxyGo'}).click()
  await page.getByRole('button',{name:'镜像源管理',exact:true}).click()
  await expect(page.getByRole('heading',{name:'镜像源管理'})).toBeVisible()
  await page.locator('#new-host').click()
  await page.locator('#name').fill('draft')
  await page.screenshot({path:testInfo.outputPath('workspace.png')})
  await page.getByRole('link',{name:'首页'}).click()
  await expect(page.locator('#name')).toHaveCount(0)
  const calls = await commands(page)
  await page.waitForTimeout(1150)
  expect(await commands(page)).toEqual(calls)
  await page.getByRole('link',{name:'ProxyGo'}).click()
  await expect(page.locator('#name')).toHaveValue('draft')
  expect((await commands(page)).filter(c=>c==='host_open_plugin')).toHaveLength(1)
  await page.setViewportSize({width:1024,height:640})
  await page.screenshot({path:testInfo.outputPath('small.png')})
})
test('widgets are opt-in and share a read-only summary',async ({page})=>{
  await page.getByRole('link',{name:'ProxyGo'}).click()
  await expect(page.locator('#welcome')).toBeVisible()
  await page.getByRole('link',{name:'首页'}).click()
  await page.getByText('添加小组件',{exact:true}).first().click()
  await page.getByRole('button',{name:'添加',exact:true}).first().click()
  await page.getByRole('button',{name:'添加',exact:true}).first().click()
  await page.getByRole('button',{name:'完成'}).click()
  await expect(page.getByText('2 / 4')).toBeVisible()
  await expect(page.getByText('↑ 2.0 KB/s')).toBeVisible()
  expect((await commands(page)).filter(c=>c==='proxygo_overview')).toHaveLength(1)
  await page.getByText('编辑布局').click()
  await page.getByTitle('切换宽度').first().click()
  await expect(page.locator('.wide')).toHaveCount(1)
  await page.getByTitle('移除').first().click()
  await page.reload()
  await expect(page.locator('.widget')).toHaveCount(1)
  await expect(page.getByText('打开 ProxyGo 后可查看状态')).toBeVisible()
})

test('disabling discards a cached workspace and re-enabling uses a fresh page',async ({page})=>{
  await page.getByRole('link',{name:'ProxyGo'}).click()
  await page.locator('#new-host').click()
  await page.locator('#name').fill('temporary')
  await page.getByRole('link',{name:'首页'}).click()
  await page.getByText('管理插件').click()
  const toggle = page.locator('dialog [data-id=proxygo]').getByRole('switch')
  await toggle.click()
  await page.getByText('确认停用').click()
  await expect(toggle).not.toBeChecked()
  await toggle.click()
  await page.keyboard.press('Escape')
  await page.getByRole('link',{name:'ProxyGo'}).click()
  await expect(page.locator('#welcome')).toBeVisible()
  expect((await commands(page)).filter(c=>c==='host_open_plugin')).toHaveLength(2)
})

test('unpin keeps the plugin accessible and restores on reload',async ({page})=>{
  await page.getByRole('button',{name:'取消固定 ProxyGo'}).click()
  await page.reload()
  await expect(page.getByRole('button',{name:'固定 ProxyGo'})).toBeVisible()
  await expect(page.getByRole('link',{name:'ProxyGo'})).toHaveCount(0)
  await page.getByRole('button',{name:'打开 ProxyGo'}).click()
  await expect(page.locator('#welcome')).toBeVisible()
})

test('navigation rail shows names on hover and keyboard focus without opening tools',async({page},info)=>{
  await page.setViewportSize({width:1024,height:640})
  const rail=page.getByRole('navigation',{name:'主导航'})
  const tip=page.getByRole('tooltip')
  for(const name of ['Toolbox','首页','ProxyGo','Frameport','Codex 账号管家','本机体检','缓存清理','设置']){
    const icon=rail.locator('[aria-label="'+name+'"]')
    await icon.hover()
    await expect(tip).toHaveText(name)
    const box=(await tip.boundingBox())!
    const item=(await icon.boundingBox())!
    expect(box.x).toBeGreaterThan(item.x+item.width)
    expect(Math.abs(box.y+box.height/2-item.y-item.height/2)).toBeLessThan(1)
    if(name==='Codex 账号管家')await page.screenshot({path:info.outputPath('rail.png')})
  }
  await page.mouse.move(300,40)
  await expect(tip).toHaveCount(0)
  await page.keyboard.press('Tab')
  await expect(tip).toHaveText('首页')
  await page.keyboard.press('Escape')
  await expect(tip).toHaveCount(0)
  await page.emulateMedia({colorScheme:'dark'})
  await page.keyboard.press('Tab')
  await expect(tip).toHaveText('ProxyGo')
  await page.screenshot({path:info.outputPath('rail-dark.png')})
  expect(await commands(page)).toEqual(['host_list_plugins'])
  await page.keyboard.press('Enter')
  await expect(page.locator('.proxygo-workspace')).toBeVisible()
  await expect(tip).toHaveCount(0)
})
