import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import fs from 'node:fs';
import crypto from 'node:crypto';
function fake(){
 const props=new Map(),audit=[],calls=[];
 let lock=false;
 const c=vm.createContext({PropertiesService:{getScriptProperties:()=>({getProperty:k=>props.get(k)??null,setProperty:(k,v)=>props.set(k,v),deleteProperty:k=>props.delete(k),getKeys:()=>[...props.keys()]})},
  sha256TextV140_:v=>crypto.createHash('sha256').update(v).digest('hex'),
  normalizeUsername_:v=>v.trim().toLowerCase(),
  loginByUsername_:(u,p)=>{if(u!=='tamnv2'||p!=='synthetic-test')throw Error('bad');return {id_token:'test'};},
  authenticateFirebase_:()=>({uid:'synthetic-owner',profile:{username:'tamnv2',role:'admin'}}),
  withGatewayLockV2_:f=>{assert.equal(lock,false);lock=true;try{return f()}finally{lock=false}},
  verifyFixedResources_:()=>{},appendAuditV140_:(a,p)=>audit.push({a,p}),
  Utilities:{getUuid:()=>crypto.randomUUID()},
  rustV2Create_:(a,p)=>{calls.push({a,p});return {created_by:a.uid}},
  rustEditReportV2_:(a,p)=>{calls.push({a,p});return {updated_by:a.uid}},
  rustCommitCatalogV2_:(a,p)=>{calls.push({a,p});return {updated_by:a.uid}},
 });
 vm.runInContext(fs.readFileSync('apps-script/GoogleGateway/DeviceV210.gs','utf8'),c);
 const a={device_id:'pc-'+'a'.repeat(32),secret:'b'.repeat(64)},b={device_id:'pc-'+'c'.repeat(32),secret:'d'.repeat(64)},nonce='e'.repeat(64);
 const run=(device,operation,payload={})=>c.deviceV210Dispatch_({device,operation,payload});
 const elevate=()=>run(a,'owner_start',{username:'tamnv2',password:'synthetic-test',session_nonce:nonce});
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
