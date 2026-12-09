import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import fs from 'node:fs';
import crypto from 'node:crypto';
function fake(source=fs.readFileSync('apps-script/GoogleGateway/DeviceV210.gs','utf8')){
 const props=new Map(),audit=[],calls=[];
 let lock=false;
 const c=vm.createContext({PropertiesService:{getScriptProperties:()=>({getProperty:k=>props.get(k)??null,setProperty:(k,v)=>props.set(k,v),deleteProperty:k=>props.delete(k),getKeys:()=>[...props.keys()]})},
  sha256TextV140_:v=>crypto.createHash('sha256').update(v).digest('hex'),
  normalizeUsername_:v=>v.trim().toLowerCase(),
  loginByUsername_:(u,p)=>{if(u!=='admin'||p!=='synthetic-test')throw Error('bad');return {id_token:'test'};},
  authenticateFirebase_:()=>({uid:'synthetic-owner',profile:{username:'admin',role:'admin'}}),
  withGatewayLockV2_:f=>{assert.equal(lock,false);lock=true;try{return f()}finally{lock=false}},
  verifyFixedResources_:()=>{},appendAuditV140_:(a,p)=>audit.push({a,p}),
  Utilities:{getUuid:()=>crypto.randomUUID()},
  rustV2Create_:(a,p)=>{calls.push({a,p});return {created_by:a.uid}},
  rustEditReportV2_:(a,p)=>{calls.push({a,p});return {updated_by:a.uid}},
  rustCommitCatalogV2_:(a,p)=>{calls.push({a,p});return {updated_by:a.uid}},
 });
 vm.runInContext(source,c);
 const a={device_id:'pc-'+'a'.repeat(32),secret:'b'.repeat(64)},b={device_id:'pc-'+'c'.repeat(32),secret:'d'.repeat(64)},nonce='e'.repeat(64);
 const run=(device,operation,payload={})=>c.deviceV210Dispatch_({device,operation,payload});
 const elevate=()=>run(a,'owner_start',{username:'admin',password:'synthetic-test',session_nonce:nonce});
 const set=(target,status)=>run(a,'device_set_status',{owner_nonce:nonce,target_id:target.device_id,status,confirmed:true});
 return {c,props,audit,calls,a,b,nonce,run,elevate,set};
}
test('automatic ID enrollment is pending and idempotent; impostor denied',()=>{
 const f=fake();assert.equal(f.run(f.a,'enroll').status,'pending');assert.equal(f.run(f.a,'enroll').status,'pending');
 assert.throws(()=>f.run({...f.a,secret:'0'.repeat(64)},'enroll'),/DEVICE_INVALID/);
 assert.throws(()=>f.run(f.a,'rust_create_report_v2'),/DEVICE_PENDING/);
 const row=JSON.parse(f.props.get('PFD210_DEVICE_'+f.a.device_id));assert.notEqual(row.digest,f.a.secret);assert.equal(row.digest.length,64);
});
test('temporary owner session can approve devices; no permanent owner flag',()=>{
 const f=fake();f.run(f.a,'enroll');f.run(f.b,'enroll');
 assert.throws(()=>f.set(f.b,'approved'),/OWNER_REQUIRED/);
 assert.throws(()=>f.run(f.a,'owner_start',{username:'other',password:'synthetic-test',session_nonce:f.nonce}),/OWNER_DENIED/);
 f.elevate();f.set(f.a,'approved');f.set(f.b,'approved');
 assert.equal(f.run(f.b,'status').status,'approved');
 assert.equal(f.run(f.a,'devices_list',{owner_nonce:f.nonce}).devices.length,2);
 const row=JSON.parse(f.props.get('PFD210_DEVICE_'+f.a.device_id));assert.equal(row.role,undefined);
 f.run(f.a,'owner_end',{owner_nonce:f.nonce});assert.throws(()=>f.set(f.b,'revoked'),/OWNER_REQUIRED/);
});
test('approved devices share business, never inherit account, hard-delete or admin API',()=>{
 const f=fake();f.run(f.a,'enroll');f.run(f.b,'enroll');f.elevate();f.set(f.a,'approved');f.set(f.b,'approved');
 assert.equal(f.run(f.a,'rust_create_report_v2',{created_by:'fake'}).created_by,f.a.device_id);
 assert.equal(f.run(f.b,'rust_edit_report_v2',{created_by:f.a.device_id}).updated_by,f.b.device_id);
 assert.equal(f.run(f.b,'rust_commit_catalog_v2').updated_by,f.b.device_id);
 for(const op of ['hard_delete_reports','rust_delete_report_v2','rtdb_proxy','delete_audit_range','firebase_admin_create_user','change_own_email'])assert.throws(()=>f.run(f.b,op),/DEVICE_OPERATION_DENIED/);
 assert.equal(f.calls[1].a.profile.role,'user');assert.equal(f.calls[1].a.profile.device_verified,true);
 f.set(f.b,'revoked');assert.throws(()=>f.run(f.b,'status'),/DEVICE_REVOKED/);assert.throws(()=>f.run(f.b,'rust_edit_report_v2'),/DEVICE_REVOKED/);
});
test('expired owner grant cannot manage and no device secret appears in list',()=>{
 const f=fake();f.run(f.a,'enroll');f.elevate();const k='PFD210_OWNER_SESSION_'+f.a.device_id;
 assert(!JSON.stringify(f.run(f.a,'devices_list',{owner_nonce:f.nonce})).includes(f.a.secret));
 const s=JSON.parse(f.props.get(k));s.expires=0;f.props.set(k,JSON.stringify(s));
 assert.throws(()=>f.run(f.a,'devices_list',{owner_nonce:f.nonce}),/OWNER_EXPIRED/);
});
test('soft deletion rejects invalid operation and unconfirmed request before touching storage',()=>{
 const f=fake();f.run(f.a,'enroll');f.elevate();f.set(f.a,'approved');
 assert.throws(()=>f.run(f.a,'soft_delete',{report_id:'a'.repeat(32),operation_id:'b'.repeat(32),expected_version:1,confirmed:false}),/REPORT_CONFIRM_REQUIRED/);
});

test('soft delete and restore preserve image and original creator; stale version and lost receipt retry',()=>{
 const f=fake();f.run(f.a,'enroll');f.run(f.b,'enroll');f.elevate();f.set(f.a,'approved');f.set(f.b,'approved');
 const id='1'.repeat(32),row=Array(32).fill('');row[0]=id;row[4]='10000001';row[7]=3;row[9]='synthetic-image';row[16]='legacy-user';row[17]=1;row[20]=5;row[22]='synthetic-fingerprint';row[23]='image-hash';
 let seq=5,fail=false,failWrite=false,events=new Map();
 f.c.REPORT_HEADERS_V140=Array(32);f.c.ensureReportHeadersV140_=()=>{};
 f.c.getDataSheet_=()=>({getRange:()=>({getValues:()=>[row.slice()],setValues:v=>{if(failWrite){failWrite=false;throw Error('lost write')}row.splice(0,row.length,...v[0])}}),getLastRow:()=>2});
 f.c.findReportRow_=(_s,i)=>i===id?2:0;
 f.c.rowToChangeV140_=r=>({change_seq:r[20],deleted:r[21]===true,deleted_at:r[28],deleted_by:r[29],fingerprint:r[22],report:{report_id:r[0],sku:r[4],quantity:r[7],created_by:r[16],version:r[17],updated_at:r[18],updated_by:r[19]},images:[{sequence:1,url:r[9],sha256:r[23]}]});
 f.c.nextCounterV140_=()=>++seq;f.c.getCounterV140_=()=>seq;f.c.findFingerprintRowV140_=()=>null;f.c.SpreadsheetApp={flush(){}};
 f.c.deviceV210FindAudit_=id=>events.get(id)||null;
 f.c.deviceV210Audit_=(a,id,action,details)=>{if(fail&&action==='DAMAGE_REPORT_SOFT_DELETED'){fail=false;throw Error('lost audit acknowledgement')}events.set(id,{uid:a.uid,action,details});};
 const del={report_id:id,operation_id:'2'.repeat(32),expected_version:1,confirmed:true};fail=true;
 assert.throws(()=>f.run(f.a,'soft_delete',del),/lost audit/);assert.equal(row[21],true);const expiry=row[30];assert(Date.parse(expiry)>Date.now()+29*86400000);f.props.set('PFD214_TRASH_RETENTION_DAYS','7');
 assert.equal(f.run(f.a,'soft_delete',del).version,2);assert.equal(row[30],expiry);assert.equal(row[9],'synthetic-image');assert.equal(row[16],'legacy-user');
 assert.equal(f.run(f.b,'restore',{...del,operation_id:'3'.repeat(32)}).conflict,true);
 const restore={...del,operation_id:'4'.repeat(32),expected_version:2};assert.equal(f.run(f.b,'restore',restore).restored,true);
 assert.equal(row[21],false);assert.equal(row[30],'');assert.equal(row[17],3);assert.equal(row[7],3);assert.equal(row[16],'legacy-user');assert.equal(row[19],f.b.device_id);assert.equal(row[9],'synthetic-image');
 const del2={...del,operation_id:'5'.repeat(32),expected_version:3};failWrite=true;assert.throws(()=>f.run(f.a,'soft_delete',del2),/lost write/);seq++;fail=true;assert.throws(()=>f.run(f.a,'soft_delete',del2),/lost audit/);assert.equal(f.run(f.a,'soft_delete',del2).change_seq,seq);assert.equal(row[17],4);assert.equal(row[9],'synthetic-image');
});
test('legacy Firebase profile cannot self-assert device_verified',()=>{
 const c=vm.createContext({});vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/RustEditV2.gs','utf8'),c);
 const profile={role:'user',username:'legacy',device_verified:true,permissions:{view_reports:true}};
 assert.throws(()=>c.rustEditAuthorize_(profile,{created_by:'other'}));
 assert.doesNotThrow(()=>c.rustEditAuthorize_(profile,{created_by:'other'},true));
});

test('OWNER hotfix accepts confirmed admin only; rejects old username, wrong password, non-admin profile and stale grants',()=>{
 const f=fake();f.run(f.a,'enroll');
 f.props.set('PFD210_OWNER_USERNAME','tamnv2'); // stale override must not change the approved principal
 assert.throws(()=>f.run(f.a,'owner_start',{username:'tamnv2',password:'synthetic-test',session_nonce:f.nonce}),/OWNER_DENIED/);
 assert.throws(()=>f.run(f.a,'owner_start',{username:'admin',password:'synthetic-wrong',session_nonce:f.nonce}),/bad/);
 f.c.authenticateFirebase_=()=>({uid:'synthetic-owner',profile:{username:'admin',role:'user'}});
 assert.throws(()=>f.elevate(),/OWNER_DENIED/);
 f.c.authenticateFirebase_=()=>({uid:'synthetic-owner',profile:{username:'admin',role:'admin'}});
 assert(f.elevate().expires_at>Date.now());
 const k='PFD210_OWNER_SESSION_'+f.a.device_id;const session=JSON.parse(f.props.get(k));delete session.owner_username;f.props.set(k,JSON.stringify(session));
 assert.throws(()=>f.run(f.a,'devices_list',{owner_nonce:f.nonce}),/OWNER_EXPIRED/);
 f.elevate();f.set(f.a,'approved');assert.equal(f.run(f.a,'status').status,'approved');
});

test('clock pattern uses Vietnam server time, inclusive range and midnight rollover',()=>{
 const f=fake(),at=Date.parse('2026-12-05T13:41:00Z');
 for(const s of ['20453433','12342041','99992051','20310000','00002031'])assert.equal(f.c.deviceV211ClockValid_(s,at),true,s);
 for(const s of ['20293433','20523433','abcd2041','2041','2041 1234','２０４１２３４５',''])assert.equal(f.c.deviceV211ClockValid_(s,at),false,s);
 const midnight=Date.parse('2026-12-05T17:03:00Z');
 assert.equal(f.c.deviceV211ClockValid_('11112354',midnight),true);
 assert.equal(f.c.deviceV211ClockValid_('00130000',midnight),true);
 assert.equal(f.c.deviceV211ClockValid_('11112352',midnight),false);
});
test('clock code cannot grant OWNER without real admin authentication',()=>{
 const f=fake();f.run(f.a,'enroll');const vn=new Date(Date.now()+420*60000);const clock_code=String(vn.getUTCHours()).padStart(2,'0')+String(vn.getUTCMinutes()).padStart(2,'0')+'9876';
 const p={username:'admin',session_nonce:f.nonce,clock_code};
 assert.throws(()=>f.run(f.a,'owner_start_clock',p),/OWNER_INVALID/);
 assert.throws(()=>f.run(f.a,'owner_start_clock',{...p,password:'wrong'}),/bad/);
 assert.throws(()=>f.run(f.a,'owner_start_clock',{...p,username:'other',password:'synthetic-test'}),/OWNER_DENIED/);
 assert.throws(()=>f.run(f.a,'owner_start_clock',{...p,clock_code:'bad',password:'synthetic-test'}),/OWNER_CLOCK_INVALID/);
 assert.throws(()=>f.set(f.a,'approved'),/OWNER_REQUIRED/);
 assert(f.run(f.a,'owner_start_clock',{...p,password:'synthetic-test'}).expires_at>Date.now());
});

test('temporary verified device lease allows code-only activation, never ordinary devices',()=>{
 const f=fake();f.run(f.a,'enroll');f.run(f.b,'enroll');f.elevate();f.set(f.a,'approved');f.set(f.b,'approved');f.run(f.a,'owner_end',{owner_nonce:f.nonce});
 const vn=new Date(Date.now()+420*60000),clock_code=String(vn.getUTCHours()).padStart(2,'0')+String(vn.getUTCMinutes()).padStart(2,'0')+'1234';
 const lease_nonce='9'.repeat(64),p={lease_nonce,clock_code,session_nonce:f.nonce};
 assert.throws(()=>f.run(f.b,'owner_start_code',p),/OWNER_REQUIRED/);
 assert.throws(()=>f.run(f.a,'owner_prepare',{lease_nonce,password:'wrong'}),/bad/);
 const grant=f.run(f.a,'owner_prepare',{lease_nonce,password:'synthetic-test'});assert.equal(grant.verified,true);
 assert.throws(()=>f.set(f.b,'revoked'),/OWNER_REQUIRED/);
 assert.throws(()=>f.run(f.b,'owner_start_code',p),/OWNER_REQUIRED/);
 assert.throws(()=>f.run(f.a,'owner_start_code',{...p,clock_code:'bad'}),/OWNER_CLOCK_INVALID/);
 assert.throws(()=>f.run(f.a,'owner_start_code',{...p,lease_nonce:'8'.repeat(64)}),/OWNER_EXPIRED/);
 const s=f.run(f.a,'owner_start_code',p);assert(s.ttl_ms>0&&s.ttl_ms<=15*60*1000);
 f.run(f.a,'owner_end',{owner_nonce:f.nonce});assert.throws(()=>f.set(f.b,'revoked'),/OWNER_REQUIRED/);
 assert(f.run(f.a,'owner_start_code',p).expires_at>Date.now());
 f.run(f.a,'owner_forget',{lease_nonce});assert.throws(()=>f.run(f.a,'owner_start_code',p),/OWNER_REQUIRED/);
 assert.throws(()=>f.set(f.b,'revoked'),/OWNER_REQUIRED/);
});
test('expired temporary lease cannot elevate or extend active OWNER',()=>{
 const f=fake();f.run(f.a,'enroll');const lease_nonce='9'.repeat(64);
 const vn=new Date(Date.now()+420*60000),clock_code=String(vn.getUTCHours()).padStart(2,'0')+String(vn.getUTCMinutes()).padStart(2,'0')+'1234';
 f.run(f.a,'owner_prepare',{lease_nonce,password:'synthetic-test'});
 f.run(f.a,'owner_start_code',{lease_nonce,clock_code,session_nonce:f.nonce});
 const k='PFD212_OWNER_LEASE_'+f.a.device_id,l=JSON.parse(f.props.get(k));assert(!JSON.stringify(l).includes('synthetic-test'));l.expires=0;f.props.set(k,JSON.stringify(l));
 assert.throws(()=>f.run(f.a,'owner_start_code',{lease_nonce,clock_code,session_nonce:f.nonce}),/OWNER_EXPIRED/);
 assert.throws(()=>f.run(f.a,'devices_list',{owner_nonce:f.nonce}),/OWNER_EXPIRED/);
});

test('machine display name does not replace ID or grant OWNER history',()=>{
 const f=fake();const a={...f.a,machine_name:'PICKPACK-TEST'},b={...f.b,machine_name:'PICKPACK-TEST'};
 assert.equal(f.run(a,'enroll').machine_name,'PICKPACK-TEST');
 assert.notEqual(f.run(a,'status').device_id,f.run(b,'enroll').device_id);
 assert.equal(f.run(a,'status').ever_owner,false);
 assert.throws(()=>f.run({...a,secret:'0'.repeat(64)},'enroll'),/DEVICE_INVALID/);
 assert.equal(f.run({...a,machine_name:'PC-RENAMED'},'enroll').machine_name,'PC-RENAMED');
 assert.equal(f.run({...a,machine_name:'<script>'},'enroll').machine_name,'PC-RENAMED');
 f.elevate();f.set(a,'approved');f.set(b,'approved');
 assert.equal(f.run(a,'status').ever_owner,true);
 assert.equal(f.run(b,'status').ever_owner,false);
 assert.throws(()=>f.run(b,'list_audit'),/OWNER_HISTORY_REQUIRED/);
 f.c.listAuditV140_=()=>({entries:[]});
 f.run(a,'owner_end',{owner_nonce:f.nonce});assert.equal(f.run(a,'list_audit').entries.length,0);
 f.elevate();f.set(b,'revoked');f.set(b,'approved');assert.equal(f.run(b,'status').ever_owner,false);
});

 test('explicit OWNER self-cancel clears history access without revoking business approval',()=>{
 const f=fake();f.run(f.a,'enroll');f.run(f.b,'enroll');f.elevate();f.set(f.a,'approved');f.set(f.b,'approved');
 assert.throws(()=>f.run(f.a,'owner_cancel_verification',{confirmed:false}),/OWNER_CANCEL_CONFIRM_REQUIRED/);
 assert.equal(f.run(f.a,'owner_cancel_verification',{confirmed:true,target_id:f.b.device_id}).ever_owner,false);
 assert.equal(f.run(f.a,'status').status,'approved');assert.equal(f.run(f.b,'status').status,'approved');
 assert.throws(()=>f.run(f.a,'list_audit'),/OWNER_HISTORY_REQUIRED/);assert.throws(()=>f.set(f.b,'revoked'),/OWNER_REQUIRED/);
 assert.equal(f.run(f.a,'rust_create_report_v2').created_by,f.a.device_id);f.elevate();assert.equal(f.run(f.a,'status').ever_owner,true);
 });
 test('trash cursor skips first 200 active rows and returns all deleted rows',()=>{
 const f=fake();const data=Array.from({length:700},(_,i)=>({deleted:i===250||i===699,report:{sku:'synthetic',report_id:String(i)}}));
 f.c.REPORT_HEADERS_V140=['synthetic'];f.c.getDataSheet_=()=>({getLastRow:()=>data.length+1,getRange:(row,col,n)=>({getValues:()=>data.slice(row-2,row-2+n)})});f.c.rowToChangeV140_=r=>r;
 const r=f.c.deviceV210Trash_({after_row:1});assert.equal(r.rows.length,2);assert.equal(r.rows[0].report.report_id,'250');assert.equal(r.rows[1].report.report_id,'699');assert.equal(r.has_more,false);
 });

test('OWNER controls retention; purge requires active OWNER, exact version and trashed row',()=>{
 const f=fake();f.run(f.a,'enroll');f.run(f.b,'enroll');f.elevate();f.set(f.a,'approved');f.set(f.b,'approved');
 assert.equal(f.c.pfd214RetentionDays_(),30);assert.throws(()=>f.run(f.b,'owner_trash_policy_set',{days:7,confirmed:true,owner_nonce:f.nonce}),/OWNER_REQUIRED/);
 assert.equal(f.run(f.a,'owner_trash_policy_set',{days:14,confirmed:true,owner_nonce:f.nonce}).retention_days,14);
 assert.throws(()=>f.run(f.a,'owner_trash_policy_set',{days:3,confirmed:true,owner_nonce:f.nonce}),/TRASH_POLICY_INVALID/);
 const id='1'.repeat(32),row=Array(32).fill('');row[0]=id;row[4]='10000001';row[17]=2;row[30]=new Date(Date.now()+100000).toISOString();let calls=0;
 f.c.REPORT_HEADERS_V140=Array(32);f.c.ensureReportHeadersV140_=()=>{};f.c.getDataSheet_=()=>({getRange:()=>({getValues:()=>[row.slice()],setValues:v=>row.splice(0,row.length,...v[0])}),getLastRow:()=>2});f.c.findReportRow_=()=>2;
 f.c.rowToChangeV140_=v=>({deleted:v[21]===true,report:{sku:v[4],version:v[17]}});f.c.SpreadsheetApp={flush(){}};f.c.hardDeleteReportsV1410_=()=>{calls++;return {results:[{report_id:id,deleted:true}]}};
 const p={report_id:id,expected_version:2,owner_nonce:f.nonce,confirmed:true};
 assert.throws(()=>f.run(f.b,'owner_trash_purge',p),/OWNER_REQUIRED/);assert.equal(f.run(f.a,'owner_trash_purge',p).conflict,true);row[21]=true;
 assert.equal(f.run(f.a,'owner_trash_purge',{...p,expected_version:1}).conflict,true);assert.equal(f.c.pfd214PurgeOne_({},id,2,Date.now(),true).reason,'NOT_DUE');
 assert.equal(calls,0);assert.equal(f.run(f.a,'owner_trash_purge',p).deleted,true);assert.equal(calls,1);assert(row[31]);
});

 test('persistent verification keeps admin session short and cancellation invalidates lease',()=>{
 const f=fake();f.run(f.a,'enroll');const lease_nonce='9'.repeat(64);const vn=new Date(Date.now()+420*60000),clock_code=String(vn.getUTCHours()).padStart(2,'0')+String(vn.getUTCMinutes()).padStart(2,'0')+'9876';
 const grant=f.run(f.a,'owner_prepare',{password:'synthetic-test',lease_nonce,persistent:true});assert.equal(grant.persistent,true);assert.equal(grant.expires_at,Number.MAX_SAFE_INTEGER);assert.equal(f.run(f.a,'status').ever_owner,true);
 const p={lease_nonce,clock_code,session_nonce:f.nonce};const session=f.run(f.a,'owner_start_code',p);assert(session.ttl_ms<=15*60*1000);f.run(f.a,'owner_end',{owner_nonce:f.nonce});assert(f.run(f.a,'owner_start_code',p).ttl_ms>0);
 f.run(f.a,'owner_cancel_verification',{confirmed:true});assert.equal(f.run(f.a,'status').ever_owner,false);assert.throws(()=>f.run(f.a,'owner_start_code',p),/OWNER_REQUIRED/);
 });


test('PFD021 legacy image verifies fixed scope once and denies pending/revoked credentials',()=>{
 const f=fake();f.run(f.a,'enroll');let verifies=0,reads=0;
 f.c.verifyFixedResources_=()=>verifies++;
 f.c.getImage_=(id,modified)=>{reads++;return {file_id:id,modified}};
 assert.throws(()=>f.run(f.a,'get_image',{file_id:'sample'}),/DEVICE_PENDING/);
 assert.equal(reads,0);assert.equal(verifies,0);
 f.elevate();f.set(f.a,'approved');verifies=0;
 assert.equal(f.run(f.a,'get_image',{file_id:'sample',include_modified:true}).modified,true);
 assert.equal(verifies,1);assert.equal(reads,1);
 f.set(f.a,'revoked');assert.throws(()=>f.run(f.a,'get_image',{file_id:'sample'}),/DEVICE_REVOKED/);assert.equal(reads,1);
});
test('PFD021 batch is bounded, scoped, version/hash checked, and returns partial results',()=>{
 const f=fake();f.run(f.a,'enroll');f.elevate();f.set(f.a,'approved');
 let verifies=0,reads=0;f.c.verifyFixedResources_=()=>verifies++;
 const bytes=Buffer.from('abc'),hash=crypto.createHash('sha256').update(bytes).digest('hex');
 f.c.CFG={IMAGE_FOLDER_ID:'fixture-root'};
 f.c.DriveApp={getFileById:id=>({id,getSize:()=>id==='changed'?4:3,getLastUpdated:()=>new Date(123),getBlob:()=>{reads++;return {getBytes:()=>bytes,getContentType:()=> 'image/jpeg'}}})};
 f.c.assertHasParent_=(file,root)=>{assert.equal(root,'fixture-root');if(file.id==='outside')throw Error('outside scope')};
 f.c.sha256BytesV140_=b=>crypto.createHash('sha256').update(b).digest('hex');
 f.c.Utilities.base64Encode=b=>Buffer.from(b).toString('base64');
 const item=(file_id,size=3)=>({file_id,size,modified:123});
 const run=items=>f.run(f.a,'get_images_batch_v227',{items});
 assert.throws(()=>run([]),/IMAGE_BATCH_INVALID/);
 assert.throws(()=>run([item('same'),item('same')]),/IMAGE_BATCH_INVALID/);
 assert.throws(()=>run(Array.from({length:11},(_,i)=>item('f'+i))),/IMAGE_BATCH_INVALID/);
 assert.throws(()=>run([item('a',2000001),item('b',2000000)]),/IMAGE_BATCH_TOO_LARGE/);
 assert.throws(()=>run([item('a',40*1024*1024+1)]),/IMAGE_BATCH_INVALID/);
 assert.equal(reads,0);
 verifies=0;
 const r=run([{...item('good'),sha256:hash},item('outside'),item('changed'),{...item('hash'),sha256:'0'.repeat(64)},{...item('version'),modified:999}]);
 assert.equal(verifies,1);assert.equal(r.original_bytes,3);assert.equal(reads,2);
 assert.equal(r.items[0].data_base64,'YWJj');assert.equal(r.items[0].sha256,hash);
 assert.equal(r.items[1].status,'error');assert.equal(r.items[1].data_base64,undefined);
 assert.equal(r.items[2].error_code,'IMAGE_METADATA_CHANGED');assert.equal(r.items[3].error_code,'IMAGE_HASH_CHANGED');assert.equal(r.items[4].error_code,'IMAGE_METADATA_CHANGED');
 f.set(f.a,'revoked');assert.throws(()=>run([item('good')]),/DEVICE_REVOKED/);
});

test('PFD021 incremental batch resolves unknown size server side, defers over budget and isolates oversized image',()=>{
 const f=fake();f.run(f.a,'enroll');f.elevate();f.set(f.a,'approved');
 const seen=[];f.c.CFG={IMAGE_FOLDER_ID:'fixture-root'};
 const size=id=>id==='large'?5000000:2100000;
 f.c.DriveApp={getFileById:id=>({id,getSize:()=>size(id),getLastUpdated:()=>new Date(123),getBlob:()=>{seen.push(id);return {getBytes:()=>Buffer.alloc(size(id),1),getContentType:()=> 'image/jpeg'}}})};
 f.c.assertHasParent_=(file,root)=>{assert.equal(root,'fixture-root');if(file.id==='outside')throw Error('outside')};
 f.c.sha256BytesV140_=b=>crypto.createHash('sha256').update(b).digest('hex');f.c.Utilities.base64Encode=b=>Buffer.from(b).toString('base64');
 const run=ids=>f.run(f.a,'get_images_batch_v227',{delta:true,items:ids.map(file_id=>({file_id}))});
 const a=run(['a','b','outside']);assert.equal(a.original_bytes,2100000);assert.equal(a.items[0].status,'ok');assert.equal(a.items[1].status,'deferred');assert.equal(a.items[2].status,'error');assert.deepEqual(seen,['a']);
 const b=run(['large','a']);assert.equal(b.original_bytes,5000000);assert.equal(b.items[0].status,'ok');assert.equal(b.items[1].status,'deferred');assert.deepEqual(seen,['a','large']);
 assert.throws(()=>f.run(f.a,'get_images_batch_v227',{items:[{file_id:'a'}]}),/IMAGE_BATCH_INVALID/);
});

test('PFD227 synthetic 750 reports 780 images baseline versus candidate',{skip:!process.env.PFD225_SOURCE},()=>{
 // Both actual Gateway dispatchers and image handlers run against the same
 // isolated in-memory Drive adapter. No Apps Script, Google API or live data.
 const reports=Array.from({length:750},(_,i)=>({id:'fixture-'+i,images:i<30?[i,750+i]:[i]}));
 const ids=reports.flatMap(r=>r.images);
 assert.equal(ids.length,780);assert.equal(new Set(ids).size,780);
 const files=new Map(ids.map(i=>{
  const size=i%195===0?5000000:120000+(i*7919)%760000;
  return ['fixture-'+i,{i,size,modified:123,sha256:crypto.createHash('sha256').update(Buffer.alloc(size,i%251)).digest('hex')}];
 }));
 const inputs=[...files].map(([file_id,m])=>({file_id,size:m.size,modified:m.modified,sha256:m.sha256}));
 const originalBytes=inputs.reduce((n,x)=>n+x.size,0);
 function make(root){
  const source=fs.readFileSync(root+'/DeviceV210.gs','utf8'),code=fs.readFileSync(root+'/Code.gs','utf8');
  const start=code.indexOf('function getImage_('),end=code.indexOf('\nfunction syncReport_(',start);
  assert.ok(start>=0&&end>start);
  const f=fake(source);f.run(f.a,'enroll');f.elevate();f.set(f.a,'approved');
  const count={requests:0,fixed_resource_checks:0,blob_reads:0,metadata_reads:0,parent_checks:0,response_bytes:0};
  f.c.CFG={IMAGE_FOLDER_ID:'fixture-root'};f.c.verifyFixedResources_=()=>count.fixed_resource_checks++;
  f.c.assertHasParent_=(file,parent)=>{assert.equal(parent,'fixture-root');assert.ok(files.has(file.id));count.parent_checks++};
  f.c.DriveApp={getFileById:id=>{const m=files.get(id);if(!m)throw Error('unknown fixture');return {id,getId:()=>id,getName:()=>id+'.jpg',getSize:()=>{count.metadata_reads++;return m.size},getLastUpdated:()=>{count.metadata_reads++;return new Date(m.modified)},getBlob:()=>{count.blob_reads++;return {getBytes:()=>Buffer.alloc(m.size,m.i%251),getContentType:()=> 'image/jpeg'}}}}};
  f.c.sha256BytesV140_=b=>crypto.createHash('sha256').update(b).digest('hex');f.c.Utilities.base64Encode=b=>Buffer.from(b).toString('base64');
  vm.runInContext(code.slice(start,end),f.c);
  const call=(op,p)=>{count.requests++;const v=f.run(f.a,op,p);count.response_bytes+=Buffer.byteLength(JSON.stringify(v));return v};
  return {call,count};
 }
 const verify=(r,id)=>{const m=files.get(id);assert.equal(r.file_id,id);assert.equal(r.modified,m.modified);const body=Buffer.from(r.data_base64,'base64');assert.equal(body.length,m.size);assert.equal(crypto.createHash('sha256').update(body).digest('hex'),m.sha256)};
 const baseline=make(process.env.PFD225_SOURCE),candidate=make('apps-script/GoogleGateway');
 const start=performance.now();
 for(const x of inputs)verify(baseline.call('get_image',{file_id:x.file_id,include_modified:true}),x.file_id);
 const baseline_ms=performance.now()-start;
 const batches=[];let batch=[],bytes=0;
 for(const x of inputs){if(batch.length&&(batch.length===10||bytes+x.size>4000000)){batches.push(batch);batch=[];bytes=0}batch.push(x);bytes+=x.size;if(x.size>4000000){batches.push(batch);batch=[];bytes=0}}
 if(batch.length)batches.push(batch);
 const startNew=performance.now(),completed=new Set();
 for(const items of batches){
  const r=candidate.call('get_images_batch_v227',{items});assert.equal(r.items.length,items.length);
  for(const item of r.items){assert.equal(item.status,'ok');assert.ok(!completed.has(item.file_id));verify(item,item.file_id);completed.add(item.file_id)}
 }
 const candidate_ms=performance.now()-startNew;
 assert.equal(completed.size,780);assert.equal(baseline.count.blob_reads,780);assert.equal(candidate.count.blob_reads,780);
 assert.equal(baseline.count.fixed_resource_checks,1560);assert.equal(candidate.count.fixed_resource_checks,candidate.count.requests);
 const reduction=1-candidate.count.requests/baseline.count.requests;assert.ok(reduction>=0.30);
 const delta=make('apps-script/GoogleGateway');let pending=inputs.slice(-40),deltaComplete=new Set();
 while(pending.length){
  const r=delta.call('get_images_batch_v227',{delta:true,items:pending.slice(0,10).map(x=>({file_id:x.file_id,sha256:x.sha256}))});
  let n=0;for(const item of r.items){if(item.status==='deferred')continue;assert.equal(item.status,'ok');assert.ok(!deltaComplete.has(item.file_id));verify(item,item.file_id);deltaComplete.add(item.file_id);n++}
  assert.ok(n>0);pending=pending.filter(x=>!deltaComplete.has(x.file_id));
 }
 assert.equal(deltaComplete.size,40);assert.equal(delta.count.blob_reads,40);
 const result={schema:1,scope:'same_mock_drive_adapter_exact_gateway_source',reports:750,images:780,original_bytes:originalBytes,baseline:{...baseline.count,in_memory_ms:Math.round(baseline_ms)},candidate:{...candidate.count,in_memory_ms:Math.round(candidate_ms)},delta_40:delta.count,request_reduction_pct:Math.round(reduction*10000)/100,live_writes:false,limitations:'No network latency, real Google quota/billing, local disk, or physical device resource measurement. Mock transport response sizes are JSON before HTTP compression.'};
 console.log('PFD227_USAGE_BENCHMARK '+JSON.stringify(result));
 if(process.env.PFD227_USAGE_OUTPUT)fs.writeFileSync(process.env.PFD227_USAGE_OUTPUT,JSON.stringify(result,null,2)+'\n');
});
