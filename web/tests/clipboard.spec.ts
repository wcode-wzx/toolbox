import {test,expect,type Page} from '@playwright/test'
import {readFileSync} from 'node:fs'
import {execFileSync} from 'node:child_process'

test.beforeAll(()=>{
  execFileSync('node_modules/.bin/vite',['build','-c','vite.optional.ts'])
})

type Options={legacy?:boolean,slow?:boolean,fail?:boolean,long?:boolean,pages?:boolean,example?:boolean}
async function load(page:Page,view:'panel'|'workspace'|'widget',opts:Options={}){
  const js=readFileSync('../target/clipboard-ui/main.js','utf8')
  const css=readFileSync('../target/clipboard-ui/style.css','utf8')
  page.on('pageerror',e=>{throw e})
  await page.setViewportSize(view==='panel'?{width:540,height:opts.legacy?430:448}:{width:954,height:640})
  await page.setContent('<style>body{margin:0}iframe{border:0;width:100%;height:100%}</style>')
  await page.evaluate(({js,css,view,opts})=>{
    const frame=document.createElement('iframe')
    frame.sandbox.add('allow-scripts')
    const calls:any[]=[]
    const data=opts.example?[
      '周六拍摄计划\n15:30　湖边集合，确认机位\n16:00　逆光人像，先拍半身\n17:40　日落前补一组剪影\n\n记得带反光板和备用电池。',
      'https://github.com/wcode-wzx/toolbox','git status --short','#4169EF','成片导出为长边 3200px，保留原图。','https://www.figma.com/community'
    ]:['Alpha test','https://example.org','<b>plain text</b>']
    if(opts.pages)for(let n=4;n<46;n++)data.push('记录 '+n)
    const clips=data.map((preview,i)=>({preview,id:i+1,stamp:Math.floor(Date.now()/1000)-[0,120,300,720,1560,3600][i%6],
      starred:opts.example?(i===0||i===3):i===2,link:preview.startsWith('https://')}))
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
        if(a.op==='list'){
          const filtered=clips.filter(c=>c.preview.includes(a.q)&&(a.filter==='all'||a.filter==='starred'&&c.starred||a.filter==='links'&&c.link||a.filter==='text'&&!c.link))
          result={items:filtered.slice(a.offset,a.offset+40),more:filtered.length>a.offset+40}
        }
        if(a.op==='settings')result={days:7,limit:1000,excluded:[],shortcut:'shift-v'}
        if(a.op==='record')recording=a.enabled
        if(a.op==='pause')recording=false
        if(a.op==='preview'){
          const text=opts.long?'文'.repeat(1024*300):match!.preview
          result=a.compact?{text:text.slice(0,16384),truncated:text.length>16384}:text
        }
        if(a.op==='star')match!.starred=!match!.starred
        if(opts.fail && ['copy','panelAppearance'].includes(a.op)){
          port1.postMessage({seq,error:'操作失败'})
          return
        }
        if(opts.slow && (a.op==='preview'&&a.id===1 || a.op==='list'&&a.q==='Alpha')){
          setTimeout(()=>port1.postMessage({seq,result}),350)
          return
        }
        port1.postMessage({seq,result})
      }
      const appearance=view==='panel'&&!opts.legacy?{transparency:16,position:'center'}:undefined
      frame.contentWindow!.postMessage({view,theme:opts.example?'light':'dark',appearance},'*',[port2])
    })
    frame.srcdoc='<style>'+css+'</style><div id="app"></div><script>'+js+'</script>'
    document.body.appendChild(frame)
  },{js,css,view,opts})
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
  await expect(f.getByLabel('搜索剪贴板历史')).toBeFocused()
  await expect(f.locator('aside')).toHaveCount(0)
  expect(await page.evaluate(()=>(window as any).calls.map((x:any)=>x.op))).toEqual(['list'])
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Space')
  await expect(f.locator('pre')).toHaveText('https://example.org')
  await page.keyboard.press('Escape')
  await expect(f.locator('aside')).toHaveCount(0)
  await expect(f.locator('.current')).toContainText('example.org')
  await page.keyboard.press('Enter')
  await expect.poll(()=>page.evaluate(()=>(window as any).calls.slice(-2))).toEqual([{op:'copy',id:2},{op:'close'}])
  expect(await page.evaluate(()=>(window as any).calls.filter((x:any)=>x.op==='panelLayout'))).toEqual(
    [{op:'panelLayout',expanded:true},{op:'panelLayout',expanded:false}])
})

const actions=(page:Page,op:string)=>page.evaluate(op=>(window as any).calls.filter((x:any)=>x.op===op),op)

test('快捷面板外观仅在滑块提交时保存，保持文字实色和选中状态',async({page})=>{
  const f=await load(page,'panel')
  await f.getByRole('button',{name:'外观设置'}).click()
  const slider=f.getByRole('slider')
  await expect(slider).toHaveValue('16')
  await slider.evaluate((input:HTMLInputElement)=>{
    input.value='38'
    input.dispatchEvent(new Event('input',{bubbles:true}))
  })
  await expect(f.locator('output')).toHaveText('38%')
  await expect(f.locator('.quick')).toHaveCSS('background-color','rgba(20, 25, 36, 0.62)')
  await expect(f.locator('.current')).toHaveCSS('opacity','1')
  expect(await actions(page,'panelAppearance')).toHaveLength(0)
  await slider.dispatchEvent('change')
  await expect.poll(()=>actions(page,'panelAppearance')).toHaveLength(1)
  await f.getByLabel('打开位置').selectOption('remember')
  await expect.poll(()=>actions(page,'panelAppearance')).toContainEqual({op:'panelAppearance',appearance:{position:'remember',transparency:38}})
  await f.getByRole('button',{name:'恢复默认'}).click()
  await expect(slider).toHaveValue('16')
  await page.keyboard.press('Escape')
  await expect(f.getByRole('dialog')).toHaveCount(0)
  await expect(f.getByLabel('搜索剪贴板历史')).toBeFocused()
  expect(await actions(page,'list')).toHaveLength(1)
  expect(await actions(page,'close')).toHaveLength(0)
})

test('搜索输入空格、组合输入、逐层 Esc 和收藏筛选互不干扰',async({page})=>{
  const f=await load(page,'panel')
  const field=f.getByLabel('搜索剪贴板历史')
  await field.fill('Alpha')
  await page.keyboard.press('Space')
  await page.keyboard.type('test')
  await expect(field).toHaveValue('Alpha test')
  await expect(f.locator('.clip')).toHaveCount(1)
  await field.dispatchEvent('keydown',{key:'Enter',isComposing:true})
  await page.keyboard.press('Shift+Enter')
  await expect(f.locator('pre')).toHaveText('Alpha test')
  expect(await actions(page,'copy')).toHaveLength(0)
  await page.keyboard.press('Escape')
  await expect(field).toHaveValue('Alpha test')
  await page.keyboard.press('Escape')
  await expect(field).toHaveValue('')
  await f.getByRole('button',{name:'收藏'}).click()
  await expect(f.locator('.current')).toContainText('<b>plain text</b>')
  await page.keyboard.press('Space')
  await expect(f.locator('pre')).toHaveText('<b>plain text</b>')
  expect(await f.locator('pre b').count()).toBe(0)
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await expect.poll(()=>actions(page,'close')).toHaveLength(1)
})

test('过期的预览和搜索响应不会覆盖新记录或触发旧内容复制',async({page})=>{
  const f=await load(page,'panel',{slow:true})
  const field=f.getByLabel('搜索剪贴板历史')
  await expect(f.locator('.clip')).toHaveCount(3)
  await field.press('Space')
  await expect.poll(()=>actions(page,'preview')).toHaveLength(1)
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('ArrowDown')
  await expect(f.locator('pre')).toHaveText('<b>plain text</b>')
  expect(await actions(page,'preview')).toEqual([{op:'preview',id:1,compact:true},{op:'preview',id:3,compact:true}])
  await field.fill('Alpha')
  await expect.poll(()=>actions(page,'list')).toHaveLength(2)
  await field.fill('example')
  await page.keyboard.press('Enter')
  await expect(f.locator('pre')).toHaveText('https://example.org')
  expect(await actions(page,'copy')).toHaveLength(0)
  expect(await actions(page,'stats')).toHaveLength(0)
})

test('保存失败回退外观，复制失败保留窗口',async({page})=>{
  const f=await load(page,'panel',{fail:true})
  await f.getByRole('button',{name:'外观设置'}).click()
  await f.getByLabel('打开位置').selectOption('cursor')
  await expect(f.getByRole('alert')).toHaveText('操作失败')
  await expect(f.getByLabel('打开位置')).toHaveValue('center')
  await page.keyboard.press('Escape')
  await f.locator('.clip').nth(1).dblclick()
  await expect.poll(()=>actions(page,'copy')).toEqual([{op:'copy',id:2}])
  await expect(f.getByRole('alert')).toHaveText('操作失败')
  expect(await actions(page,'close')).toHaveLength(0)
})

test('大段内容限制渲染长度，翻页后快捷键使用当前页的记录 ID',async({page})=>{
  const f=await load(page,'panel',{pages:true,long:true})
  await expect(f.locator('.clip')).toHaveCount(40)
  await f.getByLabel('搜索剪贴板历史').press('PageDown')
  await expect(f.locator('.current')).toContainText('记录 41')
  await page.keyboard.press('Space')
  await expect(f.locator('aside small')).toContainText('保留全文')
  expect((await f.locator('pre').textContent())?.length).toBeLessThanOrEqual(16384)
  await f.getByRole('button',{name:'查看全文'}).click()
  await expect(f.locator('aside small')).toHaveText('307200 字符')
  await page.keyboard.press('Meta+2')
  await expect.poll(()=>actions(page,'copy')).toEqual([{op:'copy',id:42}])
})

test('旧版主程序可在原始宽度内预览，不发送新版窗口指令',async({page})=>{
  const f=await load(page,'panel',{legacy:true})
  await f.getByRole('button',{name:'外观设置'}).click()
  await expect(f.getByRole('dialog')).toContainText('更新 Toolbox')
  await page.keyboard.press('Escape')
  await page.keyboard.press('Space')
  await expect(f.locator('pre')).toHaveText('Alpha test')
  expect(await actions(page,'panelLayout')).toHaveLength(0)
})

test('紧凑模式展示六行，双栏保持列表和操作区可见',async({page},info)=>{
  const f=await load(page,'panel',{example:true})
  await expect(f.locator('.clip')).toHaveCount(6)
  const checkLayout=async(name:string)=>{
    await expect(f.locator('.clip').last()).toBeInViewport({ratio:1})
    await expect(f.getByRole('button',{name:'复制'})).toBeInViewport({ratio:1})
    expect(await f.locator('.quick').evaluate(el=>el.scrollWidth<=el.clientWidth && el.scrollHeight<=el.clientHeight)).toBe(true)
    await page.screenshot({path:info.outputPath(name+'.png')})
  }
  await checkLayout('compact')
  await page.keyboard.press('Space')
  await page.setViewportSize({width:760,height:448})
  await expect(f.locator('pre')).toContainText('备用电池')
  await checkLayout('preview')
  await f.getByRole('button',{name:'外观设置'}).click()
  await expect(f.getByRole('slider')).toBeVisible()
  await page.screenshot({path:info.outputPath('appearance.png')})
})
test('小组件不请求历史、搜索或设置',async({page})=>{
  const f=await load(page,'widget')
  await f.getByRole('button',{name:'暂停'}).click()
  await expect(f.getByText(/未记录/)).toBeVisible()
  expect(await page.evaluate(()=>(window as any).calls.map((x:any)=>x.op))).toEqual(['stats','pause','stats'])
})
