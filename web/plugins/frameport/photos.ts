export interface Photo {
  id:string; name:string; taken:string; size:number; parent?:number; group?:number; protected?:boolean
}
export interface Album {items:Photo[]; remaining:number; total:number}
export interface Mark {flag?:'pick'|'reject'; star?:number}
export type Picture = Photo & {parts:Photo[]; types:string[]}
export const formats = ['RAW','JPEG','HEIF']
export const format = (p:Photo) => /\.arw$/i.test(p.name) ? 'RAW' : /\.jpe?g$/i.test(p.name) ? 'JPEG' : 'HEIF'
export const reviewKey = (p:Photo) => JSON.stringify([p.parent || 0, p.taken, p.name.replace(/\.[^.]+$/,'').toUpperCase()])
export const signature = (p:Photo) => JSON.stringify([p.taken.slice(0,10),p.name,p.size])
// Card size is the sum of all files. Its key must use the actual cover file.
export function identity(p:Photo|Picture) {
  const file='parts' in p ? p.parts.find(f=>f.id===p.id) ?? p : p
  return JSON.stringify([file.id,file.taken,file.name,file.size])
}

// Only unambiguous RAW + rendered pairs may share a card.
export function groupPhotos(files:Photo[], local:boolean) {
  const buckets = new Map<string, Photo[]>()
  for (const file of files) {
    const key = !local && file.group ? 'sony:'+file.group : reviewKey(file)
    if (!buckets.has(key)) buckets.set(key, [])
    buckets.get(key)!.push(file)
  }
  const photos:Picture[] = []
  for (const entries of buckets.values()) {
    const pair = entries.length===2 && entries.filter(f => format(f)==='RAW').length===1
    for (const parts of pair ? [entries] : entries.map(f => [f])) {
      const cover = parts.find(f => format(f)!=='RAW') || parts[0]
      photos.push({...cover, parts, protected:parts.some(f=>f.protected), types:parts.map(format).sort().reverse(),
        size:parts.reduce((n,f) => n+f.size,0)})
    }
  }
  return photos.sort((a,b) => b.taken.localeCompare(a.taken) || b.name.localeCompare(a.name))
}
export function transferFiles(photos:Picture[], output='') {
  return photos.flatMap(p => p.parts.filter(f => !output || format(f)===output))
}

export function missing(files:Photo[], before:Set<string>, library:Photo[]) {
  const saved = new Set(library.map(signature))
  return new Set(files.filter(f => !before.has(identity(f)) && !saved.has(signature(f))).map(f => f.id))
}
