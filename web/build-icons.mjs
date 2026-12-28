// Run from web with node build-icons.mjs. Uses the Playwright Chromium installed for UI tests.
import {chromium} from '@playwright/test'
import {readFile, writeFile, mkdir, mkdtemp, rm} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'

const icons=fileURLToPath(new URL('../apps/desktop/icons/',import.meta.url))
const source=await readFile(join(icons,'toolbox.svg'),'base64')
const browser=await chromium.launch({executablePath:process.env.TOOLBOX_CHROMIUM})
const images=new Map()
try {
  const page=await browser.newPage()
  for(const size of [16,24,32,48,64,128,256,512,1024]){
    const png=await page.evaluate(async({size,source})=>{
      const img=new Image()
      img.src='data:image/svg+xml;base64,'+source
      await img.decode()
      const canvas=document.createElement('canvas')
      canvas.width=canvas.height=size
      const ctx=canvas.getContext('2d')
      ctx.imageSmoothingQuality='high'
      ctx.drawImage(img,0,0,size,size)
      return canvas.toDataURL().split(',')[1]
    },{size,source})
    images.set(size,Buffer.from(png,'base64'))
  }
} finally { await browser.close() }

await writeFile(join(icons,'icon.png'),images.get(128))
// Windows accepts PNG frames in a single ICO directory. Zero denotes 256 px.
const sizes=[16,24,32,48,64,128,256]
const directory=Buffer.alloc(6+16*sizes.length)
directory.writeUInt16LE(1,2)
directory.writeUInt16LE(sizes.length,4)
let offset=directory.length
for(const [i,size] of sizes.entries()){
  const entry=6+16*i
  directory[entry]=directory[entry+1]=size%256
  directory.writeUInt16LE(1,entry+4)
  directory.writeUInt16LE(32,entry+6)
  directory.writeUInt32LE(images.get(size).length,entry+8)
  directory.writeUInt32LE(offset,entry+12)
  offset+=images.get(size).length
}
await writeFile(join(icons,'icon.ico'),Buffer.concat([directory,...sizes.map(s=>images.get(s))]))
if(process.platform==='darwin'){
  const stage=await mkdtemp(join(tmpdir(),'toolbox-icons-'))
  try {
    const set=join(stage,'Toolbox.iconset')
    await mkdir(set)
    for(const size of [16,32,128,256,512]){
      const file=join(set,'icon_'+size+'x'+size)
      await writeFile(file+'.png',images.get(size))
      await writeFile(file+'@2x.png',images.get(size*2))
    }
    execFileSync('iconutil',['-c','icns','-o',join(icons,'icon.icns'),set])
  } finally { await rm(stage,{recursive:true,force:true}) }
}
