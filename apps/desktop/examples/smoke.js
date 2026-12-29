(async () => {
  const {invoke} = window.__TAURI__.core
  const wait = async (get, name) => {
    const start=Date.now()
    for (let i = 0; i < 100 && Date.now()-start<10000; i++) {
      if (get()) return get()
      await new Promise(r => setTimeout(r, 80))
    }
    throw Error(name + ' 加载超时 ' + document.body.innerText.slice(-380) + ' img=' + document.querySelector('.fp-view img')?.naturalWidth)
  }
  // WebKit can mark an occluded window hidden even when macOS still reports
  // it focused. Reopen via the tray before each foreground workspace check.
  const foreground = async () => {
    for(let attempt=0;document.hidden && attempt<3;attempt++){
      await invoke('smoke_close')
      await new Promise(resolve=>setTimeout(resolve,100))
    }
    await wait(() => !document.hidden, '工作区窗口可见')
  }
  const expectBlocked = async (command,args) => {
    try { await invoke(command,args) } catch { return }
    throw Error(command + ' 未被拦截')
  }
  try {
    const id = 'proxygo'
    await wait(() => document.querySelector('.launch'), '首页')
    await wait(() => document.querySelector('.rail img.logo')?.naturalWidth > 0, 'Toolbox 图标')
    await expectBlocked('proxygo_list_hosts')
    const catalog = await invoke('host_store_catalog', {mode:'local'})
    if (!catalog.entries.some(p => p.id==='proxygo' && p.installedVersion)) throw Error('插件商店索引无效')
    document.querySelector('.rail a[href="#/store"]').click()
    await wait(() => document.querySelector('.marketplace [data-id=proxygo] .launch'), '商店列表')
    document.querySelector('.rail a[href="#/"]').click()
    const button = await wait(() => document.querySelector('.dashboard .launch'), '返回首页')
    const webId='sample.text'
    const runWeb=version=>invoke('host_run_web_plugin',{id:webId,version,input:'a中文'})
    if(await runWeb('1.1.0')!=='A中文') throw Error('Web 工具执行失败')
    await invoke('host_manage_package',{request:{action:'rollback',id:webId,installedVersion:'1.1.0'}})
    if(await runWeb('1.0.0')!=='a中文') throw Error('Web 工具回滚失败')
    await invoke('host_manage_package',{request:{action:'uninstall',id:webId,installedVersion:'1.0.0'}})
    await expectBlocked('host_run_web_plugin',{id:webId,version:'1.0.0',input:'test'})
    const statuses = []
    const unsubscribe = await window.__TAURI__.event.listen('host:status', e => statuses.push(e.payload))
    button.click()
    const root = await wait(() => document.querySelector('.proxygo-workspace'), 'ProxyGo')
    await wait(() => root.querySelector('#last-refresh')?.textContent.includes('刚刚同步'), '主机同步')
    await wait(() => statuses.some(s => s.proxygo?.state === 'idle'), '插件启动事件')
    if ((await invoke('host_runtime_status')).proxygo?.state !== 'idle') throw Error('状态快照无效')
    await invoke('smoke_close')
    await foreground()
    const summary = await invoke('proxygo_overview')
    if (summary.hosts !== 0) throw Error('测试配置未隔离')
    root.querySelector('#new-host').click()
    await wait(() => root.querySelector('#id')?.value, '新建主机')
    for (const [field,value] of Object.entries({name:'Temporary test profile',username:'test',host:'example.invalid'})) {
      const input = root.querySelector('#'+field)
      input.value = value
      input.dispatchEvent(new Event('input',{bubbles:true}))
    }
    await Promise.resolve()
    root.querySelector('#save-host').click()
    await wait(() => root.querySelector('.host-item'), '保存测试主机')
    const light = await invoke('proxygo_host_states',{detailed:false})
    if (light.length!==1 || !light[0].id || light[0].host || light[0].traffic) throw Error('轻量主机状态无效')
    const snapshot = await invoke('proxygo_overview')
    if (snapshot.hosts !== 1 || snapshot.connected !== 0 || JSON.stringify(snapshot).includes('example.invalid')) {
      throw Error('小组件摘要错误')
    }
    document.querySelector('nav.rail a').click()
    await wait(() => document.querySelector('.home'), '返回首页')
    await invoke('host_configure_plugin', {id, enabled:false, startup:false})
    await expectBlocked('proxygo_list_hosts')
    await wait(() => statuses.length>1 && !statuses.at(-1).proxygo, '插件停止事件')
    unsubscribe()
    const read = {request:{action:'read'}}
    await expectBlocked('health_action',read)
    await expectBlocked('health_overview')
    await expectBlocked('cache_scan')
    await invoke('host_open_plugin',{id:'health'})
    if (!Array.isArray((await invoke('health_action',read)).history)) throw Error('体检快照无效')
    const health = await invoke('health_overview')
    if (health.latest !== null || health.running || health.minutes) throw Error('体检摘要应为空')
    await invoke('host_open_plugin',{id:'cache'})
    await invoke('host_configure_plugin',{id:'health',enabled:false,startup:false})
    await expectBlocked('health_action',read)
    await expectBlocked('health_overview')
    const scan = await invoke('cache_scan')
    if (scan.protection!==1 || !scan.scan_id || !Array.isArray(scan.targets) || !scan.disk_bytes) throw Error('垃圾扫描结果无效')
    await expectBlocked('cache_reveal',{scan_id:scan.scan_id,id:'unknown'})
    await expectBlocked('cache_clean',{request:{scan_id:scan.scan_id,ids:['unknown'],path:'/'}})
    try {
      await invoke('cache_clean',{request:{scan_id:scan.scan_id,ids:[]}})
      throw Error('未拦截空清理请求')
    } catch (e) {
      if (!String(e).includes('请先选择清理项目')) throw e
    }
    await expectBlocked('cache_clean',{request:{scan_id:0,ids:['smoke-invalid']}})
    await invoke('host_configure_plugin',{id:'cache',enabled:false,startup:false})
    await expectBlocked('cache_cancel')
    await expectBlocked('cache_scan')
    await invoke('host_configure_plugin', {id, enabled:true, startup:false})
    await invoke('host_open_plugin', {id})
    const restored = await invoke('proxygo_list_hosts')
    if (restored.length !== 1) throw Error('重启插件后配置丢失')
    await invoke('proxygo_delete_host', {id:restored[0].host.id})
    const frameport = document.querySelector('nav.rail a[aria-label="Frameport"]')
    if (frameport) {
      const fp = (op,data={}) => invoke('frameport_action',{op,data})
      const click = async selector => (await wait(() => document.querySelector(selector+':not(:disabled)'),selector)).click()
      await foreground()
      frameport.click()
      await wait(() => !document.hidden, '演示相机窗口可见')
      await click('.fp-hero button')
      // WebKit can hide the window during the asynchronous connection. In that
      // case Frameport returns to the library and pauses thumbnail requests.
      await wait(() => document.querySelector('.fp-device .live'), '演示相机已连接')
      await foreground()
      await wait(() => document.querySelector('.fp-nav button:nth-of-type(2):enabled'), '相机照片入口')
      if (document.querySelector('.fp-nav button:first-of-type[aria-current]')) {
        await click('.fp-nav button:nth-of-type(2)')
      }
      await wait(() => document.querySelectorAll('.fp-art img').length===8, '相机缩略图')
      await click('.fp-photo')
      await click('.fp-open')
      await wait(() => document.querySelector('.fp-preview header')?.textContent.includes('960'), '原片预览')
      await click('.fp-stars button')
      await click('.fp-preview [title="退出预览"]')
      await click('.fp-tray .outline')
      await wait(() => document.querySelector('.fp-panel progress'), '传输队列')
      document.querySelector('nav.rail a').click()
      await wait(() => document.querySelector('.home'), '切换插件')
      await fp('simulate')
      for (let i=0;i<60;i++) {
        const status = await fp('status')
        if (status.job?.phase==='done' && status.revision===1) break
        await new Promise(r => setTimeout(r,100))
      }
      if ((await fp('library')).length!==2) throw Error('后台下载或拍摄同步失败')
      await foreground()
      frameport.click()
      await click('.fp-nav button')
      await foreground()
      await wait(() => document.querySelectorAll('.fp-art img').length===2, '演示图库')
      await click('.fp-nav button:nth-of-type(4)')
      await click('.fp-connect .actions .outline')
      await wait(() => document.querySelector('.fp-hero button:not(:disabled)'), '断开相机')
      await invoke('host_configure_plugin',{id:'frameport',enabled:false,startup:false})
      await expectBlocked('frameport_action')
    }
    const codex = document.querySelector('nav.rail a[aria-label="Codex 账号管家"]')
    if (codex) {
      const cx = (op,data={}) => invoke('codex_action',{op,data})
      const clickText = async name => (await wait(() => Array.from(document.querySelectorAll('.cx button:not(:disabled)')).find(b=>b.textContent.trim().startsWith(name)),name)).click()
      await foreground()
      codex.click()
      await clickText('体验示例')
      await wait(() => document.querySelectorAll('.cx-account').length===4, '示例账号')
      const overview=await cx('overview')
      if (!overview.demo || overview.projects!==2 || JSON.stringify(overview).includes('@')) throw Error('账号摘要未隔离')
      await clickText('工作区管理')
      await clickText('快照与恢复')
      const input=document.querySelector('.cx [aria-label="快照名称"]')
      input.value='隔离快照'
      input.dispatchEvent(new Event('input',{bubbles:true}))
      await clickText('保存快照')
      await wait(() => document.querySelector('.cx-source')?.options.length===2,'保存快照')
      const source=document.querySelector('.cx-source')
      source.selectedIndex=1
      source.dispatchEvent(new Event('change',{bubbles:true}))
      const path=await wait(()=>document.querySelector('.cx-path input:not(:disabled)'), '可新增的路径')
      path.click()
      await clickText('备份并恢复')
      await wait(()=>document.querySelector('.cx-page')?.innerText.includes('撤销本次恢复'),'备份记录')
      if ((await cx('overview')).projects!==3) throw Error('目录恢复失败')
      await clickText('撤销本次恢复')
      await wait(()=>document.querySelector('.cx-page')?.innerText.includes('已撤销本次新增'),'核对撤销')
      if ((await cx('overview')).projects!==2) throw Error('撤销未恢复原目录')
      document.querySelector('nav.rail a').click()
      await wait(()=>document.querySelector('.home'),'回首页')
      await invoke('host_configure_plugin',{id:'codex',enabled:false,startup:false})
      try {await cx('scan'); throw Error('账号命令未拦截')} catch(e) {
        if(!String(e).includes('已停用')) throw e
      }
    }
    await invoke('smoke_pass')
  } catch(error) {
    await invoke('smoke_fail', {error:String(error)})
  }
})()
