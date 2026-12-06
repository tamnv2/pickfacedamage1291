import test from 'node:test';import assert from 'node:assert/strict';import vm from 'node:vm';import fs from 'node:fs';
const source=fs.readFileSync('apps-script/GoogleGateway/LocalSyncV218.gs','utf8');
function fixture(){
 const rows=[['header']],props=new Map([['REPORT_CHANGE_SEQ_V140','1']]),reads=[];
 const sheet={getLastRow:()=>rows.length,getRange:(start,col,n=1,w=1)=>({getValue:()=>rows[start-1][col-1],getValues:()=>{reads.push(n);return rows.slice(start-1,start-1+n).map(r=>r.slice(col-1,col-1+w))}})};
 let owner=true,approved=true;const c=vm.createContext({PropertiesService:{getScriptProperties:()=>({getProperty:k=>props.get(k)??null})},getOrCreateSheetV140_:()=>sheet,AUDIT_HEADERS_V140:Array(9),pfd217AuditRow_:r=>({event_id:r[0],server_time:r[1]}),pfd214RetentionDays_:()=>30,deviceV210Trash_:p=>{reads.push('trash');return {rows:p.after_row===1?[{report:{report_id:'a'}}]:[{report:{report_id:'b'}}],has_more:p.after_row===1,next_after_row:2}},deviceV210Auth_:d=>d,deviceV210AssertApproved_:d=>{if(!d.approved)throw Error('DEVICE_REVOKED')},deviceV210Read_:()=>({approved,ever_owner:owner}),verifyFixedResources_:()=>{},pfdV214SkuMaintenance:()=>{},pfd214TrashIfDue_:()=>{},rustSyncPagesV2_:()=>({products:{changes:[]},reports:{changes:[]}}),withGatewayLockV2_:f=>f()});vm.runInContext(source,c);
 return {c,rows,props,reads,add:n=>rows.push(['id'+n,n]),owner:v=>owner=v,approved:v=>approved=v};
}
test('audit full bootstrap then only append, no lost same timestamps, reset on generation change',()=>{
 const f=fixture();for(let n=1;n<=405;n++)f.add(n);
 let a=f.c.pfd218AuditPage_({});assert.equal(a.reset,true);assert.equal(a.entries.length,200);assert.equal(a.next_row,201);assert.equal(a.has_more,true);
 let b=f.c.pfd218AuditPage_({generation:a.generation,after_row:a.next_row,tail:a.tail});assert.equal(b.reset,false);assert.equal(b.entries[0].event_id,'id201');
 let c=f.c.pfd218AuditPage_({generation:b.generation,after_row:b.next_row,tail:b.tail});assert.equal(c.entries.length,5);assert.equal(c.has_more,false);
 let d=f.c.pfd218AuditPage_({generation:c.generation,after_row:c.next_row,tail:c.tail});assert.equal(d.entries.length,0);
 f.add(406);d=f.c.pfd218AuditPage_({generation:c.generation,after_row:c.next_row,tail:c.tail});assert.equal(d.entries.length,1);
 f.props.set('PFD217_AUDIT_RESET','new');f.rows.splice(2,1);assert.equal(f.c.pfd218AuditPage_({generation:d.generation,after_row:d.next_row,tail:d.tail}).reset,true);
});
test('trash full and unchanged without reads; owner history gated independently',()=>{
 const f=fixture();const a=f.c.pfd218TrashAll_({});assert.equal(a.rows.length,2);assert.equal(f.reads.length,2);
 assert.equal(f.c.pfd218TrashAll_({if_version:a.version}).not_modified,true);assert.equal(f.reads.length,2);
 f.owner(false);const x=f.c.pfd218LocalSync_({device_id:'pc',approved:true},{audit:{},reports_after:0});assert.equal(x.ever_owner,false);assert.equal(x.audit,undefined);
 f.approved(false);assert.throws(()=>f.c.pfd218LocalSync_({device_id:'pc',approved:true},{audit:{}}),/DEVICE_REVOKED/);
});
