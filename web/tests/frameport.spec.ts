import {expect, test, type Page} from '@playwright/test'
import {execFileSync} from 'node:child_process'

async function fixture(page:Page, legacy=false) {
  page.on('pageerror',error=>{throw error})
  const bridge=process.env.FRAMEPORT_TEST_BRIDGE
  const input=[{op:'demo'},...Array.from({length:8},(_,i)=>({op:'thumb',id:'demo-'+(i+1)}))]
  const images=bridge ? execFileSync(bridge,[],{input:input.map(v=>JSON.stringify(v)).join('\n')+'\n',encoding:'utf8',maxBuffer:4e6})
    .trim().split('\n').slice(1).map(line=>'data:image/jpeg;base64,'+JSON.parse(line).data) : []
  await page.addInitScript(({images,legacy})=>{
    const calls:any[]=[]
    const state:any={info:null,demo:false,auto:false,revision:0,job:null,error:'',browsing:false}
    const rows:any[]=Array.from({length:8},(_,i)=>({
      id:String(i),name:'DSC000'+i+'.JPG',size:2500000,taken:'2026-12-28 12:05:0'+i,group:i+1,
    }))
    rows.push({...rows[7],id:'raw',name:'DSC0007.ARW',size:23500000})
    Object.assign(window,{calls,__TAURI__:{event:{listen:async()=>()=>{}},core:{invoke:async(cmd:string,args:any)=>{
      if (cmd==='host_list_plugins') return [{id:'frameport',name:'Frameport',description:'索尼 α6700 无线照片同步、选片与导入',version:'0.2.0',platforms:['macos'],entry:'frameport',enabled:true,available:true}]
      if (cmd==='host_open_plugin' || cmd==='frameport_fullscreen') return
      if (cmd!=='frameport_action') throw Error(cmd)
      calls.push(args)
      const {op,data}=args
      switch (op) {
        case 'demo':
          state.info={model:'α6700 · 演示',firmware:'模拟数据',dual:true,canDelete:!legacy,legacy}
          state.auto=state.demo=true
          return state.info
        case 'sync': state.auto=data.enabled; return state.auto
        case 'status': return structuredClone(state)
        case 'library': return []
        case 'list': state.browsing=legacy; return legacy?{items:rows.slice(0,4),remaining:5,total:9}:rows.slice()
        case 'more': return {items:rows.slice(4),remaining:0,total:9}
        case 'resume':
          if((window as any).failResume)throw Error('模拟恢复失败')
          state.browsing=false; return
        case 'thumb': return images[Number(data.id)] || 'data:image/svg+xml,'+encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="960" height="640"><rect width="960" height="640" fill="#286e77"/></svg>')
        case 'prefetch': return
        case 'enqueue': state.job={completed:0,total:data.ids.length,phase:'running',send:data.send,current:'DSC0007.JPG'}; return
        case 'pause': state.job.phase='paused'; return
        case 'continue': state.job.phase='running'; return
        case 'cancel': state.job.phase='cancelled'; return
        case 'delete': for (const id of data.ids) rows.splice(rows.findIndex(f=>f.id===id),1); return
        case 'legacyReviews': return {'frameport.review.local':{'a':{star:1},'b':{flag:'pick'}}}
        case 'cacheSize': return 46000
        case 'clearCache': return 0
        default: throw Error(op)
      }
    }}}})
  },{images,legacy})
  await page.goto('/')
  await page.getByRole('link',{name:'Frameport'}).click()
  await expect(page.locator('.fp-hero img')).toBeVisible()
}
const calls=(page:Page)=>page.evaluate(()=>(window as any).calls)
const click=(page:Page,name:string)=>page.getByRole('button',{name,exact:true}).click()
test('preview, ratings, selection, queue and widget',async({page},testInfo)=>{
  await fixture(page)
  await page.screenshot({path:testInfo.outputPath('connect.png')})
  await click(page,'体验演示相机')
  await expect(page.locator('.fp-art img')).toHaveCount(8)
  await expect(page.getByText('RAW + JPEG')).toBeVisible()
  await page.locator('.fp-photo').first().click()
  await page.locator('.fp-photo').nth(2).click({modifiers:['Shift']})
  await page.getByLabel('传输格式').selectOption('RAW')
  await expect(page.getByText(/已选 3 张/)).toContainText('1 个文件')
  await page.screenshot({path:testInfo.outputPath('frameport.png')})
  await page.locator('.fp-open').first().click()
  await expect(page.getByText('960 × 640')).toBeVisible()
  await page.keyboard.press('p')
  await page.keyboard.press('4')
  await expect(page.locator('.fp-stars [aria-pressed=true]')).toHaveCount(4)
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('.fp-preview strong')).toHaveText('DSC0006.JPG')
  await page.keyboard.press('Escape')
  await click(page,'下载')
  await expect(page.getByText('正在传输')).toBeVisible()
  expect((await calls(page)).find((x:any)=>x.op==='enqueue').data).toEqual({ids:['raw'],send:false,local:false})
  await click(page,'暂停')
  await page.getByRole('link',{name:'首页'}).click()
  const n=(await calls(page)).length
  await page.waitForTimeout(1000)
  expect(await calls(page)).toHaveLength(n)
  await click(page,'添加小组件')
  await click(page,'添加')
  await click(page,'完成')
  await expect(page.locator('.widget')).toContainText('已暂停')
  await page.getByRole('link',{name:'Frameport'}).click()
  await click(page,'继续')
  await click(page,'取消任务')
  await click(page,'相机照片')
  await click(page,'喜欢')
  await expect(page.locator('.fp-photo')).toHaveCount(1)
  expect((await calls(page)).some((x:any)=>x.op==='profile')).toBeFalsy()
})
test('paired delete confirmation includes both parts, narrow and dark',async({page},testInfo)=>{
  await page.emulateMedia({colorScheme:'dark'})
  await page.setViewportSize({width:1024,height:640})
  await fixture(page)
  await click(page,'体验演示相机')
  await page.getByLabel('传输格式').selectOption('RAW')
  await page.locator('.fp-photo').first().click()
  await expect(page.locator('.fp-art img')).toHaveCount(8)
  await page.screenshot({path:testInfo.outputPath('frameport-dark.png')})
  expect(await page.locator('.fp-gallery').evaluate(el=>el.scrollWidth<=el.clientWidth)).toBeTruthy()
  await page.getByTitle('删除相机照片').click()
  await expect(page.locator('dialog[open] li')).toHaveCount(2)
  await click(page,'取消')
  expect((await calls(page)).some((x:any)=>x.op==='delete')).toBeFalsy()
  await page.getByTitle('删除相机照片').click()
  await click(page,'确认永久删除')
  await expect(page.locator('.fp-photo')).toHaveCount(7)
  expect((await calls(page)).find((x:any)=>x.op==='delete').data).toEqual({ids:['7','raw'],confirmed:true})
})
test('legacy body resumes shooting and does not select subsequent pages',async({page})=>{
  await fixture(page,true)
  await click(page,'体验演示相机')
  await expect(page.getByRole('heading',{name:/本地图库/})).toBeVisible()
  await click(page,'相机照片')
  await click(page,'全选已加载')
  await page.getByText('继续读取',{exact:false}).click()
  await expect(page.getByText(/已选 4 张/)).toBeVisible()
  await expect(page.getByTitle('机身不支持无线删除')).toBeDisabled()
  await click(page,'返回拍摄')
  await expect(page.getByRole('switch',{name:'自动同步'})).toBeEnabled()
  expect((await calls(page)).some((x:any)=>x.op==='resume')).toBeTruthy()
})

test('legacy import keeps local ratings and never requests credentials',async({page})=>{
  await fixture(page)
  await page.evaluate(()=>localStorage.setItem('frameport.review.local',JSON.stringify({a:{star:5}})))
  await click(page,'偏好设置')
  await click(page,'导入标记')
  await expect(page.getByText('已导入 1 条选片标记。')).toBeVisible()
  await click(page,'导入标记')
  await expect(page.getByText('没有找到可新增的独立版选片标记。')).toBeVisible()
  expect(await page.evaluate(()=>JSON.parse(localStorage.getItem('frameport.review.local')!))).toEqual({a:{star:5},b:{flag:'pick'}})
  expect((await calls(page)).some((x:any)=>x.op==='profile')).toBeFalsy()
})
test('leaving legacy card mode releases the shutter before returning',async({page})=>{
  await fixture(page,true)
  await click(page,'体验演示相机')
  await click(page,'相机照片')
  await expect(page.getByText('返回拍摄')).toBeVisible()
  await page.getByRole('link',{name:'首页'}).click()
  await expect.poll(async()=>(await calls(page)).filter((x:any)=>x.op==='resume').length).toBe(1)
  await page.getByRole('link',{name:'Frameport'}).click()
  await expect(page.getByRole('heading',{name:/本地图库/})).toBeVisible()
})

test('idle camera polling slows down and reactivation refreshes immediately',async({page})=>{
  await fixture(page)
  const reads=async()=> (await calls(page)).filter((v:any)=>v.op==='status').length
  await expect.poll(reads).toBe(1)
  await page.waitForTimeout(1700)
  expect(await reads()).toBe(1)
  await page.getByRole('link',{name:'首页'}).click()
  await expect(page.locator('.home')).toBeVisible()
  await page.getByRole('link',{name:'Frameport'}).click()
  await expect.poll(reads).toBe(2)
})

test('refresh preserves a paired RAW and JPEG selection alongside single photos',async({page})=>{
  await fixture(page)
  await click(page,'体验演示相机')
  await page.locator('.fp-photo').first().click()
  await page.locator('.fp-photo').nth(1).click()
  await click(page,'刷新')
  await expect.poll(async()=>(await calls(page)).filter((x:any)=>x.op==='list').length).toBe(2)
  await expect(page.getByText(/已选 2 张/)).toContainText('3 个文件')
  await page.getByLabel('传输格式').selectOption('RAW')
  await click(page,'下载')
  await expect.poll(async()=>(await calls(page)).find((x:any)=>x.op==='enqueue')?.data.ids).toEqual(['raw'])
})

test('a failed rating write cannot keep the legacy shutter locked on hide',async({page})=>{
  await fixture(page,true)
  await click(page,'体验演示相机')
  await click(page,'相机照片')
  await expect(page.getByText('返回拍摄')).toBeVisible()
  await page.evaluate(()=>{
    const old=Storage.prototype.setItem
    Storage.prototype.setItem=function(key,value){
      if(key.startsWith('frameport.review.'))throw Error('quota')
      old.call(this,key,value)
    }
  })
  await page.keyboard.press('p')
  await expect(page.getByText(/选片标记保存失败/)).toBeVisible()
  await page.getByRole('link',{name:'首页'}).click()
  await expect.poll(async()=>(await calls(page)).filter((x:any)=>x.op==='resume').length).toBe(1)
  await page.getByRole('link',{name:'Frameport'}).click()
  await expect(page.getByRole('heading',{name:/本地图库/})).toBeVisible()
})

test('failed legacy resume waits for an explicit retry instead of looping',async({page})=>{
  await fixture(page,true)
  await click(page,'体验演示相机')
  await click(page,'相机照片')
  await expect(page.getByText('返回拍摄')).toBeVisible()
  await page.evaluate(()=>{(window as any).failResume=true})
  await page.getByRole('link',{name:'首页'}).click()
  const attempts=async()=>(await calls(page)).filter((x:any)=>x.op==='resume').length
  await expect.poll(attempts).toBe(1)
  await page.getByRole('link',{name:'Frameport'}).click()
  await expect(page.getByText(/模拟恢复失败/)).toBeVisible()
  expect(await attempts()).toBe(1)
  await page.evaluate(()=>{(window as any).failResume=false})
  await click(page,'返回拍摄')
  await expect(page.getByRole('heading',{name:/本地图库/})).toBeVisible()
  expect(await attempts()).toBe(2)
})
