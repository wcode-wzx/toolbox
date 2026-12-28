import {test} from '@playwright/test'
import assert from 'node:assert/strict'
import {groupPhotos,transferFiles,missing,identity} from '../plugins/frameport/photos'
const raw={id:'r',name:'DSC0001.ARW',taken:'2026-05-02 21:10:10',size:10};
const jpg={...raw,id:'j',name:'DSC0001.JPG',size:2};
test('legacy pair, JPEG cover, transfer settings',()=>{
 const shots=groupPhotos([raw,jpg],false);
 assert.equal(shots.length,1);
 assert.equal(shots[0].id,jpg.id);
 assert.equal(shots[0].size,12);
 assert.deepEqual(transferFiles(shots,'RAW'),[raw]);
 assert.deepEqual(transferFiles(shots,'JPEG'),[jpg]);
 assert.deepEqual(transferFiles(shots,''),[raw,jpg]);
 assert.deepEqual(transferFiles(shots,'HEIF'),[]);
});
test('do not merge unrelated or ambiguous images',()=>{
 for(const extra of [{parent:5},{taken:'2026-05-02 21:10:11'},{name:'OTHER.JPG'}]){
  assert.equal(groupPhotos([raw,{...jpg,...extra}],false).length,2);
 }
 assert.equal(groupPhotos([raw,jpg,{...jpg,id:'other'}],false).length,3);
 assert.equal(groupPhotos([{...raw,group:1},{...jpg,group:2}],false).length,2);
});
test('Sony group takes priority, local HEIF pairs use day and stem',()=>{
 assert.equal(groupPhotos([{...raw,group:1},{...jpg,name:'OTHER.JPG',group:1}],false).length,1);
 const shots=groupPhotos([{...raw,taken:'2026-05-02'},{...jpg,name:'dsc0001.HIF',taken:'2026-05-02'}],true);
 assert.deepEqual(shots[0].types,['RAW','HEIF']);
});
test('only flag new files not in the local archive',()=>{
  const uploaded={...raw,id:'u',name:'DSC0002.ARW'}
  const local={...uploaded,id:'local',taken:uploaded.taken.slice(0,10)}
  assert.deepEqual([...missing([jpg,raw,uploaded],new Set([identity(raw)]),[local])],['j'])
})
