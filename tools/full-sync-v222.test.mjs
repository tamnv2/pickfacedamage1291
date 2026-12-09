import test from 'node:test';import assert from 'node:assert/strict';import vm from 'node:vm';import fs from 'node:fs';import crypto from 'node:crypto';
const source=fs.readFileSync('apps-script/GoogleGateway/FullSyncV222.gs','utf8');
function fixture(){
 let approved=true,owner=true,reads=[];const props=new Map([['REPORT_CHANGE_SEQ_V140','4']]);
 const reports=[{report:{report_id:'a',sku:'10000001'},change_seq:2,images:[{file_id:'a',sha256:'a'.repeat(64)}]},{report:{report_id:'b',sku:'10000002'},change_seq:4,deleted:true,images:[{file_id:'b',sha256:''},{file_id:'missing',sha256:''}]}];
 const sheet=rows=>({getLastRow:()=>rows.length+1,getRange:()=>({getValues:()=>rows})});
 const ctx=vm.createContext({sha256TextV140_:v=>crypto.createHash('sha256').update(v).digest('hex'),CFG:{ROOT_FOLDER_ID:'root',IMAGE_FOLDER_ID:'images',LOG_FOLDER_ID:'logs',SPREADSHEET_ID:'sheet'},deviceV210Auth_:d=>d,deviceV210AssertApproved_:()=>{if(!approved)throw Error('DEVICE_REVOKED')},deviceV210Read_:()=>({ever_owner:owner}),deviceV213RequireHistory_:()=>{if(!owner)throw Error('OWNER_HISTORY_REQUIRED')},verifyFixedResources_:()=>{},requireReportReadPermissionV140_:()=>{},withGatewayLockV2_:f=>f(),SpreadsheetApp:{openById:id=>{assert.equal(id,'sheet');return {getSheetByName:n=>sheet(n==='SKU_Catalog'?[['10000001','a','PCS','','','',3]]:n==='AuditHistory'?[['audit1']]:[])}}},getDataSheet_:()=>sheet(reports.map(r=>[r.report.report_id,r])),REPORT_HEADERS_V140:Array(32),PRODUCT_HEADERS_V140:Array(7),AUDIT_HEADERS_V140:Array(9),rowToChangeV140_:r=>r[1],asIsoV140_:v=>v,hardDeleteAuditChangesV1410_:()=>[],pfd214RetentionDays_:()=>30,pfd217AuditRow_:r=>({event_id:r[0]}),PropertiesService:{getScriptProperties:()=>({getProperty:k=>props.get(k)??null})},Utilities:{newBlob:s=>({getBytes:()=>Buffer.from(s)})},DriveApp:{getFolderById:id=>{assert.ok(['images','logs'].includes(id));return id}},assertHasParent_:(id,root)=>{assert.equal(root,'root');assert.ok(['images','logs'].includes(id))},ScriptApp:{getOAuthToken:()=> 'mock'},UrlFetchApp:{fetch:url=>{const q=new URL(url).searchParams.get('q');reads.push(q);assert.ok(q==="'images' in parents and trashed = false"||q==="'logs' in parents and trashed = false");const files=(q.includes('images')?[{id:'a',size:'12'},{id:'b',size:'34'},{id:'unreferenced',size:'50'}]:[{id:'log1',size:'100',mimeType:'text/plain'}]).map(f=>({...f,modifiedTime:'2026-12-07T00:00:00Z'}));return {getResponseCode:()=>200,getContentText:()=>JSON.stringify({files})}}}});
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/LocalSyncV218.gs','utf8'),ctx);vm.runInContext(source,ctx);return {ctx,reads,owner:v=>owner=v,approved:v=>approved=v};
}
test('preflight excludes existing cursor data, counts referenced images including trash, and hides owner history',()=>{const f=fixture();const p={products_after:3,reports_after:2,trash_version:'4:30:0',include_owner:false};const r=f.ctx.pfd222Preflight_({device_id:'pc'},p);assert.equal(r.data.products.bytes,0);assert.equal(r.data.reports.count,1);assert.equal(r.data.trash.bytes,0);assert.equal(r.images.length,2);assert.equal(r.missing_images,1);assert.equal(r.logs.length,0);assert.equal(f.reads.length,1);assert.equal(r.images[0].size,12);assert.ok(!JSON.stringify(r).includes('unreferenced'));});
test('preflight enforces approval and owner history authorization',()=>{const f=fixture();const p={products_after:0,reports_after:0,include_owner:true};assert.equal(f.ctx.pfd222Preflight_({device_id:'pc'},p).logs.length,1);f.owner(false);assert.equal(f.ctx.pfd222Preflight_({device_id:'pc'},p).logs.length,0);f.approved(false);assert.throws(()=>f.ctx.pfd222Preflight_({device_id:'pc'},p),/DEVICE_REVOKED/);});

test('v227 source digest detects direct edits and snapshot remains scoped, authorized and version bound',()=>{
 const f=fixture(),p={products_after:3,reports_after:4,trash_version:'4:30:0',include_owner:false,verify_source_v227:true,report_days:0};
 const r=f.ctx.pfd222Preflight_({device_id:'pc'},p),state=r.report_state;
 assert.equal(state.count,1);assert.equal(state.cursor,4);assert.match(state.digest,/^[a-f0-9]{64}$/);
 const snapshot={report_days:0,offset:0,expected_cursor:state.cursor,expected_digest:state.digest};
 const page=f.ctx.pfd227ReportSnapshot_({device_id:'pc'},snapshot);
 assert.equal(page.rows.length,1);assert.equal(page.rows[0].report.report_id,'a');assert.equal(page.has_more,false);
 assert.throws(()=>f.ctx.pfd227ReportSnapshot_({device_id:'pc'},{...snapshot,expected_cursor:3}),/REPORT_SNAPSHOT_CHANGED/);
 assert.throws(()=>f.ctx.pfd227ReportSnapshot_({device_id:'pc'},{...snapshot,expected_digest:'0'.repeat(64)}),/REPORT_SNAPSHOT_CHANGED/);
 const changed=f.ctx.pfd227ReportState_([{report:{report_id:'a',sku:'edited'},images:[],change_seq:4}],[],0,Date.now(),'4');
 assert.notEqual(changed.state.digest,state.digest);
 assert.throws(()=>f.ctx.pfd227ReportState_([{report:{report_id:'a'},images:[],change_seq:5}],[],0,Date.now(),'4'),/REPORT_SOURCE_COUNTER_INCONSISTENT/);
 f.approved(false);assert.throws(()=>f.ctx.pfd227ReportSnapshot_({device_id:'pc'},snapshot),/DEVICE_REVOKED/);
});
test('v227 canonical cross-language fixture',()=>{
 const f=fixture(),r={report_id:'a',sku:'10000001',quantity:3,version:2,product_name:'Hàng mẫu'};
 const im=[{sequence:1,file_id:'x',sha256:'a'.repeat(64),url:'https://example.invalid/x'}];
 const canonical=[['a','','','','','10000001','Hàng mẫu','','3','','','','2','',''],[['1','https://example.invalid/x','x','a'.repeat(64)]]];
 assert.equal(JSON.stringify(f.ctx.pfd227ReportCanonical_(r,im)),JSON.stringify(canonical));
});
