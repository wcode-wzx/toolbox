import { createHash } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { join } from 'node:path'
import { strict as assert } from 'node:assert'
import asc from 'assemblyscript/asc'
import { zipSync, strToU8 } from 'fflate'

const root = fileURLToPath(new URL('../../', import.meta.url))
const json = async file => JSON.parse(await readFile(file, 'utf8'))
const serialize = value => JSON.stringify(value, null, 2) + '\n'
const slug = /^[a-z][a-z0-9-]{0,63}$/
const semver = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/
const systems = ['macos', 'windows', 'linux']

export function validate(p, id) {
  assert(slug.test(id) && !['host','registry'].includes(id) && id === p.id, '插件 ID 无效')
  assert(semver.test(p.version) && semver.test(p.minHostVersion), '请使用稳定版 SemVer')
  assert(p.repository === 'wcode-wzx/toolbox' && p.official === true, '官方仓库不匹配')
  assert(p.schemaVersion === 1 && p.apiVersion === 1 && p.runtime === 'web', '需要 Web API v1')
  assert.deepEqual(p.capabilities, [])
  assert.deepEqual(p.widgets, [])
  assert.equal(p.background, false)
  assert(p.platforms.length && p.platforms.every(os => systems.includes(os)))
  assert.equal(new Set(p.platforms).size, p.platforms.length)
  for (const [key, max] of [['name', 64], ['description', 300], ['category', 24]]) {
    assert(p[key].trim() && [...p[key]].length <= max && !/\p{Cc}/u.test(p[key]), key)
  }
  assert.deepEqual(Object.keys(p).sort(), ['schemaVersion','id','name','version','description','category',
    'repository','official','runtime','apiVersion','minHostVersion','platforms','capabilities','background','widgets'].sort())
}

export async function compile(source) {
  const entry = await readFile(new URL('./entry.ts', import.meta.url), 'utf8')
  let wasm
  const result = await asc.main(['entry.ts', '--outFile', 'main.wasm', '--runtime', 'stub',
    '--optimizeLevel', '3', '--shrinkLevel', '1', '--use', 'abort=', '--maximumMemory', '256'], {
    readFile: name => name === 'entry.ts' ? entry : name === 'transform.ts' ? source : null,
    writeFile: (name, bytes) => { if (name === 'main.wasm') wasm = bytes }
  })
  if (result.error) throw Error(result.stderr.toString() || String(result.error))
  assert(wasm?.length && wasm.length <= 2 * 1024 * 1024)
  const module = await WebAssembly.compile(wasm)
  assert.deepEqual(WebAssembly.Module.imports(module), [], '工具不能导入宿主接口')
  return {wasm, module}
}

export function run(module, input) {
  const {memory, alloc, transform} = new WebAssembly.Instance(module).exports
  const bytes = strToU8(input)
  assert(bytes.length <= 262144)
  const ptr = alloc(bytes.length)
  new Uint8Array(memory.buffer, ptr, bytes.length).set(bytes)
  const result = transform(ptr, bytes.length)
  const size = Number(result >> 32n)
  assert(size >= 0 && size <= 262144)
  return new TextDecoder('utf-8', {fatal:true,ignoreBOM:true}).decode(
    new Uint8Array(memory.buffer, Number(result & 0xffffffffn), size))
}

export function pack(p, wasm) {
  validate(p, p.id)
  const { id, version, apiVersion } = p
  const bytes = zipSync({
    'plugin.json': strToU8(JSON.stringify({ id, version, apiVersion })),
    'main.wasm': wasm
  }, { level: 0, mtime: new Date(2000, 0, 1, 0, 0, 0) })
  const sha256 = createHash('sha256').update(bytes).digest('hex')
  const tag = id + '-v' + version
  const assets = p.platforms.flatMap(platform => ['aarch64','x86_64'].map(arch => ({
    platform, arch, name: [tag, platform, arch].join('-')+'.zip', sha256, size:bytes.length
  })))
  return { manifest:{ ...p, release:{ tag, assets } }, bytes }
}

export async function build(id, version) {
  assert(typeof id === 'string' && slug.test(id), '插件目录名无效')
  const dir = join(root, 'plugins', id)
  const p = await json(join(dir,'plugin.json'))
  validate(p, id)
  if (version !== undefined) assert.equal(p.version, version, '请求版本与插件清单不一致')
  const {wasm, module} = await compile(await readFile(join(dir,'transform.ts'),'utf8'))
  const cases = await json(join(dir,'cases.json'))
  assert(Array.isArray(cases) && cases.length, '至少需要一个测试用例')
  for (const [input, expected] of cases) assert.equal(run(module, input), expected)
  const {manifest, bytes} = pack(p, wasm)
  const output = join(root,'target','plugin-dist',manifest.release.tag)
  await mkdir(output,{recursive:true})
  for (const asset of manifest.release.assets) await writeFile(join(output,asset.name),bytes)
  await writeFile(join(output,id+'.json'),serialize(manifest))
  console.log(manifest.release.tag, cases.length+' cases', bytes.length+' bytes',manifest.release.assets[0].sha256)
  return manifest
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  await build(process.argv[2], process.argv[3])
}
