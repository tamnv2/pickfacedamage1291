// E309 contract. The receiver lives in the scoped Pickface Gateway.
// OWNER-approved E309 scope: backend-only GET /info and /catalog; no other external access.
const PFD214_SKU_NAMESPACE='https://inventory.supra.cc.cd/api/integrations/pickface1291/v1/sku-master';
const PFD214_SKU_META='PFD214_SKU_SOURCE_META';
const PFD214_SKU_LEASE='PFD214_SKU_SOURCE_LEASE';
const PFD214_SKU_DIRTY='PFD214_SKU_SOURCE_DIRTY';
const PFD214_SKU_DUE='PFD214_SKU_NEXT_CHECK_MS';
const PFD214_TRASH_DUE='PFD214_TRASH_NEXT_CHECK_MS';
const PFD214_INTERVAL_MS=60*60*1000;
const PFD214_SOURCE_SCHEMA=2;
const PFD214_SKU_SOURCE='D173 – Báo hàng / Confirm Picklist';
const PFD214_SKU_HEADERS=['D173 Name','D173 Base Units','D173 Updated At','D173 Active'];
// SKU is an opaque string in E309, not an eight-digit integer. Preserve exact IDs.
function pfd214SkuId_(v){return typeof v==='string'&&v.length>0&&v.length<=128&&v.trim()===v&&!/^[=+@-]/.test(v)&&!/[\x00-\x1f\x7f]/.test(v);}
function pfd214SkuText_(v,max,field){if(typeof v!=='string')throw Error('SKU_SOURCE_'+field+'_TYPE');const s=v.replace(/[\t\r\n]+/g,' ').trim();if(!s||s.length>max||/[\x00-\x1f\x7f]/.test(s))throw Error('SKU_SOURCE_'+field+'_INVALID');if(/^[=+@-]/.test(s))throw Error('SKU_SOURCE_'+field+'_FORMULA_PREFIX');return s;}
function pfd214SkuRow_(item){if(!item||!pfd214SkuId_(item.sku))throw Error('SKU_SOURCE_SKU_INVALID');const product_name=pfd214SkuText_(item.product_name,500,'NAME'),base_unit=pfd214SkuText_(item.base_units,100,'UNIT');let source_updated_at;try{source_updated_at=pfd214SkuTime_(item.updated_at);}catch(_){throw Error('SKU_SOURCE_ROW_TIMESTAMP_INVALID');}return {sku:item.sku,product_name,base_unit,source_updated_at:source_updated_at||''};}
function pfd214SkuTime_(v){if(v==null)return null;if(typeof v!=='string'||!Number.isFinite(Date.parse(v)))throw Error('SKU_SOURCE_TIMESTAMP_INVALID');return v;}
function pfd214SkuInfo_(v){
 if(!v||!Number.isSafeInteger(v.count)||v.count<1||v.count>100000||typeof v.version!=='string'||!v.version||v.version.length>512||/[\x00-\x1f]/.test(v.version))throw Error('SKU_SOURCE_INFO_INVALID');
 if(v.day_ready!==true||typeof v.last_full_day!=='string'||!v.last_full_day)throw Error('SKU_SOURCE_NOT_READY');
 if(v.base_units_available!==true||v.base_units_count!==v.count||v.base_units_missing_count!==0)throw Error('SKU_SOURCE_UNITS_INCOMPLETE');
 return {version:v.version,count:v.count,base_units_count:v.base_units_count,base_units_available:true,day_ready:true,data_changed_at:pfd214SkuTime_(v.data_changed_at),last_agent_success_at:pfd214SkuTime_(v.last_agent_success_at),last_agent_slot:typeof v.last_agent_slot==='string'&&/^[A-Z0-9_]{1,40}$/.test(v.last_agent_slot)?v.last_agent_slot:null};
}
function pfd214StageSkuFull_(getJson,cached,clock){
 if(typeof getJson!=='function'||typeof clock!=='function')throw Error('SKU_SOURCE_TRANSPORT_REQUIRED');
 const before=pfd214SkuInfo_(getJson('/info')),checked_at=new Date(clock()).toISOString();
 if(cached&&cached.valid===true&&cached.version===before.version&&cached.count===before.count)return {unchanged:true,...before,checked_at};
 const rows=[],seen=new Set(),cursors=new Set();let after='',entry_eligible_count=0;
 for(let pageNo=0;pageNo<101;pageNo++){
  const page=getJson('/catalog?version='+encodeURIComponent(before.version)+'&limit=1000'+(after?'&after='+encodeURIComponent(after):''));
  if(!page||page.version!==before.version||page.count!==before.count||!Array.isArray(page.items)||page.items.length>1000||!(page.next_after===null||typeof page.next_after==='string'))throw Error('SKU_SOURCE_PAGE_INVALID');
  let last=after;
  for(const item of page.items){
   const row=pfd214SkuRow_(item);if(seen.has(row.sku))throw Error('SKU_SOURCE_DUPLICATE');
   last=row.sku;seen.add(row.sku);rows.push(row);if(/^\d{8}$/.test(row.sku))entry_eligible_count++;
   if(rows.length>before.count)throw Error('SKU_SOURCE_COUNT_MISMATCH');
  }
  if(page.next_after===null){
   const end=pfd214SkuInfo_(getJson('/info'));
   if(end.version!==before.version||end.count!==before.count||rows.length!==before.count||seen.size!==before.count)throw Error('SKU_SOURCE_CHANGED_DURING_PULL');
   return {unchanged:false,...end,checked_at,last_successful_fetch_at:new Date(clock()).toISOString(),entry_eligible_count,non_entry_count:rows.length-entry_eligible_count,source_schema:PFD214_SOURCE_SCHEMA,rows};
  }
  if(!page.items.length||!pfd214SkuId_(page.next_after)||page.next_after!==last||page.next_after===after||cursors.has(page.next_after))throw Error('SKU_SOURCE_CURSOR_INVALID');
  cursors.add(page.next_after);after=page.next_after;
 }
 throw Error('SKU_SOURCE_PAGE_LIMIT');
}
// Single in-memory staged merge; the first 8 columns retain the legacy contract.
// Last known source fields detect real source changes independently of manual edits.
// Source-only membership changes do not delete local products or report history.
function pfd214PlanSkuMerge_(localRows,snapshot,seq,now){
 if(!snapshot||snapshot.unchanged||!Array.isArray(snapshot.rows)||snapshot.rows.length!==snapshot.count||!Number.isSafeInteger(seq)||seq<0)throw Error('SKU_SOURCE_SNAPSHOT_REQUIRED');
 const rows=localRows.map(r=>{const a=r.slice(0,12);while(a.length<12)a.push('');return a;}),bySku=new Map(),active=new Set();let changed=0,metadataChanged=false;
 for(let i=0;i<rows.length;i++){const key=String(rows[i][0]||'');if(!key)continue;if(bySku.has(key))throw Error('SKU_LOCAL_DUPLICATE');bySku.set(key,i);const n=Number(rows[i][6]||0);if(!Number.isSafeInteger(n)||n<0)throw Error('SKU_LOCAL_SEQUENCE_INVALID');seq=Math.max(seq,n);}
 for(const r of snapshot.rows){
  if(active.has(r.sku))throw Error('SKU_SOURCE_DUPLICATE');active.add(r.sku);
  let i=bySku.get(r.sku);if(i===undefined){i=rows.length;rows.push([r.sku,r.product_name,r.base_unit,now,now,PFD214_SKU_SOURCE,++seq,'D173',r.product_name,r.base_unit,r.source_updated_at,true]);bySku.set(r.sku,i);changed++;metadataChanged=true;continue;}
  const old=rows[i];
  // A source version-only change must not erase a later manual override.
  const nameChanged=old[8]!==r.product_name,unitChanged=old[9]!==r.base_unit;
  const nextName=nameChanged?r.product_name:String(old[1]||''),nextUnit=unitChanged?r.base_unit:String(old[2]||'');
  if(String(old[1]||'')!==nextName||String(old[2]||'')!==nextUnit){
   old[1]=nextName;old[2]=nextUnit;old[4]=now;old[5]=PFD214_SKU_SOURCE;old[6]=++seq;old[7]='D173';changed++;
  }
  if(nameChanged||unitChanged||old[10]!==r.source_updated_at||old[11]!==true)metadataChanged=true;
  old[8]=r.product_name;old[9]=r.base_unit;old[10]=r.source_updated_at;old[11]=true;
 }
 for(const r of rows){if(r[11]===true&&!active.has(String(r[0]))){r[11]=false;metadataChanged=true;}}
 return {rows,changed,metadataChanged,seq};
}
function pfd214SkuMeta_(){
 const props=PropertiesService.getScriptProperties();const raw=props.getProperty(PFD214_SKU_META);if(!raw)return {status:'NOT_CONNECTED'};
 try{const m=JSON.parse(raw);return m&&typeof m==='object'?m:{status:'INVALID_METADATA'};}catch(_){return {status:'INVALID_METADATA'};}
}
// No secret or response body is emitted; immutable host, no redirect, GET only.
// The exact namespace and two GET paths are the approved scope.
function pfd214SkuTransport_(path){
 const props=PropertiesService.getScriptProperties();
 if(path!=='/info'){const m=/^\/catalog\?version=([^&]+)&limit=1000(?:&after=([^&]+))?$/.exec(path);if(!m)throw Error('SKU_SOURCE_PATH_INVALID');let version,cursor;try{version=decodeURIComponent(m[1]);cursor=m[2]===undefined?null:decodeURIComponent(m[2]);}catch(_){throw Error('SKU_SOURCE_PATH_INVALID');}if(!version||version.length>512||/[\x00-\x1f]/.test(version)||encodeURIComponent(version)!==m[1]||(cursor!==null&&(!pfd214SkuId_(cursor)||encodeURIComponent(cursor)!==m[2])))throw Error('SKU_SOURCE_PATH_INVALID');}
 const key=props.getProperty('PICKFACE_SKU_KEY')||'';
 if(!/^pfd1291_[a-f0-9]{64}$/.test(key))throw Error('SKU_SOURCE_KEY_MISSING');
 let response;try{response=UrlFetchApp.fetch(PFD214_SKU_NAMESPACE+path,{method:'get',headers:{Authorization:'Bearer '+key,Accept:'application/json'},followRedirects:false,validateHttpsCertificates:true,muteHttpExceptions:true});}catch(_){throw Error('SKU_SOURCE_NETWORK');}
 const status=response.getResponseCode();if(status!==200)throw Error('SKU_SOURCE_HTTP_'+status);
 const body=response.getContentText();if(body.length>8*1024*1024)throw Error('SKU_SOURCE_BODY_LIMIT');
 try{return JSON.parse(body);}catch(_){throw Error('SKU_SOURCE_JSON_INVALID');}
}
function pfd214SkuCommit_(snapshot,cached,now){
 const props=PropertiesService.getScriptProperties();
 if(snapshot.unchanged){const m={...cached,...snapshot,status:'OK',valid:true};delete m.unchanged;props.setProperty(PFD214_SKU_META,JSON.stringify(m));return m;}
 verifyFixedResources_();
 const sheet=getOrCreateSheetV140_('SKU_Catalog',PRODUCT_HEADERS_V140);
 const cols=PRODUCT_HEADERS_V140.length+PFD214_SKU_HEADERS.length;
 if(sheet.getMaxColumns()<cols)sheet.insertColumnsAfter(sheet.getMaxColumns(),cols-sheet.getMaxColumns());
 const last=sheet.getLastRow(),local=last>=2?sheet.getRange(2,1,last-1,cols).getValues():[];
 const seq=Number(props.getProperty('PRODUCT_CHANGE_SEQ_V140')||0);
 const plan=pfd214PlanSkuMerge_(local,snapshot,seq,now);
 // Publish the monotone high-water mark before row write. Failure can leave a gap,
 // never a hidden newer row behind a falsely unchanged cursor. All clients use actual rows.
 if(plan.changed||plan.metadataChanged){
  if(sheet.getMaxRows()<plan.rows.length+1)sheet.insertRowsAfter(sheet.getMaxRows(),plan.rows.length+1-sheet.getMaxRows());
  sheet.getRange(2,1,plan.rows.length,3).setNumberFormat('@');
  sheet.getRange(2,9,plan.rows.length,3).setNumberFormat('@');
  sheet.getRange(1,9,1,4).setValues([PFD214_SKU_HEADERS]);
  props.setProperty(PFD214_SKU_DIRTY,'1');
  props.setProperty('PRODUCT_CHANGE_SEQ_V140',String(plan.seq));
  sheet.getRange(2,1,plan.rows.length,cols).setValues(plan.rows);
  SpreadsheetApp.flush();
 }
 const {rows,unchanged,...meta}=snapshot;
 const m={...meta,valid:true,status:'OK',changed:plan.changed};
 props.setProperty(PFD214_SKU_META,JSON.stringify(m));props.deleteProperty(PFD214_SKU_DIRTY);return m;
}
// Timer/single-flight job. Fetch outside the shared report lock, then re-read and
// merge current catalog under lock; manual updates and report writes remain serialized.
function pfdV214SkuMaintenance(force){
 const props=PropertiesService.getScriptProperties();
 const started=Date.now(),token=Utilities.getUuid();
 const due=Number(props.getProperty(PFD214_SKU_DUE)||0),previous=pfd214SkuMeta_();
 const needsSchema=previous.source_schema!==PFD214_SOURCE_SCHEMA&&previous.attempt_schema!==PFD214_SOURCE_SCHEMA;
 if(force!==true&&!needsSchema&&due>started)return previous;
 const lease=withGatewayLockV2_(()=>{verifyFixedResources_();let old={};try{old=JSON.parse(props.getProperty(PFD214_SKU_LEASE)||'{}');}catch(_){}
  if(Number(old.until||0)>started)return false;
  const next=Number(props.getProperty(PFD214_SKU_DUE)||0);
  if(force!==true&&!needsSchema&&next>started)return false;
  if((force===true||needsSchema)&&Number(props.getProperty('PFD214_SKU_LAST_ATTEMPT_MS')||0)+60000>started)return false;
  props.setProperty('PFD214_SKU_LAST_ATTEMPT_MS',String(started));props.setProperty(PFD214_SKU_LEASE,JSON.stringify({token,until:started+360000}));props.setProperty(PFD214_SKU_DUE,String(started+PFD214_INTERVAL_MS));return true;});
 if(!lease)return pfd214SkuMeta_();
 try{
  const cached=pfd214SkuMeta_();if(props.getProperty(PFD214_SKU_DIRTY)==='1'||cached.source_schema!==PFD214_SOURCE_SCHEMA)cached.valid=false;
  const snapshot=pfd214StageSkuFull_(pfd214SkuTransport_,cached,Date.now);
  return withGatewayLockV2_(()=>{const cur=JSON.parse(props.getProperty(PFD214_SKU_LEASE)||'{}');if(cur.token!==token||Date.now()>=cur.until)throw Error('SKU_SOURCE_LEASE_EXPIRED');const meta=pfd214SkuCommit_(snapshot,cached,new Date().toISOString());pfd223SkuReceipt_(force,started,meta.status,meta.count,snapshot.unchanged?0:meta.changed);return meta;});
 }catch(e){
  const msg=String(e&&e.message||''),status=/^SKU_SOURCE_[A-Z0-9_]+$/.test(msg)?msg:'SKU_SOURCE_FAILED';
  return withGatewayLockV2_(()=>{const cur=JSON.parse(props.getProperty(PFD214_SKU_LEASE)||'{}');if(cur.token===token){const meta={...pfd214SkuMeta_(),status,attempt_schema:PFD214_SOURCE_SCHEMA,last_attempt_at:new Date().toISOString()};props.setProperty(PFD214_SKU_META,JSON.stringify(meta));pfd223SkuReceipt_(force,started,status,null,null);if(status!=='SKU_SOURCE_HTTP_401'&&status!=='SKU_SOURCE_HTTP_403'&&status!=='SKU_SOURCE_KEY_MISSING')props.setProperty(PFD214_SKU_DUE,String(Date.now()+5*60*1000));return meta;}return {status:'SKU_SOURCE_LEASE_EXPIRED'};});
 }finally{withGatewayLockV2_(()=>{const cur=JSON.parse(props.getProperty(PFD214_SKU_LEASE)||'{}');if(cur.token===token)props.deleteProperty(PFD214_SKU_LEASE);});}
}
// Optional independent time trigger and approved-client fallback share due checks.
function pfd214TrashIfDue_(){const props=PropertiesService.getScriptProperties(),now=Date.now();if(Number(props.getProperty(PFD214_TRASH_DUE)||0)>now)return {processed:0,skipped:true};const claimed=withGatewayLockV2_(()=>{if(Number(props.getProperty(PFD214_TRASH_DUE)||0)>now)return false;props.setProperty(PFD214_TRASH_DUE,String(now+PFD214_INTERVAL_MS));return true;});return claimed?pfdV214TrashMaintenance():{processed:0,skipped:true};}
function pfdV214Maintenance(){let sku={status:'SKU_SOURCE_FAILED'},trash={processed:0,failed:0};try{sku=pfdV214SkuMaintenance(false);}catch(_){}try{trash=pfd214TrashIfDue_();}catch(_){trash.failed=1;}return {sku_status:sku.status,trash_processed:trash.processed||0,trash_failed:trash.failed||0};}
function pfd214ApprovedProductMaintenance_(auth,p,force){deviceV210AssertApproved_(auth);if(!Number.isSafeInteger(p.products_after)||p.products_after<0)throw Error('SKU_CURSOR_INVALID');try{pfdV214SkuMaintenance(force===true);}catch(_){}try{pfd214TrashIfDue_();}catch(_){}return withGatewayLockV2_(()=>rustSyncPagesV2_(auth,p));}
// Anonymous health exposes a boolean only, never source or business data.
function pfd214SkuReady_(){const meta=pfd214SkuMeta_();return meta.valid===true&&meta.status==='OK'&&meta.source_schema===PFD214_SOURCE_SCHEMA&&typeof meta.last_successful_fetch_at==='string';}

// Owner-only Apps Script editor function; never exposed as a public operation.
function pfdV214SkuRetryNow(){const m=pfdV214SkuMaintenance(true);console.log(JSON.stringify({status:m.status||'UNKNOWN',count:m.count||0,base_units_count:m.base_units_count||0,entry_eligible_count:m.entry_eligible_count||0,non_entry_count:m.non_entry_count||0}));return {status:m.status||'UNKNOWN'};}

function pfd223SkuReceipt_(force,started,status,count,changed){PropertiesService.getScriptProperties().setProperty('PFD223_SKU_'+(force===true?'MANUAL':'AUTO'),JSON.stringify({started_at:new Date(started).toISOString(),finished_at:new Date().toISOString(),status,count:count??null,changed:changed??null}));}
function pfd223SkuReceipts_(){const props=PropertiesService.getScriptProperties(),out={};for(const mode of ['AUTO','MANUAL']){try{out[mode.toLowerCase()]=JSON.parse(props.getProperty('PFD223_SKU_'+mode)||'null')}catch(_){out[mode.toLowerCase()]=null}}return out;}
