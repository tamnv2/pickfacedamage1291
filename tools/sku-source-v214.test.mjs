import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import fs from 'node:fs';
const c=vm.createContext({});
vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/SkuSourceV214.gs','utf8'),c);
const t='2026-12-06T04:00:00.000Z',now=()=>Date.parse(t);
const rows=Array.from({length:2000},(_,i)=>({sku:String(i+1).padStart(8,'0'),product_name:'Mẫu '+i,updated_at:t}));
const info=(count,version='v1')=>({count,version,max_updated_at:t});
test('exact 2000 rows plus terminal empty page; leading zero and UTF8 retained',()=>{
 const paths=[];const result=c.pfd214StageSkuFull_(p=>{paths.push(p);if(p.endsWith('catalog-info'))return info(2000);if(p.endsWith('after='))return {items:rows,count:2000,next_after:rows.at(-1).sku};return {items:[],count:0,next_after:null};},null,now);
 assert.equal(result.rows.length,2000);assert.equal(result.rows[0].sku,'00000001');assert.equal(result.rows[0].product_name,'Mẫu 0');assert.equal(paths.length,4);
});
test('unchanged catalog only checks metadata; no row pull',()=>{
 let calls=0;const r=c.pfd214StageSkuFull_(p=>{calls++;assert(p.endsWith('catalog-info'));return info(5);},{valid:true,count:5,version:'v1'},now);assert.equal(calls,1);assert.equal(r.unchanged,true);
});
test('reject changing version and count during staged refresh',()=>{
 let n=0;assert.throws(()=>c.pfd214StageSkuFull_(p=>p.endsWith('catalog-info')?info(1,++n===1?'v1':'v2'):{items:[rows[0]],count:1,next_after:null},null,now),/CHANGED_DURING_PULL/);
 assert.throws(()=>c.pfd214StageSkuFull_(p=>p.endsWith('catalog-info')?info(2):{items:[rows[0]],count:1,next_after:null},null,now),/CHANGED_DURING_PULL/);
});
test('duplicates, invalid cursor and unexpected empty catalog fail closed',()=>{
 assert.throws(()=>c.pfd214StageSkuFull_(p=>p.endsWith('catalog-info')?info(2):{items:[rows[0],rows[0]],count:2,next_after:null},null,now),/ROW_INVALID/);
 assert.throws(()=>c.pfd214StageSkuFull_(p=>p.endsWith('catalog-info')?info(1):{items:[rows[0]],count:1,next_after:'00000000'},null,now),/CURSOR_INVALID/);
 assert.throws(()=>c.pfd214StageSkuFull_(()=>info(0),{valid:true,count:3,version:'old'},now),/EMPTY_REQUIRES_REVIEW/);
});
test('failed transport does not mutate previous snapshot; unit-safe plan preserves local-only rows',()=>{
 const old={valid:true,count:1,version:'old'};assert.throws(()=>c.pfd214StageSkuFull_(()=>{throw Error('HTTP 403');},old,now),/HTTP 403/);assert.equal(old.version,'old');
 const p=c.pfd214PlanSkuNames_([{sku:'00000001',product_name:'old',base_unit:'HỘP',change_seq:5},{sku:'00000003',product_name:'manual',base_unit:'EA',change_seq:6}],{rows:[{sku:'00000001',product_name:'new'},{sku:'00000002',product_name:'new item'},{sku:'x',product_name:'unsupported'}]});
 assert.equal(p.changes.length,1);assert.equal(p.changes[0].base_unit,'HỘP');assert.equal(p.changes[0].expected.change_seq,5);assert.equal(p.needs_units[0],'00000002');assert.equal(p.unsupported[0],'x');
});
