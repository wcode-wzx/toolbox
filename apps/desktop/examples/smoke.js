(async () => {
  const {invoke} = window.__TAURI__.core
  const wait = async (get, name) => {
    for (let i = 0; i < 100; i++) {
      if (get()) return get()
      await new Promise(r => setTimeout(r, 80))
    }
    throw Error(name + ' 加载超时 ' + document.body.innerText.slice(0,120))
  }
  const expectBlocked = async command => {
    try { await invoke(command) } catch { return }
    throw Error(command + ' 未被拦截')
  }
  try {
    const id = 'proxygo'
    const button = await wait(() => document.querySelector('.launch'), '首页')
    await expectBlocked('proxygo_list_hosts')
    button.click()
    const root = await wait(() => document.querySelector('.proxygo-workspace')?.shadowRoot, 'ProxyGo')
    await wait(() => root.querySelector('#last-refresh')?.textContent.includes('刚刚同步'), '主机同步')
    await invoke('smoke_close')
    await wait(() => !document.hidden, '托盘重新打开')
    const summary = await invoke('proxygo_overview')
    if (summary.hosts !== 0) throw Error('测试配置未隔离')
    root.getElementById('new-host').click()
    await wait(() => root.getElementById('id').value, '新建主机')
    root.getElementById('name').value = 'Temporary test profile'
    root.getElementById('username').value = 'test'
    root.getElementById('host').value = 'example.invalid'
    root.getElementById('save-host').click()
    await wait(() => root.querySelector('.host-item'), '保存测试主机')
    const snapshot = await invoke('proxygo_overview')
    if (snapshot.hosts !== 1 || snapshot.connected !== 0 || JSON.stringify(snapshot).includes('example.invalid')) {
      throw Error('小组件摘要错误')
    }
    const unlisten = await window.__TAURI__.event.listen('proxygo:cache-progress', () => {})
    await unlisten()
    document.querySelector('nav.rail a').click()
    await wait(() => document.querySelector('.home'), '返回首页')
    await invoke('host_configure_plugin', {id, enabled:false, startup:false})
    await expectBlocked('proxygo_list_hosts')
    await invoke('host_configure_plugin', {id, enabled:true, startup:false})
    await invoke('host_open_plugin', {id})
    const restored = await invoke('proxygo_list_hosts')
    if (restored.length !== 1) throw Error('重启插件后配置丢失')
    await invoke('proxygo_delete_host', {id:restored[0].host.id})
    await invoke('smoke_pass')
  } catch(error) {
    await invoke('smoke_fail', {error:String(error)})
  }
})()
