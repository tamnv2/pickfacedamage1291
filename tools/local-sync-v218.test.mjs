import test from 'node:test';import assert from 'node:assert/strict';import vm from 'node:vm';import fs from 'node:fs';
const source=fs.readFileSync('apps-script/GoogleGateway/LocalSyncV218.gs','utf8');
function fixture(){
 const rows=[['header']],props=new Map([['REPORT_CHANGE_SEQ_V140','1']]),reads=[];
 const sheet={getLastRow:()=>rows.length,getRange:(start,col,n=1,w=1)=>({getValue:()=>rows[start-1][col-1],getValues:()=>{reads.push(n);return rows.slice(start-1,start-1+n).map(r=>r.slice(col-1,col-1+w))}})};
 let owner=true,approved=true;const c=vm.createContext({PropertiesService:{getScriptProperties:()=>({getProperty:k=>props.get(k)??null})},getOrCreateSheetV140_:()=>sheet,AUDIT_HEADERS_V140:Array(9),pfd217AuditRow_:r=>({event_id:r[0],server_time:r[1]}),pfd214RetentionDays_:()=>30,deviceV210Trash_:p=>{reads.push('trash');return {rows:p.after_row===1?[{report:{report_id:'a'}}]:[{report:{report_id:'b'}}],has_more:p.after_row===1,next_after_row:2}},deviceV210Auth_:d=>d,deviceV210AssertApproved_:d=>{if(!approved||!d.approved)throw Error('DEVICE_REVOKED')},deviceV210Read_:()=>({approved,ever_owner:owner}),verifyFixedResources_:()=>{},pfdV214SkuMaintenance:()=>{},pfd214TrashIfDue_:()=>{},rustSyncPagesV2_:()=>({products:{changes:[]},reports:{changes:[]}}),withGatewayLockV2_:f=>f()});vm.runInContext(source,c);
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

test('log archive continuation can be retried and cannot cross device scope',()=>{
 const files=Array.from({length:41},(_,i)=>({getId:()=>String(i),getName:()=>`log-${i}.txt`,getSize:()=>4,getMimeType:()=>'text/plain',getLastUpdated:()=>new Date(1000),getBlob:()=>({getBytes:()=>[1,2,3,4],getDataAsString:()=>'log'})}));
 const iter=i=>({hasNext:()=>i<files.length,next:()=>files[i++],getContinuationToken:()=>String(i)});
 const cache=new Map();let seq=0,owner=true,approved=true;
 const c=vm.createContext({CFG:{LOG_FOLDER_ID:'logs',ROOT_FOLDER_ID:'root'},deviceV210Auth_:d=>d,deviceV210AssertApproved_:()=>{if(!approved)throw Error('DEVICE_REVOKED')},deviceV213RequireHistory_:()=>{if(!owner)throw Error('OWNER_HISTORY_REQUIRED')},deviceV210Read_:()=>({ever_owner:owner}),verifyFixedResources_:()=>{},assertHasParent_:()=>{},CacheService:{getScriptCache:()=>({get:k=>cache.get(k),put:(k,v)=>cache.set(k,v)})},DriveApp:{getFolderById:id=>{assert.equal(id,'logs');return {searchFiles:()=>iter(0)}},continueFileIterator:t=>iter(Number(t))},sanitizeLogV140_:t=>t,Utilities:{getUuid:()=>String(++seq).padStart(36,'0'),newBlob:t=>t,gzip:()=>({getBytes:()=>[1]}),base64Encode:()=> 'AQ=='}});
 vm.runInContext(source,c);let a=c.pfd218LogPage_({device_id:'a'},{since:0});assert.equal(a.entries.length,40);assert.equal(a.has_more,true);
 let b=c.pfd218LogPage_({device_id:'a'},{since:0,cursor:a.cursor});assert.equal(b.entries.length,1);assert.equal(b.entries[0].id,'40');assert.equal(b.has_more,false);
 assert.equal(c.pfd218LogPage_({device_id:'a'},{since:0,cursor:a.cursor}).entries[0].id,'40');
 assert.equal(c.pfd218LogPage_({device_id:'b'},{since:0,cursor:a.cursor}).restart,true);
 owner=false;assert.throws(()=>c.pfd218LogPage_({device_id:'a'},{since:0}),/OWNER_HISTORY_REQUIRED/);
});
test('hourly usage upserts a single technical row and never writes business audit',()=>{
 const rows=[['header']],props=new Map();let seq=0;
 const sheet={getLastRow:()=>rows.length,appendRow:r=>rows.push(r),getRange:(start,col,n,w)=>({getValues:()=>rows.slice(start-1,start-1+n).map(r=>r.slice(col-1,col-1+w)),setValues:r=>{rows[start-1]=r[0]}})};
 const c=vm.createContext({deviceV210Auth_:d=>({uid:d.device_id}),deviceV210AssertApproved_:()=>{},verifyFixedResources_:()=>{},withGatewayLockV2_:f=>f(),AUDIT_HEADERS_V140:Array(9),getOrCreateSheetV140_:name=>{assert.equal(name,'UsageSnapshots218');return sheet},Utilities:{formatDate:()=> '2026-12-06-21',getUuid:()=>String(++seq)},PropertiesService:{getScriptProperties:()=>({getProperty:k=>props.get(k),setProperty:(k,v)=>props.set(k,v)})},SpreadsheetApp:{flush:()=>{}},pfd217AuditRow_:r=>({event_id:r[0],details:JSON.parse(r[8])})});
 vm.runInContext(source,c);const d={device_id:'a'},snapshot={schema:1,app_version:'2.1.8',hour:'2026-12-06-21',hour_metrics:{requests:3},gauges:{local_ram_bytes:100}};
 assert.equal(c.pfd218UsageUpsert_(d,{snapshot}).stored,true);snapshot.hour_metrics.requests=5;c.pfd218UsageUpsert_(d,{snapshot});assert.equal(rows.length,2);
 let v=c.pfd218UsageView_({});assert.equal(v.entries[0].details.hour_metrics.requests,5);assert.equal(c.pfd218UsageView_({if_version:v.version}).not_modified,true);
});

test('date scope retains change sequence and deletion markers; validates allowed intervals',()=>{const {c}=fixture(),now=Date.parse('2026-12-08T05:00:00Z'),old={change_seq:1,report:{created_at:'2026-01-01T00:00:00Z'}},recent={change_seq:2,report:{created_at:'2026-12-07T17:00:00Z'}};assert.equal(c.pfd223ScopeChange_(old,30,now).skip_cache,true);assert.equal(c.pfd223ScopeChange_(old,30,now).change_seq,1);assert.equal(c.pfd223ScopeChange_(recent,30,now).skip_cache,undefined);assert.equal(c.pfd223ScopeChange_({...old,deleted:true},30,now).deleted,true);assert.equal(c.pfd223ScopeChange_(old,0,now).report,old.report);assert.throws(()=>c.pfd223ReportDays_(31));});

test('re-expanding scope skips exact known sequences, retains unknown updates and rejects malformed ranges',()=>{const {c}=fixture();const known=c.pfd223Known_([[1,3],[7,8]]);const r={report:{created_at:'2026-01-01T00:00:00Z'}};assert.equal(c.pfd223ScopeChange_({...r,change_seq:2},0,Date.now(),known).skip_cache,true);assert.equal(c.pfd223ScopeChange_({...r,change_seq:4},0,Date.now(),known).skip_cache,undefined);assert.throws(()=>c.pfd223Known_([[1,3],[3,4]]));});

test('authenticated unchanged report-only v224 avoids Drive and Sheets reads',()=>{const f=fixture();let verified=0;f.c.requireReportReadPermissionV140_=()=>{};f.c.verifyFixedResources_=()=>verified++;const d={device_id:'pc',approved:true};const x=f.c.pfd218LocalSync_(d,{reports_after:1,delta_v224:true});assert.equal(x.reports.latest_seq,1);assert.equal(x.reports.changes.length,0);assert.equal(verified,0);f.c.pfd218LocalSync_(d,{reports_after:0,delta_v224:true});assert.equal(verified,1);f.approved(false);assert.throws(()=>f.c.pfd218LocalSync_(d,{reports_after:1,delta_v224:true}),/DEVICE_REVOKED/);});
