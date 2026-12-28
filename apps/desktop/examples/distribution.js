// Opt-in live smoke in the example's temporary HOME. Use the same buttons as a user.
(async () => {
  const {invoke}=window.__TAURI__.core
  const find=selector=>document.querySelector(selector)
  const wait=async (read, label, timeout=10000)=>{
    const end=Date.now()+timeout
    while(Date.now()<end){
      const error=find('.marketplace [role=alert], .home .error')
      if(error)throw Error(error.textContent)
      const value=read()
      if(value)return value
      await new Promise(resolve=>setTimeout(resolve,100))
    }
    throw Error(label+' 超时')
  }
  const click=async selector=>(await wait(()=>find(selector),selector)).click()
  const button=async (name,timeout)=>(await wait(()=>
    Array.from(document.querySelectorAll('.marketplace button:enabled,.panes button:enabled'))
      .find(node=>node.textContent.trim()===name),name,timeout)).click()
  const shop='.rail a[href="#/store"]'
  const details='.marketplace [data-id="dedup"] button.launch:enabled'
  try {
    await click('.rail a[href="#/updates"]')
    await wait(()=>find('.update-center header button:enabled')&&document.querySelectorAll('.update-center article').length===6,'原生组件')
    const report=await invoke('host_updates',{channel:'stable',refresh:true})
    if(!report.checked||report.rows.length!==6||report.rows.some(row=>row.warning||row.removed))throw Error('正式签名通道验证失败')
    await click(shop)
    await button('检查更新')
    await wait(()=>find('.marketplace .source')?.textContent.includes('GitHub 索引'),'公开索引',20000)
    await click(details)
    await button('安装')
    await button('确认安装')
    await button('打开插件',65000)
    const field=await wait(()=>find('[aria-label="输入文本"]'),'工作区')
    field.value='Toolbox\n中文\nToolbox\n'
    field.dispatchEvent(new Event('input',{bubbles:true}))
    await button('运行')
    await wait(()=>find('[aria-label="运行结果"]')?.value==='Toolbox\n中文\n','文本去重')
    await click(shop)
    await click(details)
    await button('卸载')
    await button('确认卸载')
    await wait(()=>find('dialog[open] .success')?.textContent.includes('已卸载'),'卸载')
    if((await invoke('host_list_plugins')).some(p=>p.id==='dedup'))throw Error('残留安装记录')
    await invoke('smoke_pass',{test:'public-distribution'})
  } catch(e){await invoke('smoke_fail',{error:String(e)})}
})()
