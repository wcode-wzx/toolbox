export type Target={
  id:string,name:string,category:string,available:boolean,cleanable:boolean,size_bytes:number,
  description:string,detail:string|null,path:string|null,modified:number,review:boolean,method:'inspect'|'trash'|'prune'
}
export type Scan={
  scan_id:number,scanned_at:number,targets:Target[],disk_bytes:number|null,free_bytes:number|null,
  skipped:number,truncated:boolean,protection:number
}
export type Result={
  items:{id:string,name:string,success:boolean,detail:string,bytes_removed:number}[],total_bytes:number,cancelled:boolean
}
export const scopes=[
  {key:'projects',label:'开发项目',hint:'检查用户目录下的 Developer、Projects、Code、workspace、src、dev、alg 和 Documents/Projects。仅识别有项目标记的 node_modules、target、dist 和 build。'},
  {key:'downloads',label:'下载目录',hint:'查找 DMG、PKG 安装包和大文件。清理安装包前需核对路径。'},
  {key:'documents',label:'桌面与文稿',hint:'仅查找大文件，不能在此移除。系统可能提示授权。'},
  {key:'messengers',label:'微信与飞书',hint:'仅检查已知的程序缓存目录，跳过聊天记录和附件。'},
  {key:'containers',label:'Docker 与 Kiri',hint:'调用本机命令查询当前容器环境。清理构建缓存无法撤销，需额外确认。'},
] as const
export type Options=Record<typeof scopes[number]['key'],boolean> & {exclude:string[]}
export type RecordItem={time:number,success:number,failed:number,skipped:number,trash:number,pruned:number,cancelled:boolean}
const prefsKey='toolbox.cache.options.v1',historyKey='toolbox.cache.history.v1'
export function loadOptions():Options {
  const value=JSON.parse(localStorage.getItem(prefsKey)??'{"exclude":[]}')
  if(!Array.isArray(value?.exclude)||value.exclude.some((v:unknown)=>typeof v!=='string'))throw Error('保护路径读取失败，请重新设置扫描范围')
  return {...Object.fromEntries(scopes.map(({key})=>[key,value[key]===true])),exclude:value.exclude} as Options
}
export function saveOptions(value:Options){
  localStorage.setItem(prefsKey,JSON.stringify(value))
}
export function loadRecords():RecordItem[]{
  try{
    const items=JSON.parse(localStorage.getItem(historyKey)||'[]')
    if(Array.isArray(items))return items.filter(r=>r&&Number.isFinite(r.time)&&Number.isFinite(r.trash)&&Number.isFinite(r.pruned)).slice(0,30)
  }catch{/* A corrupt history must not affect the scan. */}
  return []
}
export function saveRecords(value:RecordItem[]){
  localStorage.setItem(historyKey,JSON.stringify(value))
}
export const canClean=(t:Target)=>t.cleanable&&t.available&&t.size_bytes>0&&(t.method==='trash'||t.method==='prune')
export const size=(rows:Target[])=>rows.reduce((n,t)=>n+t.size_bytes,0)
export function fileType(name:string){
  const ext=name.toLowerCase().split('.').pop()||''
  if(/^(mov|mp4|mkv|avi|m4v|mp3|flac|wav)$/.test(ext))return '影音'
  if(/^(jpg|jpeg|png|gif|heic|arw|raw|psd|tiff)$/.test(ext))return '图片'
  if(/^(zip|7z|rar|gz|tar|xz|bz2)$/.test(ext))return '压缩包'
  if(/^(pdf|docx?|xlsx?|pptx?|pages|key)$/.test(ext))return '文档'
  return '其他'
}
