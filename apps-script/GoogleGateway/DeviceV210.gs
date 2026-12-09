// Device protocol v2.1.0. Only this explicit dispatcher accepts device credentials.
// No account impersonation, raw hardware IDs, public data access or hard deletion.
const DEVICE_PREFIX_V210='PFD210_DEVICE_';
const DEVICE_OWNER_PREFIX_V210='PFD210_OWNER_SESSION_';
const DEVICE_MAX_V210=300;
const DEVICE_OWNER_TTL_V210=15*60*1000;
// OWNER confirmed existing Firebase administrator account; not a password.
const DEVICE_OWNER_USERNAME_V210='admin';
function deviceV210Id_(v){return typeof v==='string'&&/^pc-[a-f0-9]{32}$/.test(v);}
function deviceV210Secret_(v){return typeof v==='string'&&/^[a-f0-9]{64}$/.test(v);}
function deviceV210Equal_(a,b){if(typeof a!=='string'||typeof b!=='string'||a.length!==b.length)return false;let x=0;for(let i=0;i<a.length;i++)x|=a.charCodeAt(i)^b.charCodeAt(i);return x===0;}
function deviceV210Props_(){return PropertiesService.getScriptProperties();}
function deviceV210Read_(id){if(!deviceV210Id_(id))throw Error('DEVICE_INVALID');const raw=deviceV210Props_().getProperty(DEVICE_PREFIX_V210+id);return raw?JSON.parse(raw):null;}
function deviceV213Name_(value){
 if(typeof value!=='string')return '';
 const s=value.trim();
 return /^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,62}$/.test(s)?s:'';
}
function deviceV210Public_(d){return {device_id:d.device_id,machine_name:d.machine_name||'',ever_owner:d.ever_owner===true,status:d.status,registered_at:d.registered_at,approved_at:d.approved_at||null};}
function deviceV213MarkOwner_(d){
 if(d.ever_owner!==true){d.ever_owner=true;deviceV210Props_().setProperty(DEVICE_PREFIX_V210+d.device_id,JSON.stringify(d));}
}
function deviceV213RequireHistory_(d){
 if(d.ever_owner!==true)throw Error('OWNER_HISTORY_REQUIRED');
}
function deviceV210Get_(credential,allowPending){
 const id=credential?.device_id,secret=credential?.secret;
 if(!deviceV210Id_(id)||!deviceV210Secret_(secret))throw Error('DEVICE_INVALID');
 const d=deviceV210Read_(id);
 if(!d||!deviceV210Equal_(d.digest,sha256TextV140_(id+':'+secret)))throw Error('DEVICE_INVALID');
 if(d.status==='revoked')throw Error('DEVICE_REVOKED');
 if(d.status!=='approved'&&!allowPending)throw Error('DEVICE_PENDING');
 return d;
}
function deviceV210Enroll_(credential){
 const id=credential?.device_id,secret=credential?.secret;
 if(!deviceV210Id_(id)||!deviceV210Secret_(secret))throw Error('DEVICE_INVALID');
 return withGatewayLockV2_(()=>{
  const props=deviceV210Props_(),existing=deviceV210Read_(id);
  if(existing){const current=deviceV210Get_(credential,true),name=deviceV213Name_(credential.machine_name);if(name&&name!==current.machine_name){current.machine_name=name;props.setProperty(DEVICE_PREFIX_V210+id,JSON.stringify(current));}return deviceV210Public_(current);}
  const keys=props.getKeys().filter(k=>k.startsWith(DEVICE_PREFIX_V210));
  if(keys.length>=DEVICE_MAX_V210)throw Error('DEVICE_REGISTRY_FULL');
  const d={device_id:id,digest:sha256TextV140_(id+':'+secret),status:'pending',machine_name:deviceV213Name_(credential.machine_name),registered_at:new Date().toISOString()};
  props.setProperty(DEVICE_PREFIX_V210+id,JSON.stringify(d));return deviceV210Public_(d);
 });
}
function deviceV210AssertApproved_(auth){
 if(!auth.device_id)return;
 const d=deviceV210Read_(auth.device_id);
 if(!d||d.status!=='approved'||auth.uid!==d.device_id||!deviceV210Equal_(auth.device_digest,d.digest))throw Error('DEVICE_REVOKED');
}
function deviceV210Auth_(d){
 return {uid:d.device_id,device_id:d.device_id,device_digest:d.digest,profile:{uid:d.device_id,username:d.device_id,role:'user',active:true,device_verified:true,permissions:{damage_entry:true,view_reports:true,import_sku:true,sync_google:true}}};
}
// Only the existing project OWNER account may elevate; no permanent owner flag
// on a device. Credential confirmation is required again for every new session.
// A clock pattern is a format/recency check, NOT an authentication factor.
// Keep the independently authenticated OWNER credential mandatory.
function deviceV211ClockValid_(value,now){
 if(typeof value!=='string'||!/^\d{8,128}$/.test(value)||!Number.isFinite(now))return false;
 for(let i=-10;i<=10;i++){
  const vn=new Date(now+(420+i)*60000);
  const hhmm=String(vn.getUTCHours()).padStart(2,'0')+String(vn.getUTCMinutes()).padStart(2,'0');
  if(value.includes(hhmm))return true;
 }
 return false;
}
function deviceV211OwnerStartClock_(d,p){
 if(!deviceV211ClockValid_(p?.clock_code,Date.now()))throw Error('OWNER_CLOCK_INVALID');
 return deviceV210OwnerStart_(d,p);
}
// Temporary capability to activate OWNER from a verified machine.
// The clock check is only meaningful when bound to this separate random grant.
// Persistent device verification is opt-in after admin password; active OWNER session remains 15 minutes. No stored password or Firebase token.
const DEVICE_OWNER_LEASE_PREFIX_V212='PFD212_OWNER_LEASE_';
const DEVICE_OWNER_LEASE_TTL_V212=60*60*1000;
function deviceV212OwnerPrepare_(d,p){
 if(!deviceV210Secret_(p?.lease_nonce)||typeof p.password!=='string'||!p.password||p.password.length>512)throw Error('OWNER_INVALID');
 const login=loginByUsername_(DEVICE_OWNER_USERNAME_V210,p.password),auth=authenticateFirebase_(login.id_token);
 if(String(auth.profile.role).toLowerCase()!=='admin'||normalizeUsername_(auth.profile.username)!==DEVICE_OWNER_USERNAME_V210)throw Error('OWNER_DENIED');
 return withGatewayLockV2_(()=>{
  const current=deviceV210Read_(d.device_id);
  if(!current||current.status==='revoked'||!deviceV210Equal_(current.digest,d.digest))throw Error('DEVICE_REVOKED');
  const persistent=p.persistent===true,expires=persistent?Number.MAX_SAFE_INTEGER:Date.now()+DEVICE_OWNER_LEASE_TTL_V212,props=deviceV210Props_();
  props.setProperty(DEVICE_OWNER_LEASE_PREFIX_V212+d.device_id,JSON.stringify({digest:sha256TextV140_(d.device_id+':'+p.lease_nonce),device_digest:d.digest,expires,owner_uid:auth.uid,owner_username:DEVICE_OWNER_USERNAME_V210}));
  props.deleteProperty(DEVICE_OWNER_PREFIX_V210+d.device_id);
  if(persistent)deviceV213MarkOwner_(current);
  return {verified:true,expires_at:expires,persistent};
 });
}
function deviceV212OwnerLease_(d,nonce){
 if(!deviceV210Secret_(nonce))throw Error('OWNER_REQUIRED');
 const raw=deviceV210Props_().getProperty(DEVICE_OWNER_LEASE_PREFIX_V212+d.device_id);
 if(!raw)throw Error('OWNER_REQUIRED');
 const lease=JSON.parse(raw);
 if(lease.owner_username!==DEVICE_OWNER_USERNAME_V210||!Number.isSafeInteger(lease.expires)||lease.expires<=Date.now()||!deviceV210Equal_(lease.device_digest,d.digest)||!deviceV210Equal_(lease.digest,sha256TextV140_(d.device_id+':'+nonce)))throw Error('OWNER_EXPIRED');
 return lease;
}
function deviceV212OwnerStartCode_(d,p){
 if(!deviceV210Secret_(p?.session_nonce)||!deviceV211ClockValid_(p?.clock_code,Date.now()))throw Error('OWNER_CLOCK_INVALID');
 return withGatewayLockV2_(()=>{
  const current=deviceV210Read_(d.device_id);
  if(!current||current.status==='revoked'||!deviceV210Equal_(current.digest,d.digest))throw Error('DEVICE_REVOKED');
  const lease=deviceV212OwnerLease_(current,p.lease_nonce),expires=Math.min(Date.now()+DEVICE_OWNER_TTL_V210,lease.expires);
  deviceV210Props_().setProperty(DEVICE_OWNER_PREFIX_V210+d.device_id,JSON.stringify({digest:sha256TextV140_(d.device_id+':'+p.session_nonce),expires,owner_uid:lease.owner_uid,owner_username:DEVICE_OWNER_USERNAME_V210,lease_digest:lease.digest}));
  deviceV213MarkOwner_(current);
  return {expires_at:expires,ttl_ms:expires-Date.now(),ever_owner:true};
 });
}
function deviceV212OwnerForget_(d,p){
 return withGatewayLockV2_(()=>{
  const lease=deviceV212OwnerLease_(d,p.lease_nonce),props=deviceV210Props_();
  const current=deviceV210Read_(d.device_id);
  if(!current||current.status==='revoked'||!deviceV210Equal_(current.digest,d.digest))throw Error('DEVICE_REVOKED');
  props.deleteProperty(DEVICE_OWNER_LEASE_PREFIX_V212+d.device_id);
  props.deleteProperty(DEVICE_OWNER_PREFIX_V210+d.device_id);
  return {ended:true};
 });
}
// Self-downgrade only; no other device or business permission can be changed.
function deviceV214CancelVerification_(d,p){
 if(p.confirmed!==true)throw Error('OWNER_CANCEL_CONFIRM_REQUIRED');
 return withGatewayLockV2_(()=>{
  const current=deviceV210Read_(d.device_id),props=deviceV210Props_();
  if(!current||current.status==='revoked'||!deviceV210Equal_(current.digest,d.digest))throw Error('DEVICE_REVOKED');
  props.deleteProperty(DEVICE_OWNER_PREFIX_V210+d.device_id);
  props.deleteProperty(DEVICE_OWNER_LEASE_PREFIX_V212+d.device_id);
  current.ever_owner=false;
  props.setProperty(DEVICE_PREFIX_V210+d.device_id,JSON.stringify(current));
  return {ended:true,ever_owner:false};
 });
}
function deviceV210OwnerStart_(d,p){
 if(!deviceV210Secret_(p?.session_nonce)||typeof p.username!=='string'||typeof p.password!=='string'||!p.password||p.password.length>512)throw Error('OWNER_INVALID');
 const expected=DEVICE_OWNER_USERNAME_V210;
 if(normalizeUsername_(p.username)!==normalizeUsername_(expected))throw Error('OWNER_DENIED');
 const login=loginByUsername_(p.username,p.password),auth=authenticateFirebase_(login.id_token);
 if(String(auth.profile.role).toLowerCase()!=='admin'||normalizeUsername_(auth.profile.username)!==normalizeUsername_(expected))throw Error('OWNER_DENIED');
 return withGatewayLockV2_(()=>{
  const current=deviceV210Read_(d.device_id);if(!current||current.status==='revoked')throw Error('DEVICE_REVOKED');
  const expires=Date.now()+DEVICE_OWNER_TTL_V210;
  deviceV210Props_().setProperty(DEVICE_OWNER_PREFIX_V210+d.device_id,JSON.stringify({digest:sha256TextV140_(d.device_id+':'+p.session_nonce),expires,owner_uid:auth.uid,owner_username:expected}));
  deviceV213MarkOwner_(current);
  return {expires_at:expires,ever_owner:true};
 });
}
function deviceV210Owner_(d,nonce){
 if(!deviceV210Secret_(nonce))throw Error('OWNER_REQUIRED');
 const raw=deviceV210Props_().getProperty(DEVICE_OWNER_PREFIX_V210+d.device_id);
 if(!raw)throw Error('OWNER_REQUIRED');
 const s=JSON.parse(raw);
 if(s.owner_username!==DEVICE_OWNER_USERNAME_V210||!Number.isSafeInteger(s.expires)||s.expires<=Date.now()||!deviceV210Equal_(s.digest,sha256TextV140_(d.device_id+':'+nonce)))throw Error('OWNER_EXPIRED');
 if(s.lease_digest){const raw=deviceV210Props_().getProperty(DEVICE_OWNER_LEASE_PREFIX_V212+d.device_id);const l=raw?JSON.parse(raw):null;if(!l||l.expires<=Date.now()||!deviceV210Equal_(l.digest,s.lease_digest)||!deviceV210Equal_(l.device_digest,d.digest))throw Error('OWNER_EXPIRED');}
 return s;
}
function deviceV210Manage_(d,p,action){
 return withGatewayLockV2_(()=>{
  const owner=deviceV210Owner_(d,p.owner_nonce),props=deviceV210Props_();
  const current=deviceV210Read_(d.device_id);if(!current||current.status==='revoked')throw Error('DEVICE_REVOKED');
  if(action==='owner_end'){props.deleteProperty(DEVICE_OWNER_PREFIX_V210+d.device_id);return {ended:true};}
  if(action==='devices_list')return {devices:props.getKeys().filter(k=>k.startsWith(DEVICE_PREFIX_V210)).map(k=>deviceV210Public_(JSON.parse(props.getProperty(k)))).sort((a,b)=>a.device_id.localeCompare(b.device_id))};
  if(p.confirmed!==true||!deviceV210Id_(p.target_id)||!['approved','revoked'].includes(p.status))throw Error('DEVICE_CONFIRM_REQUIRED');
  const target=deviceV210Read_(p.target_id);if(!target)throw Error('DEVICE_NOT_FOUND');
  if(target.status===p.status)return {device:deviceV210Public_(target)};
  verifyFixedResources_();
  appendAuditV140_(deviceV210Auth_(d),{event_id:'PFD210_DEV_'+Utilities.getUuid().replace(/-/g,''),device_id:d.device_id,action:'DEVICE_STATUS_CHANGED',client_time:new Date().toISOString(),details:{target_id:target.device_id,previous:target.status,next:p.status,owner_uid:owner.owner_uid}});
  target.status=p.status;if(p.status==='approved')target.approved_at=new Date().toISOString();
  props.setProperty(DEVICE_PREFIX_V210+target.device_id,JSON.stringify(target));
  if(p.status==='revoked'){target.ever_owner=false;props.setProperty(DEVICE_PREFIX_V210+target.device_id,JSON.stringify(target));props.deleteProperty(DEVICE_OWNER_PREFIX_V210+target.device_id);props.deleteProperty(DEVICE_OWNER_LEASE_PREFIX_V212+target.device_id);}
  return {device:deviceV210Public_(target)};
 });
}
function deviceV210FindAudit_(id){
 const s=getOrCreateSheetV140_('AuditHistory',AUDIT_HEADERS_V140);
 if(s.getLastRow()<2)return null;
 const hit=s.getRange(2,1,s.getLastRow()-1,1).createTextFinder(id).matchEntireCell(true).findNext();
 if(!hit)return null;
 const a=s.getRange(hit.getRow(),1,1,AUDIT_HEADERS_V140.length).getValues()[0];
 return {uid:String(a[3]),action:String(a[7]),details:JSON.parse(String(a[8]||'null'))};
}
function deviceV210Audit_(auth,event,action,details){
 if(JSON.stringify(details).length>19500)throw Error('AUDIT_DETAILS_TOO_LARGE');
 return appendAuditV140_(auth,{event_id:event,device_id:auth.device_id,action,client_time:new Date().toISOString(),details});
}
function deviceV210Soft_(auth,p,restore){
 if(!auth.device_id){requireAdmin_(auth.profile);if(restore)throw Error('DEVICE_OPERATION_DENIED');}
 const actor=auth.device_id?auth.uid:String(auth.profile.username||'');
 if(!actor)throw Error('REPORT_ACTOR_REQUIRED');
 const id=String(p.report_id||''),op=String(p.operation_id||''),version=p.expected_version;
 if(!/^(?:[a-f0-9]{32}|[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12})$/i.test(id)||!(/^[a-f0-9]{32}$/.test(op))||!Number.isSafeInteger(version)||version<1||p.confirmed!==true)throw Error('REPORT_CONFIRM_REQUIRED');
 const action=restore?'DAMAGE_REPORT_RESTORED':'DAMAGE_REPORT_SOFT_DELETED',key='PFD210_SOFT_'+op;
 return withGatewayLockV2_(()=>{
  deviceV210AssertApproved_(auth);verifyFixedResources_();ensureReportHeadersV140_();
  const sheet=getDataSheet_(),row=findReportRow_(sheet,id);
  const done=deviceV210FindAudit_(key);
  if(done){
   if(done.uid!==auth.uid||done.action!==action||done.details.report_id!==id||done.details.expected_version!==version)throw Error('OPERATION_ID_CONFLICT');
   return done.details.receipt;
  }
  if(!row)return {report_id:id,conflict:true,reason:'MISSING'};
  const range=sheet.getRange(row,1,1,REPORT_HEADERS_V140.length),raw=range.getValues()[0],old=rowToChangeV140_(raw);
  if(restore&&raw[31])return {report_id:id,conflict:true,reason:'PURGE_STARTED'};
  let intent=deviceV210FindAudit_(key+'_INTENT'),next;
  if(intent){
   if(intent.uid!==auth.uid||intent.details.action!==action||intent.details.report_id!==id||intent.details.expected_version!==version)throw Error('OPERATION_ID_CONFLICT');
   next=intent.details.after;
   if(old.report.version!==version){
    if(old.report.version!==next.report.version||old.deleted!==next.deleted||old.change_seq<next.change_seq||old.report.updated_by!==actor||old.report.updated_at!==next.report.updated_at)return {report_id:id,conflict:true,remote_version:old.report.version};
    next={...next,change_seq:old.change_seq};
    const receipt={report_id:id,version:next.report.version,change_seq:next.change_seq,deleted:next.deleted,restored:restore};
    deviceV210Audit_(auth,key,action,{report_id:id,expected_version:version,before:intent.details.before,after:next,receipt});return receipt;
   }
  }else{
   if(old.report.version!==version||old.deleted!==restore)return {report_id:id,conflict:true,remote_version:old.report.version};
   if(restore&&(old.report.sku==='__DELETED__'||!old.fingerprint))return {report_id:id,conflict:true,reason:'LEGACY_TOMBSTONE'};
   if(restore&&findFingerprintRowV140_(sheet,old.fingerprint,id))return {report_id:id,conflict:true,reason:'DUPLICATE'};
   const now=new Date().toISOString(),seq=nextCounterV140_('REPORT_CHANGE_SEQ_V140',sheet,21);
   next={...old,change_seq:seq,deleted:!restore,deleted_at:restore?'':now,deleted_by:restore?'':actor,purge_after:restore?'':new Date(Date.parse(now)+pfd214RetentionDays_()*86400000).toISOString(),purge_started:'',report:{...old.report,version:version+1,updated_at:now,updated_by:actor}};
   deviceV210Audit_(auth,key+'_INTENT','DEVICE_REPORT_INTENT',{action,report_id:id,expected_version:version,before:old,after:next});
  }
  // A retry after an unrelated higher sequence was allocated must get a fresh
  // sequence, otherwise clients could miss it. Keep the original intent/time.
  if(next.change_seq!==getCounterV140_('REPORT_CHANGE_SEQ_V140',sheet,21))next={...next,change_seq:nextCounterV140_('REPORT_CHANGE_SEQ_V140',sheet,21)};
  if(restore&&findFingerprintRowV140_(sheet,old.fingerprint,id))return {report_id:id,conflict:true,reason:'DUPLICATE'};
  raw[17]=next.report.version;raw[18]=next.report.updated_at;raw[19]=actor;raw[20]=next.change_seq;raw[21]=next.deleted;raw[28]=next.deleted_at;raw[29]=next.deleted_by;if(raw.length>=32){raw[30]=next.purge_after||'';raw[31]=next.purge_started||'';}
  range.setValues([raw]);SpreadsheetApp.flush();
  const receipt={report_id:id,version:next.report.version,change_seq:next.change_seq,deleted:next.deleted,restored:restore};
  deviceV210Audit_(auth,key,action,{report_id:id,expected_version:version,before:old,after:next,receipt});
  return receipt;
 });
}
function deviceV210Trash_(p){
 verifyFixedResources_();
 const sheet=getDataSheet_(),last=sheet.getLastRow(),after=Number(p.after_row||1);
 if(!Number.isSafeInteger(after)||after<1)throw Error('CURSOR_INVALID');
 // Advance the physical cursor for each inspected row; do not return an empty first page
 // merely because earlier active reports occupy the first 200 sheet rows.
 const rows=[];let cursor=after;
 while(cursor<last&&rows.length<200){
  const count=Math.min(500,last-cursor);
  const batch=sheet.getRange(cursor+1,1,count,REPORT_HEADERS_V140.length).getValues();
  for(const raw of batch){cursor++;const x=rowToChangeV140_(raw);
   if(x.deleted&&x.report.sku!=='__DELETED__')rows.push(x);
   if(rows.length===200)break;
  }
 }
 return {rows,next_after_row:cursor,has_more:cursor<last,retention_days:pfd214RetentionDays_()};
}
// Expiry is persisted per deletion, never recalculated when the policy changes.
const PFD214_RETENTION_KEY='PFD214_TRASH_RETENTION_DAYS';
function pfd214RetentionDays_(){
 const n=Number(deviceV210Props_().getProperty(PFD214_RETENTION_KEY)||30);
 if(![7,14,21,30].includes(n))throw Error('TRASH_POLICY_INVALID');return n;
}
function pfd214TrashPolicySet_(d,p){
 if(p.confirmed!==true||![7,14,21,30].includes(p.days))throw Error('TRASH_POLICY_INVALID');
 return withGatewayLockV2_(()=>{deviceV210Owner_(d,p.owner_nonce);verifyFixedResources_();
  deviceV210Props_().setProperty(PFD214_RETENTION_KEY,String(p.days));
  return {retention_days:p.days};
 });
}
// The caller must hold the shared script lock and authorize OWNER or the server-only timer.
function pfd214PurgeOne_(auth,id,version,now,automatic){
 if(!/^(?:[a-f0-9]{32}|[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12})$/i.test(id)||!Number.isSafeInteger(version)||version<1)throw Error('REPORT_CONFIRM_REQUIRED');
 verifyFixedResources_();ensureReportHeadersV140_();
 const sheet=getDataSheet_(),row=findReportRow_(sheet,id);
 if(!row){const receipt=findHardDeleteAuditV1410_(id);if(receipt&&receipt.report.version===version+1)return {report_id:id,deleted:false,already_deleted:true};return {report_id:id,conflict:true,reason:'MISSING'};}
 const range=sheet.getRange(row,1,1,REPORT_HEADERS_V140.length),raw=range.getValues()[0],r=rowToChangeV140_(raw);
 if(!r.deleted||r.report.sku==='__DELETED__'||r.report.version!==version)return {report_id:id,conflict:true,reason:'NOT_CURRENT_TRASH'};
 // Pre-v2.1.4 rows had no expiry. Do not retroactively make them eligible for automatic removal.
 const expiry=Date.parse(String(raw[30]||''));
 if(automatic&&(!Number.isFinite(expiry)||expiry>now))return {report_id:id,conflict:true,reason:'NOT_DUE'};
 const ids=new Set();
 for(const link of raw.slice(9,14)){if(!link)continue;const file=extractDriveFileId_(String(link));if(!file)throw Error('TRASH_IMAGE_LINK_INVALID');ids.add(file);}
 if(ids.size){
  const other=sheet.getRange(2,1,sheet.getLastRow()-1,REPORT_HEADERS_V140.length).getValues();
  for(const v of other){if(String(v[0])===id)continue;for(const link of v.slice(9,14)){if(ids.has(extractDriveFileId_(String(link||''))))throw Error('TRASH_IMAGE_SHARED');}}
  for(const file of ids){const state=inspectImageFileV1410_(file);if(state.exists&&!state.in_scope)throw Error('TRASH_IMAGE_SCOPE_DENIED');}
 }
 // Prevent restoration of an incomplete purge. Retries can finish the same version.
 if(!raw[31]){deviceV210Props_().setProperty('PFD217_TRASH_PURGE_REV',Utilities.getUuid());raw[31]=new Date(now).toISOString();range.setValues([raw]);SpreadsheetApp.flush();}
 const result=hardDeleteReportsV1410_(auth,{reports:[{report_id:id,version}],device_id:auth.device_id||'server',client_time:new Date(now).toISOString()});
 return result.results[0]||{report_id:id,deleted:false,error:'TRASH_PURGE_NO_RECEIPT'};
}
function pfd214OwnerPurge_(d,p){
 if(p.confirmed!==true)throw Error('REPORT_CONFIRM_REQUIRED');
 return withGatewayLockV2_(()=>{deviceV210Owner_(d,p.owner_nonce);const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);return pfd214PurgeOne_(auth,String(p.report_id||''),p.expected_version,Date.now(),false);});
}
// Server-only scheduled handler. No device dispatch. Install a time trigger only
// after the new Gateway has passed deployment validation; never run against fixtures/live rows in CI.
function pfdV214TrashMaintenance(){
 return withGatewayLockV2_(()=>{verifyFixedResources_();ensureReportHeadersV140_();
  const sheet=getDataSheet_(),last=sheet.getLastRow(),now=Date.now();
  if(last<2)return {processed:0};
  const due=sheet.getRange(2,1,last-1,REPORT_HEADERS_V140.length).getValues().filter(v=>v[21]===true&&String(v[4])!=='__DELETED__'&&Number.isFinite(Date.parse(String(v[30]||'')))&&Date.parse(String(v[30]))<=now).sort((a,b)=>Date.parse(String(a[30]))-Date.parse(String(b[30]))).slice(0,5);
  const auth={uid:'server',device_id:'server',profile:{username:'server',role:'admin'}};
  let processed=0,failed=0;for(const v of due){try{const r=pfd214PurgeOne_(auth,String(v[0]),Math.max(1,Number(v[17]||1)),now,true);if(r.deleted===true||r.already_deleted===true)processed++;else failed++;}catch(_){failed++;}}
  return {processed,failed};
 });
}
function deviceV210Dispatch_(request){
 const op=String(request.operation||''),p=request.payload||{},credential=request.device;
 if(op==='enroll')return deviceV210Enroll_(credential);
 const d=deviceV210Get_(credential,['status','owner_start','owner_start_clock','owner_prepare','owner_start_code','owner_forget','owner_cancel_verification','owner_end','devices_list','device_set_status'].includes(op));
 if(op==='status')return deviceV210Public_(d);
 if(op==='owner_start')return deviceV210OwnerStart_(d,p);
 if(op==='owner_start_clock')return deviceV211OwnerStartClock_(d,p);
 if(op==='owner_prepare')return deviceV212OwnerPrepare_(d,p);
 if(op==='owner_start_code')return deviceV212OwnerStartCode_(d,p);
 if(op==='owner_forget')return deviceV212OwnerForget_(d,p);
 if(op==='owner_cancel_verification')return deviceV214CancelVerification_(d,p);
 if(op==='owner_trash_policy_set')return pfd214TrashPolicySet_(d,p);
 if(op==='owner_trash_purge')return pfd214OwnerPurge_(d,p);
 if(op==='local_sync_v218')return pfd218LocalSync_(d,p);
 if(op==='full_sync_preflight_v222')return pfd222Preflight_(d,p);
 if(op==='report_snapshot_v227')return pfd227ReportSnapshot_(d,p);
 if(op==='log_page_v218')return pfd218LogPage_(d,p);
 if(op==='usage_snapshot_v218')return pfd218UsageUpsert_(d,p);
 if(op==='audit_view_v217')return withGatewayLockV2_(()=>{const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);deviceV213RequireHistory_(deviceV210Read_(d.device_id));return pfd217AuditView_(p);});
 if(op==='trash_view_v217')return withGatewayLockV2_(()=>{const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);return pfd217TrashView_(p);});
 if(['owner_end','devices_list','device_set_status'].includes(op))return deviceV210Manage_(d,p,op);
 verifyFixedResources_();
 const auth=deviceV210Auth_(d);
 switch(op){
  case 'rust_create_report_v2':return rustV2Create_(auth,p);
  case 'rust_edit_report_v2':return rustEditReportV2_(auth,p);
  case 'rust_commit_catalog_v2':return rustCommitCatalogV2_(auth,p);
  case 'rust_sync_pages_v2':return p.products_after!=null?pfd214ApprovedProductMaintenance_(auth,p,false):withGatewayLockV2_(()=>rustSyncPagesV2_(auth,p));
  case 'sku_source_refresh':return pfd214ApprovedProductMaintenance_(auth,{products_after:p.products_after},true);
  case 'pull_changes':return withGatewayLockV2_(()=>pullReportChangesV1410_(p));
  case 'pull_products':return withGatewayLockV2_(()=>pullProductsV140_(p));
  case 'sku_source_status':return {sku_source:pfd214SkuMeta_()};
  case 'get_image':return getImage_(String(p.file_id||''),p.include_modified===true);
  case 'get_images_batch_v227':return pfd227GetImagesBatch_(auth,p);
  case 'list_audit':return withGatewayLockV2_(()=>{deviceV210AssertApproved_(auth);deviceV213RequireHistory_(deviceV210Read_(d.device_id));verifyFixedResources_();return listAuditV140_(p);});
  case 'append_audit':{
   // Client telemetry may not forge business or owner events.
   if(!['USAGE_SNAPSHOT_V146','DEVICE_SESSION_OPEN','SKU_IMPORT_LOCAL'].includes(p.action)||!(/^[a-f0-9]{32}$/.test(String(p.event_id||''))))throw Error('AUDIT_EVENT_DENIED');
   return withGatewayLockV2_(()=>({...appendAuditV140_(auth,{...p,event_id:'PFD210_CLIENT_'+d.device_id+'_'+p.event_id,device_id:d.device_id,session_id:''}),event_id:p.event_id}));
  }
  case 'upload_log':verifyFixedResources_();return uploadLogV140_(auth,p);
  case 'soft_delete':return deviceV210Soft_(auth,p,false);
  case 'restore':return deviceV210Soft_(auth,p,true);
  case 'trash':return withGatewayLockV2_(()=>deviceV210Trash_(p));
  default:throw Error('DEVICE_OPERATION_DENIED');
 }
}

 // PFD-021: one request, bounded original-byte budget. Device dispatch verifies
 // the fixed resources and the credential before reaching this read-only helper.
 function pfd227GetImagesBatch_(auth,p){
  const items=p.items,normalLimit=4000000,hardLimit=40*1024*1024,delta=p.delta===true;
  if(!Array.isArray(items)||items.length<1||items.length>10)throw Error('IMAGE_BATCH_INVALID');
  const seen=new Set();
  let planned=0;
  for(const x of items){
   if(!x||typeof x.file_id!=='string'||!/^[A-Za-z0-9_-]{1,200}$/.test(x.file_id)||seen.has(x.file_id)||
      (!(delta&&x.size==null)&&(!Number.isSafeInteger(x.size)||x.size<1||x.size>hardLimit))||
      (x.modified!=null&&(!Number.isSafeInteger(x.modified)||x.modified<0))||
      (x.sha256!=null&&x.sha256!==''&&(typeof x.sha256!=='string'||!/^[0-9a-f]{64}$/i.test(x.sha256))))throw Error('IMAGE_BATCH_INVALID');
   seen.add(x.file_id);planned+=x.size||0;
  }
  const limit=items.length===1?hardLimit:normalLimit;
  if(!delta&&planned>limit)throw Error('IMAGE_BATCH_TOO_LARGE');
  let used=0,served=0;
  const results=[];
  for(const x of items){
   // A device revoked while the batch is running cannot read the remaining files.
   deviceV210AssertApproved_(auth);
   let result={file_id:x.file_id,status:'error',error_code:'IMAGE_READ_FAILED'};
   try{
    const file=DriveApp.getFileById(x.file_id);
    assertHasParent_(file,CFG.IMAGE_FOLDER_ID,'Ảnh hư hỏng');
    const size=file.getSize(),modified=file.getLastUpdated().getTime();
    if(!Number.isSafeInteger(size)||size<1||size>hardLimit||(x.size!=null&&size!==x.size)||(x.modified!=null&&modified!==x.modified)){
     result.error_code='IMAGE_METADATA_CHANGED';
    }else if(size>limit-used&&!(delta&&served===0&&used===0)){
     result=delta?{file_id:x.file_id,status:'deferred'}:{file_id:x.file_id,status:'error',error_code:'IMAGE_BATCH_BYTE_LIMIT'};
    }else{
     const blob=file.getBlob(),bytes=blob.getBytes();
     // Recheck metadata and exact bytes after reading; never trust client sizes.
     if(bytes.length!==size||file.getSize()!==size||file.getLastUpdated().getTime()!==modified){
      result.error_code='IMAGE_METADATA_CHANGED';
     }else{
      assertHasParent_(file,CFG.IMAGE_FOLDER_ID,'Ảnh hư hỏng');
      const sha256=sha256BytesV140_(bytes);
      if(x.sha256&&sha256!==x.sha256.toLowerCase()){
       result.error_code='IMAGE_HASH_CHANGED';
      }else{
       deviceV210AssertApproved_(auth);
       used+=size;served++;
       result={file_id:x.file_id,status:'ok',size,modified,sha256,mime_type:blob.getContentType()||'application/octet-stream',data_base64:Utilities.base64Encode(bytes)};
      }
     }
    }
   }catch(e){
    // Do not mask device revocation or quota errors as a retryable per-file miss.
    if(/DEVICE_REVOKED|quota|rate.?limit|too many|resource.exhausted|limit exceeded|service invoked/i.test(String(e&&e.message||e)))throw e;
   }
   results.push(result);
  }
  return {schema:1,items:results,original_bytes:used};
 }
