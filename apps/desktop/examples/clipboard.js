(async()=>{
 const {invoke}=window.__TAURI__.core
 const wait=async (test,label)=>{
   const start=Date.now();for(let i=0;i<140 && Date.now()-start<12000;i++){
     const val=await test()
     if(val)return val
     await new Promise(r=>setTimeout(r,70))
   }
   throw Error('timeout '+label+' '+document.body.innerText.slice(-160))
 }
 const assert=(b,m)=>{if(!b)throw Error(m)}
 const id='clipboard'
 const catalog=async()=> (await invoke('host_store_catalog',{mode:'local'})).entries.find(p=>p.id===id)
 const plugin=async()=> (await invoke('host_list_plugins')).find(p=>p.id===id)
 const manage=async(action,extra={})=>{
   const p=await catalog()
   return invoke('host_manage_package',{request:{action,id,installedVersion:p.installedVersion,targetVersion:p.version,hash:p.packageHash,...extra}})
 }
 const blocked=async cb=>{try{await cb()}catch{return} throw Error('must reject')}
 const call=(op,view='workspace')=>invoke('host_optional',{view,version:original,action:{op}})
 let original
 try{
   if(new URLSearchParams(location.search).has('panel')){
     await wait(()=>document.querySelector('iframe[data-ready]'),'panel handshake')
     await invoke('smoke_panel')
     return
   }
   await wait(()=>document.querySelector('.dashboard .launch'),'home')
   assert(!await plugin(),'must not be bundled')
   const info=await catalog()
   assert(info?.optional&&!info.installedVersion,'listing')
   original=info.version
   await blocked(()=>manage('install',{hash:'bad'}))
   location.hash='/store'
   const click=async selector=>(await wait(()=>document.querySelector(selector+':not(:disabled)'),selector)).click()
   await click('.marketplace [data-id=clipboard] .launch')
   await click('dialog[open] footer button.primary')
   await click('dialog[open] .approval .primary')
   await wait(plugin,'install')
   await wait(()=>document.querySelector('dialog[open] .remove'),'installed')
   await click('dialog[open] footer button.primary')
   if(document.hidden)await invoke('smoke_close')
   await wait(()=>document.querySelector('iframe[data-ready]'),'workspace handshake')
   await blocked(()=>call('list','widget'))
   await blocked(()=>call('init'))
   await blocked(()=>call('clear','panel'))
   const stats=await call('stats','widget')
   assert(!stats.recording && !stats.count,'not recording')
   const prefs=await call('settings')
   assert(prefs.days===7 && prefs.limit===1000,'unexpected retention')
   await invoke('host_optional',{view:'workspace',version:original,action:{op:'shortcut',key:'off'}})
   assert((await call('settings')).shortcut==='off','shortcut not disabled')
   await call('show')
   await wait(()=>invoke('smoke_panel_ready'),'panel')
   location.hash='/store'
   await wait(()=>!document.querySelector('iframe'),'unloaded')
   await manage('disable')
   await blocked(()=>call('stats'))
   await manage('enable')
   await invoke('smoke_next')
   assert((await catalog()).update,'update available')
   await manage('update')
   assert((await plugin()).version!==original,'updated')
   await blocked(()=>call('stats'))
   await manage('rollback')
   assert((await plugin()).version===original,'rolled back')
   assert((await call('settings')).shortcut==='off','lost preference')
   await manage('uninstall')
   assert(!await plugin(),'removed')
   await manage('install')
   await manage('uninstall',{purge:true})
   assert(!await plugin(),'removed after reinstall')
   await invoke('smoke_pass')
 }catch(e){await invoke('smoke_fail',{error:String(e)})}
})()
