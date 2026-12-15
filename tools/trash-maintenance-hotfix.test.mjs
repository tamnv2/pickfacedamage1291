import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import fs from 'node:fs';
const key='PFD_TRASH_DAILY_RECEIPT_V1';
function fixture(){
 let now=Date.parse('2026-12-15T20:10:00Z'),locked=false;
 const props=new Map(),ranges=[],calls=[],logs=[];
 const rows=Array.from({length:8},(_,i)=>{const v=Array(32).fill('');v[0]=String(i+1).repeat(32);v[4]='10000001';v[17]=2;v[21]=true;v[30]='2026-12-14T00:00:00Z';return v;});
 rows[5][21]=false;rows[6][30]='2026-12-20T00:00:00Z';rows[7][30]='';
 const sheet={getLastRow:()=>rows.length+1,getRange:(r,c,n,w)=>{assert(locked);ranges.push([r,c,n,w]);return {getValues:()=>rows.slice(r-2,r-2+n).map(v=>v.slice(c-1,c-1+w))};}};
 const ctx=vm.createContext({Date:class extends Date{static now(){return now;}},PropertiesService:{getScriptProperties:()=>({getProperty:k=>props.get(k)||null,setProperty:(k,v)=>props.set(k,v)})},withGatewayLockV2_:f=>{assert(!locked);locked=true;try{return f()}finally{locked=false;}},verifyFixedResources_:()=>assert(locked),ensureReportHeadersV140_:()=>{},getDataSheet_:()=>sheet,console:{log:x=>logs.push(x),warn:x=>logs.push(x)}});
 for(const p of ['DeviceV210.gs','SkuSourceV214.gs'])vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/'+p,'utf8'),ctx);
 ctx.pfd214PurgeOne_=(a,id,v,t,automatic)=>{assert(locked);assert(automatic);assert.equal(a.uid,'server');calls.push(id);return {deleted:true};};
 return {ctx,props,ranges,calls,rows,logs,time:t=>{now=Date.parse(t)},advance:ms=>{now+=ms},run:()=>ctx.pfdV214TrashMaintenance(),locked:()=>locked};
}
test('daily ICT window, narrow scan, five eligible reports, duplicate skipped',()=>{
 const f=fixture();f.time('2026-12-15T10:10:00Z');assert.equal(f.run().skipped,true);assert.equal(f.ranges.length,0);
 f.time('2026-12-15T20:10:00Z');assert.equal(f.run().processed,5);assert.deepEqual(f.ranges[0],[2,22,8,10]);assert.equal(f.calls.length,5);assert(!f.locked());
 f.time('2026-12-15T21:10:00Z');assert.equal(f.run().skipped,true);assert.equal(f.calls.length,5);assert.equal(JSON.parse(f.props.get(key)).status,'OK');
});
test('one later hourly retry, sanitized error',()=>{
 const f=fixture();f.ctx.pfd214PurgeOne_=()=>{throw Error('private synthetic error');};
 assert.equal(f.run().failed,5);assert.equal(f.run().skipped,true);
 f.time('2026-12-15T21:10:00Z');assert.equal(f.run().failed,5);assert.equal(f.run().skipped,true);
 assert.equal(JSON.parse(f.props.get(key)).attempts,2);assert(!f.logs.join(' ').includes('private synthetic error'));
});
test('soft budget prevents starting further purges',()=>{
 const f=fixture();f.ctx.pfd214PurgeOne_=()=>{f.advance(181000);return {deleted:true};};
 const r=f.run();assert.equal(r.processed,1);assert.equal(r.deferred,4);assert.equal(JSON.parse(f.props.get(key)).status,'RETRY');assert(!f.locked());
});
test('interrupted run retries in later slot only',()=>{
 const f=fixture();f.props.set(key,JSON.stringify({day:'2026-12-16',slot:Math.floor(Date.parse('2026-12-15T20:10:00Z')/3600000),attempts:1,status:'RUNNING'}));
 assert.equal(f.run().skipped,true);f.time('2026-12-15T21:10:00Z');assert.equal(f.run().processed,5);
});
test('approved SKU sync never invokes purge',()=>{
 const f=fixture();f.ctx.deviceV210AssertApproved_=()=>{};f.ctx.pfdV214SkuMaintenance=()=>({status:'OK'});let called=0;f.ctx.pfd214TrashIfDue_=()=>{called++;};f.ctx.rustSyncPagesV2_=()=>({ok:true});assert.equal(f.ctx.pfd214ApprovedProductMaintenance_({}, {products_after:0},false).ok,true);assert.equal(called,0);
});
test('restored candidates are skipped',()=>{
 const f=fixture();f.ctx.pfd214PurgeOne_=()=>({conflict:true,reason:'NOT_CURRENT_TRASH'});const r=f.run();assert.equal(r.failed,0);assert.equal(r.skipped,5);assert.equal(JSON.parse(f.props.get(key)).status,'OK');
});
