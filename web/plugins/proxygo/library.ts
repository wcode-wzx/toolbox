export const tools=['apt','pip'] as const
export type Tool=typeof tools[number]
export const names={apt:'APT',pip:'pip'}
export const providers={auto:'自动优选',tuna:'清华大学',ustc:'中国科学技术大学',aliyun:'阿里云',official:'官方源',skip:'保持原状'}
export type Policy=keyof typeof providers|{provider:'custom',repo:string,url:string}
export type Profile={name:string,apt:Policy,pip:Policy}
export const storageKey='proxygo.environmentTemplates.v1'
export const defaults:Profile[]=[
  {name:'国内 Linux 开发环境',apt:'auto',pip:'tuna'},
  {name:'按服务器自动优选',apt:'auto',pip:'auto'},
  {name:'切换至官方源',apt:'official',pip:'official'}
]
export function templates():Profile[] {
  try {
    const list:Profile[]=JSON.parse(localStorage.getItem(storageKey)||'[]')
    return [...defaults,...list.filter(item=>item && typeof item.name==='string'&&tools.every(t=>{
      const value=item[t]
      return typeof value==='string'?Object.hasOwn(providers,value):value?.provider==='custom'&&validUrl(value.url)
    }))]
  } catch{return [...defaults]}
}
export type Source={name:string,url:string}
export function validUrl(value:string) {
  try {
    return /^https:\/\/[a-zA-Z0-9.-]+(?::\d{1,5})?(?:\/[a-zA-Z0-9_~.+/-]*)?$/.test(value)&&!value.includes('..')&&!!new URL(value).hostname
  } catch {return false}
}
export function library(repo:string):{custom:Source[],stars:string[]}{
  try {
    const prefs=JSON.parse(localStorage.getItem('mirrors:'+repo)||'{}')
    return {custom:prefs.custom.filter((v:Source)=>validUrl(v.url)),stars:Array.isArray(prefs.stars)?prefs.stars:[]}
  } catch{return {custom:[],stars:[]}}
}
export function temporary(tool:Tool,venv:string,suite:string,url:string,copyText:(value:string,text:string)=>Promise<void>) {
    const q=(value:string)=>"'"+value.replaceAll("'","'\\''")+"'"
    const py = venv ? q(venv + '/bin/python') : 'python3';
    if (tool === 'pip') {
      return copyText(`${py} -m pip install --index-url ${q(url)} 包名`, '已复制单次安装命令，请把「包名」替换为要安装的包。');
    }
    // Only download a package, using an isolated list directory and no root privileges.
    if(!validUrl(url)) throw Error('请检查镜像地址')
    if (!/^[a-z0-9]+$/.test(suite)) throw Error('系统发行代号无效');
    const script = `python3 - 包名 <<'PROXYGO_APT'
import pathlib, subprocess, sys, tempfile
with tempfile.TemporaryDirectory() as tmp:
    source = pathlib.Path(tmp) / "mirror.list"
    source.write_text(${JSON.stringify('deb ' + url + ' ' + suite + ' main\n')})
    (pathlib.Path(tmp) / "lists/partial").mkdir(parents=True)
    apt = ["apt-get", "-o", "Dir::Etc::sourcelist=" + str(source), "-o", "Dir::Etc::sourceparts=-",
           "-o", "Dir::State::lists=" + tmp + "/lists", "-o", "Dir::Cache=" + tmp]
    subprocess.run(apt + ["update"], check=True)
    subprocess.run(apt + ["download", "--", sys.argv[1]], check=True)
PROXYGO_APT`;
    return copyText(script, '已复制隔离下载命令，替换「包名」即可下载 main 仓库的包，不安装软件。');
  }
