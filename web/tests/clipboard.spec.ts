import {test,expect,type Page} from '@playwright/test'
import {readFileSync} from 'node:fs'
import {execFileSync} from 'node:child_process'

test.beforeAll(()=>{
  execFileSync('node_modules/.bin/vite',['build','-c','vite.optional.ts'])
})

async function load(page:Page,view:'panel'|'workspace'|'widget'){
  const js=readFileSync('../target/clipboard-ui/main.js','utf8')
  const css=readFileSync('../target/clipboard-ui/style.css','utf8')
  page.on('pageerror',e=>{throw e})
  await page.setViewportSize(view==='panel'?{width:540,height:430}:{width:954,height:640})
  await page.setContent('<style>body{margin:0}iframe{border:0;width:100%;height:100%}</style>')
  await page.evaluate(({js,css,view})=>{
    const frame=document.createElement('iframe')
    frame.sandbox.add('allow-scripts')
    const calls:any[]=[]
    const clips=['Alpha test','https://example.org','<b>plain text</b>'].map((preview,i)=>({preview,id:i+1,stamp:1700000000,starred:i===2,link:i===1}))
    let recording=view==='widget'
    Object.assign(window,{calls})
    window.addEventListener('message',e=>{
      if(e.data!=='toolbox:ready')return
      const {port1,port2}=new MessageChannel()
      port1.onmessage=({data:{seq,action:a}})=>{
        calls.push(a)
        const match=clips.find(c=>c.id===a.id)
        let result:any
        if(a.op==='stats')result={count:clips.length,today:3,favorites:1,bytes:2500,recording}
        if(a.op==='list')result={items:clips.filter(c=>c.preview.includes(a.q)&&(a.filter==='all'||a.filter==='starred'&&c.starred||a.filter==='links'&&c.link)),more:false}
        if(a.op==='settings')result={days:7,limit:1000,excluded:[],shortcut:'shift-v'}
        if(a.op==='record')recording=a.enabled
        if(a.op==='pause')recording=false
        if(a.op==='preview')result=match!.preview
        if(a.op==='star')match!.starred=!match!.starred
        port1.postMessage({seq,result})
      }
      frame.contentWindow!.postMessage({view,theme:'dark'},'*',[port2])
    })
    frame.srcdoc='<style>'+css+'</style><div id="app"></div><script>'+js+'</script>'
    document.body.appendChild(frame)
  },{js,css,view})
  return page.frameLocator('iframe')
}

test('剪贴板需确认开启，可定时暂停、筛选、收藏和批量删除',async({page})=>{
  const f=await load(page,'workspace')
  const click=(name:string)=>f.getByRole('button',{name,exact:true}).click()
  await expect(f.locator('.clip')).toHaveCount(3)
  await expect(f.locator('html')).toHaveAttribute('data-theme','dark')
  await expect(f.getByText('<b>plain text</b>')).toBeVisible()
  await click('开启记录')
  await expect(f.getByRole('button',{name:'取消',exact:true})).toBeFocused()
  await click('取消')
  expect(await page.evaluate(()=>(window as any).calls.some((x:any)=>x.op==='record'))).toBe(false)
  await click('开启记录')
  await click('确认开启')
  await f.getByLabel('暂停时长').selectOption('30')
  await click('暂停记录')
  await expect(f.getByRole('button',{name:'开启记录'})).toBeVisible()
  await f.getByLabel('搜索剪贴板历史').fill('Alpha')
  await expect(f.locator('.clip')).toHaveCount(1)
  await click('收藏')
  await f.getByLabel('搜索剪贴板历史').fill('')
  await f.getByText('我的收藏').click()
  await expect(f.locator('.clip')).toHaveCount(2)
  await f.getByRole('checkbox').first().check()
  await click('删除所选 (1)')
  await click('确认删除')
  await click('偏好设置')
  await f.getByLabel('全局快捷键').selectOption('off')
  await f.locator('textarea').fill('com.apple.Terminal')
  await click('保存偏好')
  await click('保存')
  await expect(f.getByText('偏好已保存')).toBeVisible()
  const calls=await page.evaluate(()=>(window as any).calls)
  expect(calls).toContainEqual({op:'delete',ids:[1]})
  expect(calls).toContainEqual({op:'record',enabled:false,minutes:30})
  expect(calls).toContainEqual({op:'configure',days:7,limit:1000,excluded:['com.apple.Terminal']})
})
test('悬浮面板支持方向键、预览、复制并关闭',async({page})=>{
  const f=await load(page,'panel')
  await expect(f.locator('.clip')).toHaveCount(3)
  await f.getByLabel('搜索剪贴板历史').focus()
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Space')
  await expect(f.locator('pre')).toHaveText('https://example.org')
  await page.keyboard.press('Escape')
  await expect(f.getByRole('dialog')).not.toBeVisible()
  await page.keyboard.press('Enter')
  await expect.poll(()=>page.evaluate(()=>(window as any).calls.slice(-2))).toEqual([{op:'copy',id:2},{op:'close'}])
})
test('小组件不请求历史、搜索或设置',async({page})=>{
  const f=await load(page,'widget')
  await f.getByRole('button',{name:'暂停'}).click()
  await expect(f.getByText(/未记录/)).toBeVisible()
  expect(await page.evaluate(()=>(window as any).calls.map((x:any)=>x.op))).toEqual(['stats','pause','stats'])
})
