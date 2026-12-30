(async()=>{
  const {invoke}=window.__TAURI__.core
  const wait=async selector=>{
    for(let i=0;i<200;i++){
      const element=document.querySelector(selector)
      if(element && !element.disabled)return element
      await new Promise(resolve=>setTimeout(resolve,50))
    }
    throw Error(selector+' 超时 '+document.body.innerText.slice(-360))
  }
  const click=async selector=>(await wait(selector)).click()
  const change=async(id,action,version)=>{
    await click('.update-center [data-id="'+id+'"] [data-action="'+action+'"]')
    if(action!=='download')await click('dialog[open] [data-confirm]')
    await wait('.update-center [data-id="'+id+'"][data-version="'+version+'"]')
    await wait('.update-center header button:enabled')
  }
  const ids=['health','cache','proxygo','frameport','codex','keyshare']
  const bundled=id=>id==='keyshare'?'0.3.2':['cache','frameport'].includes(id)?'1.1.0':'1.0.0'
  const assertVersion=async(id,expected)=>{
    const row=(await invoke('host_list_plugins')).find(p=>p.id===id)
    if(row?.version!==expected)throw Error(id+' 版本不符 '+row?.version)
  }
  try {
    await wait('.dashboard .launch')
    for(const id of ids)await invoke('host_open_plugin',{id})
    if(window.smokePhase==='install'){
      const initial=await invoke('cache_scan')
      await invoke('host_updates',{channel:'beta',refresh:true})
      for(const id of ['health','cache']){
        let failure=''
        try{await invoke('host_apply_update',{request:{channel:'beta',action:'install',id,version:bundled(id),target:'1.2.0'}})}
        catch(e){failure=String(e)}
        if(!failure.includes(id==='health'?'身份':'SHA-256'))throw Error(id+' 错误发布包未拦截 '+failure)
        await assertVersion(id,bundled(id))
      }
      await click('.rail a[href="#/updates"]')
      await wait('.update-center article')
      await click('.update-center header button')
      await click('[data-batch]')
      await click('[data-batch-confirm]')
      await wait('article[data-id=toolbox][data-version="1.2.0"]')
      await wait('.update-center header button:enabled')
      for(const id of ids)await assertVersion(id,'1.2.0')
      if((await invoke('health_overview')).running)throw Error('监测状态错误')
      if((await invoke('proxygo_overview')).hosts!==0)throw Error('主机状态错误')
      if(!(await invoke('codex_action',{op:'demo',data:{}})).demo)throw Error('账号管家未启动')
      await invoke('frameport_action',{op:'status',data:{}})
      const scan=await invoke('cache_scan')
      if(!scan.scan_id||initial.scan_id===scan.scan_id)throw Error('旧扫描令牌复用')
    }else if(window.smokePhase==='rollback'){
      await click('.rail a[href="#/updates"]')
      await wait('article[data-id=toolbox][data-version="1.2.0"]')
      for(const id of ids)await assertVersion(id,'1.2.0')
      for(const id of ids){
        await change(id,'rollback',bundled(id))
        await assertVersion(id,bundled(id))
        await invoke(id==='cache'?'cache_scan':'health_overview')
        await change(id,'remove','removed')
        await assertVersion(id,undefined)
        await change(id,'restore',bundled(id))
        await assertVersion(id,bundled(id))
        await invoke('host_open_plugin',{id})
      }
      await change('toolbox','rollback','1.0.0')
      await change('health','install','1.2.0')
    }else{
      const report=await invoke('host_updates',{channel:'stable',refresh:false})
      const row=id=>report.rows.find(r=>r.id===id)
      if(!row('health').warning || row('toolbox').previous || row('toolbox').version!=='1.0.0')throw Error('恢复状态错误')
      for(const id of ids)await assertVersion(id,bundled(id))
      await invoke('health_overview')
    }
    await invoke('smoke_pass',{message:window.smokePhase})
  }catch(e){await invoke('smoke_fail',{message:String(e),body:document.body.innerText.slice(-440)})}
})()
