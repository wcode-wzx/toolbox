import {expect,test,type Page} from '@playwright/test'

const calls=(page:Page)=>page.evaluate(()=>(window as any).ops as string[])
const button=(page:Page,name:string)=>page.getByRole('button',{name,exact:true})
async function start(page:Page,delay=false){
  page.on('pageerror',error=>{throw error})
  await page.addInitScript(delay=>{
    const ops:string[]=[]
    const now=Math.floor(Date.now()/1000)
    const cards=['al***x@example.com','ri***y@example.org','mo***n@example.net','je***e@example.com'].map((title,i)=>({
      title,id:String(i+1).repeat(64),kind:['当前','可切换','历史','待授权'][i],pinned:false,alias:'',group:'',tags:'',
      workspace:['Studio','个人账号','Design',''][i],plan:['team','plus','team','plus'][i],used:now-i*86400,added:now-i*86400,
      expires:i?now+(i===1?3:30)*86400:null,checked:now,limits:[{minutes:300,remaining:[74,53,19,91][i],resets:now+5400},
        {minutes:10080,remaining:[26,82,45,68][i],resets:now+99300}],cached:i!==0,saved:i<2,indexed:i<2,roots:[['/Projects/docs'],['/Projects/docs']]
    }))
    const state:any={revision:'1',demo:false,ready:true,queried:true,current:cards[0].id,owner:'Studio',canWrite:true,consistent:true,
      workspace:{id:'local',name:'默认工作区',codex_home:'/Example/Codex',sqlite_home:'/Example/Local'},vault:'/Example/Backups',entries:[],
      cards,hidden:[],roots:['/Projects/docs','/Projects/notes'],sources:[{id:'1',title:'个人账号',owner:'个人账号',count:3,
        rows:['website','api','docs','notes','archive'].map((path,i)=>({path:'/Projects/'+path,status:['Add','Add','Shared','Keep','Missing'][i]}))}],
      history:[],processes:[],errors:[],warnings:[],diagnostic:['JSON · Studio','SQLite · Studio'],
      originals:[{label:'a***x@***',status:'已匹配'}],client:{auto_start:true,offer_quit:true,path:null}}
    Object.assign(window,{ops,__TAURI__:{event:{listen:async()=>()=>{}},core:{invoke:async(cmd:string,args:any)=>{
      if(cmd==='host_list_plugins')return [{id:'codex',name:'Codex 账号管家',entry:'codex',platforms:['macos','linux'],version:'0.16.0',enabled:true,available:true}]
      if(cmd==='host_open_plugin')return
      if(cmd!=='codex_action')throw Error(cmd)
      const {op,data}=args
      ops.push(op)
      if(op==='overview')return {total:4,projects:2,available:1,weeklyRemaining:221,fiveHourRemaining:237}
      if(op==='scan' && delay)await new Promise(resolve=>Object.assign(window,{releaseScan:resolve}))
      if(op==='scan')return {...structuredClone(state),queried:false}
      if(data.revision!==state.revision)throw Error('过期请求')
      if(op==='emails')return {[cards[0].id]:'alex@example.com'}
      if(op==='originalField')return 'sensitive-test-field'
      if(op==='originalParse')return ['alex','sample','example','https://mail.example.org/']
      if(op==='edit') Object.assign(cards.find(c=>c.id===data.id)!,{alias:data.name,pinned:data.pinned,group:data.group,tags:data.tags})
      else if(op==='client')state.client=data.settings
      else if(op==='autoSave')state.autoSave=data.enabled
      else if(op==='restore'){
        if(data.selected.join()!=='/Projects/api')throw Error('选择错误')
        state.history=[{id:'1',phase:'Complete',kind:'目录恢复',paths:data.selected,undoable:true,created:'2026-12-28',owner:'Studio'}]
      }else if(op==='undo')state.history[0].undoable=false
      else if(op!=='refresh')throw Error('unexpected '+op)
      state.revision=String(Number(state.revision)+1)
      return structuredClone(state)
    }}}})
  },delay)
  await page.goto('/')
  await expect(page.getByRole('link',{name:'Codex 账号管家'})).toBeVisible()
  expect(await calls(page)).toHaveLength(0)
  await page.getByRole('link',{name:'Codex 账号管家'}).click()
  if(delay)return
  await expect(page.locator('.cx-account')).toHaveCount(4)
  await expect.poll(()=>calls(page)).toContain('refresh')
}
test('masked cards, edit, sorting, filters and widget isolation',async({page},info)=>{
  await start(page)
  await page.screenshot({path:info.outputPath('accounts.png')})
  await expect(page.getByText('alex@example.com')).toHaveCount(0)
  await page.getByTitle('显示邮箱').click()
  await expect(page.getByText('alex@example.com')).toBeVisible()
  await page.evaluate(()=>window.dispatchEvent(new Event('blur')))
  await expect(page.getByText('alex@example.com')).toHaveCount(0)
  await page.getByLabel('账号排序').selectOption('剩余额度')
  await expect(page.locator('.cx-account').first()).toContainText('19%')
  await button(page,'账号详情').first().click()
  await page.getByLabel('备注').fill('设计团队')
  await page.getByLabel('分组').fill('设计')
  await page.getByLabel('置顶这张卡片').check()
  await button(page,'保存修改').click()
  await page.getByLabel('搜索账号').fill('设计团队')
  await expect(page.locator('.cx-account')).toHaveCount(1)
  await page.getByRole('link',{name:'首页'}).click()
  await button(page,'添加小组件').click()
  await button(page,'添加').click()
  await button(page,'完成').click()
  await expect(page.locator('.widget')).toContainText('可切换')
  await expect(page.locator('.widget .metrics span')).toHaveText(['4账号','221%周额度','237%五小时额度'])
  expect((await calls(page)).slice(-1)).toEqual(['overview'])
  await page.getByRole('link',{name:'Codex 账号管家'}).click()
  await expect(page.locator('.cx-account')).toHaveCount(1)
})
test('widget shows uncapped totals, zero and missing quota independently',async({page},info)=>{
  await start(page)
  await page.setViewportSize({width:1024,height:640})
  await page.evaluate(()=>{
    const core=(window as any).__TAURI__.core, invoke=core.invoke
    const totals=[[300,629],[0,null],[null,null]]
    core.invoke=async(cmd:string,args:any)=>{
      const data=await invoke(cmd,args)
      if(args?.op!=='overview')return data
      const [weeklyRemaining,fiveHourRemaining]=totals.shift()!
      return {...data,total:7,weeklyRemaining,fiveHourRemaining}
    }
  })
  await page.getByRole('link',{name:'首页'}).click()
  await button(page,'添加小组件').click()
  await button(page,'添加').click()
  await button(page,'完成').click()
  const widget=page.locator('.widget')
  await expect(widget.locator('.metrics span')).toHaveText(['7账号','300%周额度','629%五小时额度'])
  await widget.screenshot({path:info.outputPath('quota.png')})
  for(const expected of [['7账号','0%周额度','—五小时额度'],['7账号','—周额度','—五小时额度']]){
    await page.getByRole('link',{name:'Codex 账号管家'}).click()
    await expect(page.locator('.cx-account')).toHaveCount(4)
    await page.getByRole('link',{name:'首页'}).click()
    await expect(widget.locator('.metrics span')).toHaveText(expected)
  }
  await expect(widget).toContainText('暂无有效额度')
})
test('private fields stay hidden until requested and clear on navigation',async({page})=>{
  await start(page)
  await button(page,'原始账号').click()
  await button(page,'查看 / 编辑').click()
  expect(await calls(page)).not.toContain('originalField')
  await button(page,'查看密码').click()
  await expect(page.getByText('sensitive-test-field')).toBeVisible()
  await page.evaluate(()=>window.dispatchEvent(new Event('blur')))
  await expect(page.getByText('sensitive-test-field')).toHaveCount(0)
  await button(page,'取消').click()
  await button(page,'新增原始账号').click()
  await page.locator('dialog input').first().fill('synthetic')
  await button(page,'解析到下方').click()
  await expect(page.getByText(/mail.example.org/)).toBeVisible()
  await page.keyboard.press('Escape')
  await button(page,'新增原始账号').click()
  await expect(page.locator('dialog input').nth(1)).toHaveValue('')
  expect(await page.evaluate(()=>JSON.stringify(localStorage))).not.toContain('sensitive-test-field')
})
test('narrow dark layout, scoped restore, undo and preferences',async({page},info)=>{
  await page.emulateMedia({colorScheme:'dark'})
  await page.setViewportSize({width:1024,height:640})
  await start(page)
  await page.screenshot({path:info.outputPath('accounts-dark.png')})
  expect(await page.locator('.cx-scroll').evaluate(el=>el.scrollWidth<=el.clientWidth)).toBeTruthy()
  await button(page,'工作区管理').click()
  await button(page,'快照与恢复').click()
  await expect(page.locator('.cx-path input:disabled')).toHaveCount(3)
  await page.locator('.cx-path input').nth(1).check()
  await page.screenshot({path:info.outputPath('restore.png')})
  await button(page,'备份并恢复 1 项').click()
  await button(page,'撤销本次恢复').click()
  await expect(button(page,'撤销本次恢复')).toHaveCount(0)
  await button(page,'偏好设置').click()
  await page.getByRole('switch',{name:'切换前提示退出'}).click()
  await button(page,'保存客户端设置').click()
  await expect.poll(()=>calls(page)).toContain('client')
  await page.getByRole('switch',{name:'刷新时自动保存当前登录'}).click()
  await expect(page.getByRole('switch',{name:'刷新时自动保存当前登录'})).toBeChecked()
})

test('a hidden first scan refreshes once when the account page returns',async({page})=>{
  await start(page,true)
  await page.waitForFunction(()=>!!(window as any).releaseScan)
  const home=page.getByRole('link',{name:'首页'})
  const accounts=page.getByRole('link',{name:'Codex 账号管家'})
  await home.click()
  await expect(page.locator('.home')).toBeVisible()
  await page.evaluate(()=>(window as any).releaseScan())
  expect(await calls(page)).toEqual(['scan'])
  await accounts.click()
  await expect(button(page,'一键切换')).toBeEnabled()
  await home.click()
  await accounts.click()
  await expect(button(page,'一键切换')).toBeEnabled()
  expect(await calls(page)).toEqual(['scan','refresh'])
})

test('client settings draft survives navigation and refresh until discarded or saved',async({page})=>{
  await start(page)
  await button(page,'偏好设置').click()
  const toggle=page.getByRole('switch',{name:'切换后启动客户端'})
  await toggle.click()
  await button(page,'工作区管理').click()
  await button(page,'偏好设置').click()
  await button(page,'刷新').click()
  await expect(toggle).not.toBeChecked()
  await button(page,'放弃修改').click()
  await expect(toggle).toBeChecked()
  await toggle.click()
  await button(page,'保存客户端设置').click()
  await expect(button(page,'放弃修改')).toHaveCount(0)
  await expect(toggle).not.toBeChecked()
})
