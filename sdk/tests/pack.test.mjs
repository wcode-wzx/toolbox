import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { createHash } from 'node:crypto'
import { unzipSync, strFromU8 } from 'fflate'
import { compile, pack, run, validate } from '../src/pack.mjs'

const plugin = new URL('../../plugins/dedup/', import.meta.url)
const read = name => readFile(new URL(name, plugin), 'utf8')
const p = JSON.parse(await read('plugin.json'))
const {module,wasm} = await compile(await read('transform.ts'))

test('UTF-8, line endings and stable order', async () => {
  for(const [input,expected] of JSON.parse(await read('cases.json'))) assert.equal(run(module,input),expected)
  assert.equal(run(module,'hello\n'.repeat(1000)),'hello\n')
})

test('reject invalid IDs, versions, background privileges and capabilities', () => {
  for (const patch of [{id:'../demo'}, {id:'host'}, {version:'01.0.0'}, {apiVersion:2},
    {capabilities:['network']},{background:true},{platforms:['macos','macos']},{release:{}}]) {
    const data={...p,...patch}
    assert.throws(()=>validate(data,data.id))
  }
})

test('deterministic archives with pinned package identity and digests', () => {
  const {bytes,manifest} = pack(p,wasm)
  assert.deepEqual(bytes,pack(p,wasm).bytes)
  const files=unzipSync(bytes)
  assert.deepEqual(Object.keys(files).sort(),['main.wasm','plugin.json'])
  assert.deepEqual(JSON.parse(strFromU8(files['plugin.json'])),{id:p.id,version:p.version,apiVersion:1})
  assert.deepEqual(files['main.wasm'],wasm)
  assert.equal(new Set(manifest.release.assets.map(a=>a.name)).size,6)
  for(const a of manifest.release.assets){
    assert.equal(a.size,bytes.length)
    assert.equal(a.sha256,createHash('sha256').update(bytes).digest('hex'))
  }
})
