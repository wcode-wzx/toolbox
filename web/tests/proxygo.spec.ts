import {expect,test,type Page} from '@playwright/test'

test.beforeEach(async({page})=>{
  page.on('pageerror',e=>{throw e})
  await page.addInitScript(()=>{
    const hosts=['开发服务器','测试环境','构建节点','归档服务器'].map((name,i)=>({
      host:{id:'host-'+i,name,host:'node'+i+'.example.test',port:22,username:'dev',remote_port:18080+i,
        auto_connect:false,auto_reconnect:true,applied_changes:[],docker_registry_mirrors:[],
        proxy_tests:[{id:'docs',icon:'D',name:'文档站',url:'https://docs.example.test'}],
        local_proxy:{kind:'http',host:'127.0.0.1',port:7890}},
      status:['connected','neverconnected','reconnecting','stopped'][i],connected_at:1700100100,
      traffic:i?null:{streams:[12,13],up:5000,down:65000,up_rate:1000,down_rate:3000,samples:[{up:20,down:40},{up:60,down:20},{up:40,down:80}]}
    }))
    const calls:{cmd:string,args:any}[]=[]
    const candidates=[{name:'官方源',url:'https://a.example.test'},{name:'区域镜像',url:'https://b.example.test'}]
    const data={repo:'ubuntu',issues:[],layers:[['配置','默认']],scope:'系统',current:candidates[0].url,history:[],candidates}
    const report={info:{system:'Ubuntu',arch:'amd64',suite:'jammy'},apt:data,pip:{...data,repo:'pypi'}}
    const plan={token:'test-preview',changes:['修改测试配置文件'],url:candidates[1].url}
    const history=[{time:1700100100,exit:{ip:'198.51.100.42',country:'US'},resolver:'203.0.113.10',mode:'rule',selection:'private-node',
      hijack:['udp'],tun:true,port:7890,sites:[{name:'GitHub',route:'test-route',status:200,ms:152}]}]
    Object.defineProperty(navigator,'clipboard',{value:{writeText:(text:string)=>Object.assign(window,{copied:text})}})
    Object.assign(window,{calls,hosts,__TAURI__:{
      event:{listen:async()=>()=>{}},
      core:{invoke:async(cmd:string,args:any)=>{
        calls.push({cmd,args:args&&JSON.parse(JSON.stringify(args))})
        switch(cmd){
          case 'host_list_plugins': return [{id:'proxygo',name:'ProxyGo',available:true,enabled:true,started:false,entry:'proxygo',platforms:['macos']}]
          case 'host_open_plugin':return
          case 'proxygo_list_hosts':return JSON.parse(JSON.stringify(hosts))
          case 'proxygo_check_remote_port':return {state:'busy',suggestion:19001,port:18080,verified:true}
          case 'proxygo_save_host':{
            const existing=hosts.find(i=>i.host.id===args.host.id)
            if(existing)existing.host=args.host
            else hosts.push({...hosts[1],host:args.host})
            return
          }
          case 'proxygo_close_stream':case 'proxygo_stop_tunnel':return
          case 'proxygo_test_proxy_target':return {ms:123}
          case 'proxygo_docker_config':return {compose:'services: {}',daemon:'{}'}
          case 'proxygo_detect_proxies':return []
          case 'proxygo_scan_ssh_config':return {path:args.path,hosts:hosts.map((entry,i)=>({...entry.host,alias:entry.host.name,hostname:entry.host.host,importable:i!==3,existing_id:i===2?'host-2':null}))}
          case 'proxygo_import_ssh_hosts':return {imported:args.items.length,skipped:0}
          case 'proxygo_local_health':return {minutes:0,history,running:false}
          case 'proxygo_cache_scan':return {targets:[{id:'a',name:'构建缓存',available:true,cleanable:true,size_bytes:2000},{id:'b',name:'不可清理',available:true,cleanable:false,size_bytes:500}]}
          case 'proxygo_cache_clean':return {items:[{name:'构建缓存',success:false,detail:'模拟失败'}],total_bytes:0}
          case 'proxygo_mirror_operation':
            switch(args.request.action){
              case 'scan':return (window as any).pending?{...report,apt:{...data,pending:true,managed:true,recovery:{kind:'pending'}}}:report
              case 'test':return {results:candidates.map((c,i)=>({...c,ms:80-i*20,kbps:520}))}
              case 'preview':return plan
              case 'apply':return {message:'模拟写入完成'}
              case 'preflight':return {info:report.info,plans:[{...plan,tool:'apt',status:'ready'},{tool:'pip',status:'blocked',message:'测试跳过'}]}
              case 'health':return {...report,health:{tunnel:true,proxy:'http://127.0.0.1:18080',rows:[{name:'APT',key:'apt',tool:'apt',choice:'direct',direct:{ms:25,url:candidates[0].url},mirrors:[]}]}}
            }
        }
        throw Error('unexpected '+cmd)
      }}
    }})
  })
  await page.goto('/')
  await page.getByRole('link',{name:'ProxyGo'}).click()
  await expect(page.locator('.host-item')).toHaveCount(4)
})
const click=(page:Page,name:string)=>page.getByRole('button',{name,exact:true}).click()
const argsFor=(page:Page,name:string)=>page.evaluate(name=>(window as any).calls.filter((v:any)=>v.cmd==='proxygo_'+name).map((v:any)=>v.args),name)
const writes=async(page:Page)=>(await argsFor(page,'mirror_operation')).filter((a:any)=>a.request.action==='apply')
async function fits(page:Page){
  expect(await page.locator('.pg-scroll').evaluate(e=>e.scrollWidth-e.clientWidth)).toBeLessThanOrEqual(1)
}
test('hosts, connection controls, quick tests and Docker draft isolation',async({page},info)=>{
  await page.screenshot({path:info.outputPath('hosts.png')})
  await page.getByPlaceholder('搜索主机、用户或端口').fill('node0')
  await expect(page.locator('.host-item')).toHaveCount(1)
  await click(page,'管理')
  await click(page,'全部测试')
  await expect(page.getByText('123 ms')).toBeVisible()
  await click(page,'Docker 配置')
  await page.getByPlaceholder('https://registry.example.com').fill('https://mirror.example.test')
  await page.getByLabel('当前主机').selectOption('host-2')
  await click(page,'取消')
  await expect(page.getByLabel('当前主机')).toHaveValue('host-0')
  await click(page,'保存并生成配置')
  await expect(page.getByLabel('compose')).toHaveValue('services: {}')
  expect((await argsFor(page,'save_host'))[0].host.docker_registry_mirrors).toEqual(['https://mirror.example.test'])
  await page.getByRole('button',{name:/连接监控/}).click()
  await page.getByTitle('关闭 TCP 连接 12').click()
  expect(await argsFor(page,'close_stream')).toEqual([{id:'host-0',stream:12}])
  await click(page,'停止全部')
  await click(page,'取消')
  expect(await argsFor(page,'stop_tunnel')).toEqual([])
})
test('import skips reserved ports and requires explicit overwrite',async({page})=>{
  await click(page,'导入 SSH Config')
  await click(page,'扫描主机')
  const rows=page.locator('.pg-import')
  await expect(rows).toHaveCount(4)
  await expect(rows.nth(2).getByRole('checkbox')).not.toBeChecked()
  await expect(rows.nth(3).getByRole('checkbox')).toBeDisabled()
  await rows.first().getByLabel('远程端口').fill('18085')
  await click(page,'确认导入')
  const [{items}]=await argsFor(page,'import_ssh_hosts')
  expect(items.map((v:any)=>v.remote_port)).toEqual([18085,18084])
  expect(items.every((v:any)=>!v.overwrite)).toBeTruthy()
})
test('source selection, test recommendation and preview are separated from writes',async({page},info)=>{
  await page.setViewportSize({width:1024,height:640})
  await click(page,'镜像源管理')
  await click(page,'扫描配置')
  await click(page,'全部测速')
  await click(page,'选用推荐')
  await fits(page)
  await page.screenshot({path:info.outputPath('sources.png')})
  await click(page,'预览应用')
  await expect(page.getByText('修改测试配置文件')).toBeVisible()
  await click(page,'取消')
  expect(await writes(page)).toEqual([])
  await click(page,'预览应用')
  await click(page,'应用勾选项')
  await expect(page.getByText(/模拟写入完成/)).toBeVisible()
  expect(await writes(page)).toMatchObject([{id:'host-0',request:{token:'test-preview',url:'https://b.example.test',mode:'set'}}])
  await click(page,'网络体检')
  await click(page,'开始体检')
  await expect(page.getByText('25 ms')).toBeVisible()
  await page.evaluate(()=>{(window as any).hosts[0].status='stopped'})
  await expect(page.getByText('已过期')).toBeVisible()
  await page.getByLabel('当前主机').selectOption('host-1')
  await expect(page.getByText('25 ms')).toHaveCount(0)
})
test('new host template runs preflight only and honors checked changes',async({page})=>{
  await click(page,'新增主机')
  await page.locator('#name').fill('new-host')
  await page.locator('#username').fill('dev')
  await page.locator('#host').fill('dev.example.test')
  await click(page,'检测远程端口')
  await click(page,'使用建议端口 19001')
  await page.getByLabel('初始化环境').selectOption({label:'切换至官方源'})
  await page.locator('#save-host').click()
  await expect(page.getByRole('dialog')).toContainText('测试跳过')
  const [{host}]=await argsFor(page,'save_host')
  expect(host.remote_port).toBe(19001)
  expect(await writes(page)).toEqual([])
  await click(page,'应用勾选项')
  await expect(page.getByText(/模拟写入完成/)).toBeVisible()
  expect(await writes(page)).toMatchObject([{id:host.id,request:{tool:'apt',token:'test-preview'}}])
})
test('local health masks private information and cleanup confirms eligible items',async({page},info)=>{
  await page.emulateMedia({colorScheme:'dark'})
  await page.setViewportSize({width:1024,height:640})
  await click(page,'本机体检')
  await expect(page.getByText('198.51.•••.•••')).toBeVisible()
  await fits(page)
  await expect(page.locator('.plugin-nav [aria-current]')).toHaveText('本机体检')
  await page.screenshot({path:info.outputPath('health-dark.png'),animations:'disabled'})
  await click(page,'显示 IP')
  await expect(page.getByText('198.51.100.42')).toBeVisible()
  await click(page,'复制脱敏报告')
  const report=await page.evaluate(()=>(window as any).copied)
  expect(report).toContain('HTTP 200')
  expect(report).not.toMatch(/private-node|test-route|198\.51|203\.0/)
  await click(page,'缓存清理')
  await expect(page.getByRole('checkbox',{name:/不可清理/})).toBeDisabled()
  await page.getByRole('checkbox',{name:/构建缓存/}).check()
  await page.getByRole('button',{name:/清理所选/}).click()
  expect(await argsFor(page,'cache_clean')).toEqual([])
  await click(page,'确认清理')
  await expect(page.getByText(/模拟失败/)).toBeVisible()
  expect(await argsFor(page,'cache_clean')).toEqual([{request:{ids:['a']}}])
  await click(page,'本机体检')
  await expect(page.getByText('198.51.•••.•••')).toBeVisible()
})
test('pending mirror actions can only preview recovery',async({page})=>{
  await page.evaluate(()=>{(window as any).pending=true})
  await click(page,'镜像源管理')
  await click(page,'扫描配置')
  await expect(page.getByRole('button',{name:'预览应用'})).toBeDisabled()
  await click(page,'预览恢复原配置')
  await expect(page.getByRole('dialog')).toContainText('恢复首次修改前的文件')
  await page.keyboard.press('Escape')
  expect(await writes(page)).toEqual([])
  expect((await argsFor(page,'mirror_operation')).at(-1)).toMatchObject({request:{action:'preview',mode:'restore',tool:'apt'}})
})
test('applying a template rechecks host identity and skips changed hosts',async({page})=>{
  await click(page,'镜像源管理')
  await click(page,'环境模板')
  await click(page,'全选主机')
  await click(page,'预检变更')
  await expect(page.getByRole('dialog').getByRole('checkbox')).toHaveCount(8)
  await page.getByRole('dialog').getByRole('checkbox').first().uncheck()
  await page.evaluate(()=>{(window as any).hosts[1].host.host='replaced.example.test'})
  await click(page,'应用勾选项')
  await expect(page.getByText(/已跳过，请重新预检/)).toBeVisible()
  expect((await writes(page)).map((v:any)=>v.id)).toEqual(['host-2','host-3'])
})
test('host shortcuts confirm Shell changes and reuse failed-forward port diagnostics',async({page})=>{
  await click(page,'更多操作 · 开发服务器')
  await click(page,'复制环境变量')
  expect(await page.evaluate(()=>(window as any).copied)).toContain('https_proxy=http://127.0.0.1:18080')
  await click(page,'安装 Shell 命令')
  await expect(page.getByRole('dialog')).toContainText('~/.bashrc')
  await click(page,'取消')
  expect(await argsFor(page,'apply_shell')).toEqual([])
  await page.evaluate(()=>{(window as any).hosts[3].forward_failed=true})
  await click(page,'刷新')
  await click(page,'使用建议端口 19001')
  await expect(page.locator('#name')).toHaveValue('归档服务器')
  await expect(page.locator('#remote-port')).toHaveValue('19001')
  await click(page,'Docker 配置')
  await page.getByRole('dialog').getByRole('button',{name:'取消'}).click()
  await expect(page.locator('#remote-port')).toHaveValue('19001')
  expect(await argsFor(page,'check_remote_port')).toHaveLength(1)
  expect(await argsFor(page,'save_host')).toEqual([])
})
test('custom mirrors, favorites and saved profiles survive reloading',async({page})=>{
  await click(page,'镜像源管理')
  await click(page,'扫描配置')
  await click(page,'自定义')
  const dialog=page.getByRole('dialog')
  await dialog.getByLabel('名称').fill('内部镜像')
  await dialog.getByLabel('仓库根地址').fill('https://name@example.test')
  await click(page,'保存镜像')
  await expect(dialog.getByText(/不支持凭据/)).toBeVisible()
  await dialog.getByLabel('仓库根地址').fill('https://example.test/repo')
  await click(page,'保存镜像')
  await click(page,'收藏 内部镜像')
  await click(page,'环境模板')
  await page.getByLabel('APT 选源策略').selectOption({label:'自定义 · 内部镜像'})
  await click(page,'另存为模板')
  await dialog.getByLabel('模板名称').fill('内部模板')
  await click(page,'保存模板')
  await page.reload()
  await click(page,'镜像源管理')
  await click(page,'扫描配置')
  await expect(page.getByRole('button',{name:'收藏 内部镜像'})).toHaveAttribute('aria-pressed','true')
  await click(page,'环境模板')
  await page.getByLabel('选择环境模板').selectOption({label:'内部模板'})
  await expect(page.getByLabel('APT 选源策略').locator('option:checked')).toHaveText('自定义 · 内部镜像')
  expect(await writes(page)).toEqual([])
})
