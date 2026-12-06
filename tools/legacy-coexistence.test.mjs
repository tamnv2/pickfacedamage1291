import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import fs from 'node:fs';
const src=fs.readFileSync('apps-script/GoogleGateway/Code.gs','utf8');
const fn=src.slice(src.indexOf('function pfdLegacySyncV213_'));
function fixture(old){
 let writes=[];let row=old?1:0;
 const context=vm.createContext({verifyFixedResources_:()=>{},ensureReportHeadersV140_:()=>{},getDataSheet_:()=>({getRange:()=>({getValues:()=>[old]})}),findReportRow_:()=>row,REPORT_HEADERS_V140:[],rowToChangeV140_:x=>x,findHardDeleteAuditV1410_:()=>false,syncReportV140_:(r,i)=>{writes.push({r,i});return {report_id:r.report_id}},});
 vm.runInContext(fn,context);
 return {run:(profile,report)=>context.pfdLegacySyncV213_({profile},{report,images:[]}),writes,context};
}
const id='1'.repeat(32),pc='pc-'+'a'.repeat(32),admin={username:'admin',role:'admin'},user={username:'worker',role:'user'};
const old={report:{report_id:id,version:3,created_by:pc,created_at:'2026-12-01',updated_by:pc},deleted:false,change_seq:8,fingerprint:'fp'};
test('old C# admin can edit a Rust-authored shared row with exact next revision; identity preserved',()=>{
 const f=fixture(old);f.run(admin,{report_id:id,version:4,sku:'10000001',created_by:pc,created_at:'forged',updated_by:pc});
 assert.equal(f.writes.length,1);assert.equal(f.writes[0].r.created_by,pc);assert.equal(f.writes[0].r.created_at,old.report.created_at);assert.equal(f.writes[0].r.updated_by,'admin');
});
test('legacy stale/gap/deleted conflicts prevent mutation and unauthorised edit',()=>{
 const f=fixture(old);for(const version of [1,2,5])assert.equal(f.run(admin,{report_id:id,version,sku:'10000001'}).conflict,true);
 assert.throws(()=>f.run(user,{report_id:id,version:4,sku:'10000001'}),/Không có quyền/);assert.equal(f.writes.length,0);
 const d=fixture({...old,deleted:true});assert.equal(d.run(admin,{report_id:id,version:4,sku:'10000001'}).conflict,true);assert.equal(d.writes.length,0);
});
test('legacy creates own reports with same contract, rejects forged device identity and hard-delete marker',()=>{
 const f=fixture(null);f.run(user,{report_id:id,version:1,sku:'10000001',created_by:'worker'});
 assert.equal(f.writes[0].r.created_by,'worker');
 assert.throws(()=>f.run(admin,{report_id:id,sku:'10000001',created_by:pc}),/giả danh/);
 assert.throws(()=>f.run(user,{report_id:id,sku:'10000001',created_by:'someone'}),/giả danh/);
 assert.throws(()=>f.run(admin,{report_id:id,sku:'__DELETED__'}),/xóa mềm/);
});
test('legacy same-version retries preserve remote authorship and hard-delete route maps only to soft deletion',()=>{
 const f=fixture(old);f.run(admin,{report_id:id,version:3,sku:'10000001',created_by:'admin',updated_by:'admin'});
 assert.equal(f.writes[0].r.updated_by,pc);
 const wrapper=fs.readFileSync('apps-script/GoogleGateway/HardDeleteV1410.gs','utf8');
 assert.match(wrapper,/action === 'hard_delete_reports'[\s\S]{0,400}pfdLegacySoftBatchV213_\(auth,payload\)/);
});

test('legacy deletion adapter uses deterministic idempotency key and preserves image deletion count',()=>{
 const f=fixture(old),calls=[];
 f.context.requireAdmin_=p=>{if(p.role!=='admin')throw Error('denied')};
 f.context.sha256TextV140_=()=> 'a'.repeat(64);
 f.context.deviceV210Soft_=(a,p,restore)=>{calls.push({a,p,restore});return {report_id:p.report_id,deleted:true}};
 const auth={uid:'uid-admin',profile:admin};
 const result=f.context.pfdLegacySoftBatchV213_(auth,{reports:[{report_id:id,version:3}]});
 assert.equal(result.deleted_reports,1);assert.equal(result.deleted_images,0);assert.equal(result.results[0].deleted,true);
 assert.equal(calls[0].p.expected_version,3);assert.equal(calls[0].p.confirmed,true);assert.equal(calls[0].restore,false);
 assert.throws(()=>f.context.pfdLegacySoftBatchV213_({uid:'u',profile:user},{reports:[{report_id:id,version:3}]}),/denied/);
});
