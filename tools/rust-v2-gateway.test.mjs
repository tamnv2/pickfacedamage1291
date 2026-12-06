import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import fs from 'node:fs';
const ctx=vm.createContext({Utilities:{base64Decode:s=>Array.from(Buffer.from(s,'base64'))},sha256BytesV140_:()=> 'hash'});
vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/RustCreateV2.gs','utf8'),ctx);
const auth={profile:{role:'user',username:'test-user',permissions:{damage_entry:true}}};
const report={report_id:'a'.repeat(32),sku:'10000001',occurred_date:'2026-12-04',hour:8,minute:10,shift:'Ca 1',location:'LTA 01.01',quantity:1,version:1,created_by:'spoof'};
const validate=(a=auth,r=report,images=[])=>ctx.rustV2Validate_(a,{report:r,images});
test('derive creator from authenticated profile',()=>assert.equal(validate().report.created_by,'test-user'));
test('no operator lease required',()=>assert.equal(validate({profile:{...auth.profile,username:'other'}}).report.created_by,'other'));
test('sync-only user cannot create',()=>assert.throws(()=>validate({profile:{role:'user',username:'u',permissions:{sync_google:true}}})));
test('reject mutation or tombstone',()=>{assert.throws(()=>validate(auth,{...report,version:2}));assert.throws(()=>validate(auth,{...report,deleted:true}));});
test('reject bad date, quantities, location formula',()=>{for(const r of [{...report,occurred_date:'2026-02-30'},{...report,quantity:0},{...report,quantity:1.5},{...report,location:'=1+1'}])assert.throws(()=>validate(auth,r));});
test('reject arbitrary Drive links',()=>assert.throws(()=>validate(auth,report,[{sequence:1,mime_type:'image/jpeg',drive_file_id:'x'}])));
test('reject invalid image bytes',()=>assert.throws(()=>validate(auth,report,[{sequence:1,mime_type:'image/jpeg',data_base64:'aGVsbG8=',sha256:'hash'}])));

function fakeBackend(){
 const state={locked:false,release:0,rows:new Map(),files:new Map(),createCount:0,failWrite:false,audits:new Set(),deleted:new Set(),duplicate:null};
 const context=vm.createContext({
  Utilities:{base64Decode:s=>Array.from(Buffer.from(s,'base64')),newBlob:(bytes,mime,name)=>({bytes,mime,name})},
  sha256BytesV140_:()=> 'hash',
  LockService:{getScriptLock:()=>({tryLock:()=>{if(state.locked)return false;state.locked=true;return true;},releaseLock:()=>{state.locked=false;state.release++;}})},
  verifyFixedResources_:()=>{},ensureReportHeadersV140_:()=>{},deviceV210AssertApproved_:()=>{},
  CFG:{IMAGE_FOLDER_ID:'test-folder',SPREADSHEET_ID:'test-sheet'},REPORT_HEADERS_V140:Array(30),
  getDataSheet_:()=>({getRange:(row)=>({getValues:()=>[Array.from(state.rows.values())[row-2]]})}),
  findReportRow_:(_s,id)=>{const i=Array.from(state.rows.keys()).indexOf(id);return i<0?0:i+2;},
  findHardDeleteAuditV1410_:id=>state.deleted.has(id),
  findFingerprintRowV140_:()=>state.duplicate,
  buildFingerprintV140_:(r,hashes)=>JSON.stringify([r.sku,r.occurred_date,r.hour,r.minute,r.shift,r.location,r.quantity,r.product_name,r.base_unit,[...hashes].sort()]),
  SpreadsheetApp:{openById:()=>({getSheetByName:()=>({getLastRow:()=>2,getRange:()=>({createTextFinder:()=>({matchEntireCell:()=>({findNext:()=>({getRow:()=>2})})}),getDisplayValues:()=>[['TEST SKU','EA']]})})})},
  DriveApp:{getFolderById:()=>({
   getFilesByName:name=>{const matches=state.files.has(name)?[state.files.get(name)]:[];return {hasNext:()=>matches.length>0,next:()=>matches.shift()};},
   createFile:blob=>{state.createCount++;const file={getId:()=>blob.name,getUrl:()=> 'https://drive.google.com/file/d/'+blob.name,getBlob:()=>({getBytes:()=>blob.bytes})};state.files.set(blob.name,file);return file;}
  })},
  assertHasParent_:()=>{},
  appendAuditV140_:(_a,p)=>state.audits.add(p.event_id),
  existingImagesResultV140_:row=>row[30],
  syncReportV140_:(r,images)=>{
   if(state.failWrite)throw Error('Injected failure');
   const row=Array(31).fill('');row[4]=r.sku;row[5]=r.product_name;row[8]=r.base_unit;row[16]=r.created_by;row[17]=1;row[20]=state.rows.size+1;row[22]=context.buildFingerprintV140_(r,images.map(i=>i.sha256));
   row[30]=images.map(i=>({sequence:i.sequence,file_id:i.drive_file_id,url:i.drive_link,sha256:i.sha256}));state.rows.set(r.report_id,row);
   return {report_id:r.report_id,change_seq:row[20],fingerprint:row[22],images:row[30]};
  }
 });
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/RustCreateV2.gs','utf8'),context);
 return {state,create:(a=auth,r=report,images=[])=>context.rustV2Create_(a,{report:r,images})};
}
const image=[{sequence:1,mime_type:'image/jpeg',data_base64:Buffer.from([255,216,255,217]).toString('base64'),sha256:'hash'}];
test('retry after Drive success and Sheet failure reuses image and releases lock',()=>{
 const {state,create}=fakeBackend();state.failWrite=true;assert.throws(()=>create(auth,report,image));assert.equal(state.createCount,1);assert.equal(state.locked,false);assert.equal(state.rows.size,0);
 state.failWrite=false;const r=create(auth,report,image);assert.equal(r.change_seq,1);assert.equal(state.createCount,1);assert.equal(state.rows.size,1);
 create(auth,report,image);assert.equal(state.createCount,1);assert.equal(state.audits.size,1);
});
test('same report ID cannot be overwritten by another user or changed payload',()=>{
 const {state,create}=fakeBackend();create();
 assert.throws(()=>create({profile:{...auth.profile,username:'other'}}));
 assert.throws(()=>create(auth,{...report,quantity:2}));assert.equal(state.rows.size,1);assert.equal(state.locked,false);
});
test('ten independent authorized accounts create separate rows',()=>{
 const {state,create}=fakeBackend();
 for(let i=0;i<10;i++)create({profile:{...auth.profile,username:'user'+i}},{...report,report_id:i.toString(16).padStart(32,'0'),location:'LTA 01.'+String(i).padStart(2,'0')});
 assert.equal(state.rows.size,10);assert.equal(state.audits.size,10);assert.equal(state.release,10);
});
test('duplicate detected before creating any image',()=>{
 const {state,create}=fakeBackend();state.duplicate={reportId:'old'};assert.equal(create(auth,report,image).duplicate,true);assert.equal(state.createCount,0);assert.equal(state.rows.size,0);
});
test('reject deleted IDs and busy lock',()=>{
 const {state,create}=fakeBackend();state.deleted.add(report.report_id);assert.throws(()=>create());assert.equal(state.locked,false);
 state.locked=true;assert.throws(()=>create());assert.equal(state.release,1);assert.equal(state.rows.size,0);
});

test('stable release metadata validates project asset and caches repeated requests',()=>{
 let n=0;const cache=new Map();const good={tag_name:'v1.4.33',draft:false,prerelease:false,assets:[{name:'PickfaceDamage1291-win-x64-v1.4.33.zip',size:100,browser_download_url:'https://github.com/tamnv2/pickfacedamage1291/releases/download/v1.4.33/PickfaceDamage1291-win-x64-v1.4.33.zip'}]};
 const c=vm.createContext({CacheService:{getScriptCache:()=>({get:k=>cache.get(k),put:(k,v)=>cache.set(k,v)})},UrlFetchApp:{fetch:()=>{n++;return{getResponseCode:()=>200,getContentText:()=>JSON.stringify(good)};}}});
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/ReleaseMetadataV1432.gs','utf8'),c);
 assert.equal(c.releaseMetadataV1432_().tag,'v1.4.33');assert.equal(c.releaseMetadataV1432_().tag,'v1.4.33');assert.equal(n,1);
 assert.throws(()=>c.validatedStableReleaseV1432_({...good,prerelease:true}));
 assert.throws(()=>c.validatedStableReleaseV1432_({...good,assets:[{...good.assets[0],browser_download_url:'https://other.invalid/asset.zip'}]}));
});

test('catalog commit plans only changed rows; retains unrelated SKU and rejects stale decisions',()=>{
 const c=vm.createContext({});
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/RustCatalogV2.gs','utf8'),c);
 const rows=[['10000001','A','EA','','','',5],['10000002','B','EA','','','',6]];
 const expected={change_seq:5,product_name:'A',base_unit:'EA'};
 const change={sku:'10000001',product_name:'New',base_unit:'EA',expected};
 const fresh={sku:'10000003',product_name:'C',base_unit:'EA',expected:null};
 const p=c.rustCatalogPlan_(rows,[change,fresh]);assert.equal(p.plan.length,2);assert.equal(p.plan[0].index,0);assert.equal(p.plan[1].index,-1);
 assert.equal(c.rustCatalogPlan_(rows,[{...change,expected:{...expected,change_seq:4}}]).conflicts.length,1);
 assert.equal(c.rustCatalogPlan_(rows,[{...change,product_name:'A',expected:null}]).plan.length,0);
 assert.throws(()=>c.rustCatalogPlan_(rows,[{...fresh,product_name:'=1+1'}]));
 assert.throws(()=>c.rustCatalogPlan_(rows,[fresh,fresh]));
 assert.equal(rows[1][1],'B');
});

test('edit checks ownership, view permissions and exact version; rejects malformed changes',()=>{
 const c=vm.createContext({});
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/RustEditV2.gs','utf8'),c);
 const owner={role:'user',username:'a',permissions:{view_reports:true}};
 const old={created_by:'A'};
 assert.doesNotThrow(()=>c.rustEditAuthorize_(owner,old));
 assert.throws(()=>c.rustEditAuthorize_({...owner,username:'b'},old));
 assert.throws(()=>c.rustEditAuthorize_({...owner,permissions:{damage_entry:true}},old));
 assert.doesNotThrow(()=>c.rustEditAuthorize_({role:'admin'},old));
 assert.equal(c.rustEditVersion_(2,1),false);assert.equal(c.rustEditVersion_(2,2),true);assert.throws(()=>c.rustEditVersion_(2,0));
 const p={operation_id:'b'.repeat(32),expected_version:2,report:{...report,location:'LTA 01.02'}};
 assert.equal(c.rustEditValidate_(p).location,'LTA 01.02');
 assert.throws(()=>c.rustEditValidate_({...p,report:{...p.report,location:'A01'}}));
 assert.throws(()=>c.rustEditValidate_({...p,report:{...p.report,quantity:0}}));
});

test('edit image plan uses only existing server-owned links and rejects duplicates',()=>{
 const c=vm.createContext({CFG:{IMAGE_FOLDER_ID:'folder'},DriveApp:{getFileById:()=>({})},assertHasParent_:()=>{}});
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/RustEditV2.gs','utf8'),c);
 const current={images:[{sequence:1,file_id:'existing',url:'https://drive.google.com/file/d/existing',sha256:'hash'}]};
 const plan=c.rustEditImages_(auth,report,current,{image_plan:[{retain_sequence:1}]});
 assert.equal(plan[0].drive_file_id,'existing');
 assert.throws(()=>c.rustEditImages_(auth,report,current,{image_plan:[{retain_sequence:1},{retain_sequence:1}]}));
 assert.throws(()=>c.rustEditImages_(auth,report,current,{image_plan:[{retain_sequence:2}]}));
 assert.throws(()=>c.rustEditImages_(auth,report,current,{image_plan:[{retain_sequence:1,file_id:'other'}]}));
 assert.equal(c.rustEditImages_(auth,report,current,{image_plan:[]}).length,0);
});

test('delete v2 requires admin, explicit confirmation and exact revision; no real mutations',()=>{
 let calls=0;const c=vm.createContext({requireAdmin_:p=>{if(p.role!=='admin')throw Error('forbidden');},LockService:{getScriptLock:()=>({tryLock:()=>true,releaseLock:()=>{}})},verifyFixedResources_:()=>{},getDataSheet_:()=>({getRange:()=>({getValues:()=>[Object.assign(Array(30).fill(''),{17:2})]})}),findReportRow_:()=>2,REPORT_HEADERS_V140:Array(30),hardDeleteReportsV1410_:()=>{calls++;return {results:[{report_id:report.report_id,deleted:true}]};}});
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/RustDeleteV2.gs','utf8'),c);
 const a={profile:{role:'admin'}},p={report_id:report.report_id,expected_version:2,confirmed:true};
 assert.throws(()=>c.rustDeleteReportV2_(auth,p));assert.throws(()=>c.rustDeleteReportV2_(a,{...p,confirmed:false}));
 assert.equal(c.rustDeleteReportV2_(a,{...p,expected_version:3}).conflict,true);assert.equal(calls,0);
 assert.equal(c.rustDeleteReportV2_(a,p).deleted,true);assert.equal(calls,1);
});

test('new create preserves local entry date for delayed sync',()=>{
 const p={...report,location:'LTA 01.02',created_at:'2026-01-01T01:00:00+07:00'};
 assert.equal(validate(auth,p).report.created_at,'2025-12-31T18:00:00.000Z');
 assert.throws(()=>validate(auth,{...p,created_at:'invalid'}));
});
test('edit retry confirms exact outcome without overwriting later revision',()=>{
 const c=vm.createContext({});vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/RustEditV2.gs','utf8'),c);
 const hash='a'.repeat(64),input={...report,location:'LTA 01.02'},old={...input,version:2,updated_by:'test-user'},current={report:old,images:[{sequence:1,sha256:hash}]},p={expected_version:1,image_plan:[{retain_sequence:1,retain_sha256:hash}]};
 assert.equal(c.rustEditMatchesRetry_(auth,input,current,p),true);
 assert.equal(c.rustEditMatchesRetry_(auth,input,{...current,report:{...old,version:3}},p),false);
 assert.equal(c.rustEditMatchesRetry_(auth,input,current,{...p,image_plan:[{retain_sequence:1,retain_sha256:'b'.repeat(64)}]}),false);
});

test('raw WebP and HEIC signatures supported without re-encoding',()=>{
 assert.equal(ctx.rustImageSignature_('image/webp',Array.from(Buffer.from('RIFF1234WEBP'))),true);
 assert.equal(ctx.rustImageSignature_('image/heic',Array.from(Buffer.from('0000ftypheic'))),true);
 assert.equal(ctx.rustImageSignature_('image/heic',Array.from(Buffer.from('0000ftypmp42'))),false);
 assert.equal(ctx.rustImageExtension_('image/heic'),'.heic');
});

test('shared snapshot lock releases even on failure and rejects client forged server deletion audit',()=>{let locked=false,releases=0;const c=vm.createContext({LockService:{getScriptLock:()=>({tryLock:()=>{if(locked)return false;locked=true;return true},releaseLock:()=>{locked=false;releases++}})}});vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/HardDeleteV1410.gs','utf8'),c);assert.equal(c.withGatewayLockV2_(()=>42),42);assert.throws(()=>c.withGatewayLockV2_(()=>{throw Error('read failed')}));assert.equal(locked,false);assert.equal(releases,2);locked=true;assert.throws(()=>c.withGatewayLockV2_(()=>0));for(const action of ['DAMAGE_REPORT_HARD_DELETED','DAMAGE_REPORT_HARD_DELETE_PARTIAL','AUDIT_LOGS_DELETED'])assert.throws(()=>c.requireClientAuditEventV2_({action}));assert.doesNotThrow(()=>c.requireClientAuditEventV2_({action:'LOGIN_SUCCESS'}));});

test('report-only base override validation, preserves historical unit without catalog write',()=>{
 assert.equal(ctx.rustBaseOverrideV2_(undefined),null);
 assert.equal(ctx.rustBaseOverrideV2_('EA'),'EA');
 for(const x of ['', '=1',' EA','A\nB',123])assert.throws(()=>ctx.rustBaseOverrideV2_(x));
 assert.equal(ctx.rustEffectiveBaseV2_('EA',null,null),'EA');
 assert.equal(ctx.rustEffectiveBaseV2_('EA','BOX','BOX'),'BOX');
});

test('combined sync avoids unchanged sheet scans and enforces report read permission',()=>{
 let reads=0;
 const c=vm.createContext({pfd214SkuMeta_:()=>({status:'NOT_CONNECTED'}),PropertiesService:{getScriptProperties:()=>({getProperty:k=>k.startsWith('PRODUCT')?'5':'8'})},requireReportReadPermissionV140_:p=>{if(!p.permissions?.view_reports)throw Error('denied')},pullProductsV140_:()=>{reads++;return {changes:[{change_seq:5}],has_more:false}},pullReportChangesV1410_:()=>{reads++;return {changes:[{change_seq:8}],has_more:false}}});
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/HardDeleteV1410.gs','utf8'),c);
 const a={profile:{permissions:{view_reports:true}}};
 const both=c.rustSyncPagesV2_(a,{products_after:5,reports_after:8});assert.equal(both.reports.changes.length,0);assert.equal(both.sku_source.status,'NOT_CONNECTED');assert.equal(reads,0);
 assert.equal(c.rustSyncPagesV2_(a,{products_after:3,reports_after:8}).products.changes.length,1);assert.equal(reads,1);
 assert.throws(()=>c.rustSyncPagesV2_({profile:{}},{reports_after:8}));assert.throws(()=>c.rustSyncPagesV2_(a,{products_after:-1}));
});

test('device report requires photo before creating rows',()=>{const {state,create}=fakeBackend();const device={...auth,device_id:'pc-'+ 'a'.repeat(32)};assert.throws(()=>create(device,report,[]),/tối thiểu 1 ảnh/);assert.equal(state.rows.size,0);assert.equal(state.createCount,0);assert.equal(create(device,report,image).change_seq,1);assert.equal(state.rows.size,1);});
