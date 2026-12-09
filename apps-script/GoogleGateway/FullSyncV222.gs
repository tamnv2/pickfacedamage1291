// Read-only preflight: no business data or image bodies are returned.
// The source is the fixed Pickface spreadsheet and its fixed child folders only.
function pfd222Bytes_(v){return v.length===0?0:Utilities.newBlob(JSON.stringify(v),'application/json').getBytes().length;}
function pfd222FolderMeta_(folderId){
 const folder=DriveApp.getFolderById(folderId);assertHasParent_(folder,CFG.ROOT_FOLDER_ID,'Thư mục đồng bộ local');
 const out=new Map();let page='';
 for(let n=0;n<200;n++){
  const q="'"+folderId+"' in parents and trashed = false";
  const url='https://www.googleapis.com/drive/v3/files?q='+encodeURIComponent(q)+'&fields='+encodeURIComponent('nextPageToken,files(id,size,modifiedTime,mimeType)')+'&pageSize=1000&supportsAllDrives=true&includeItemsFromAllDrives=true'+(page?'&pageToken='+encodeURIComponent(page):'');
  const response=UrlFetchApp.fetch(url,{method:'get',headers:{Authorization:'Bearer '+ScriptApp.getOAuthToken()},muteHttpExceptions:true});
  if(response.getResponseCode()!==200)throw Error('FULL_SYNC_METADATA_FAILED');
  const v=JSON.parse(response.getContentText());if(!Array.isArray(v.files))throw Error('FULL_SYNC_METADATA_INVALID');
  for(const f of v.files){const size=Number(f.size),modified=Date.parse(f.modifiedTime);if(/^[A-Za-z0-9_-]{1,200}$/.test(String(f.id))&&Number.isSafeInteger(size)&&size>=0&&Number.isSafeInteger(modified)&&modified>=0)out.set(f.id,{size,modified,mime_type:String(f.mimeType||'')});}
  page=String(v.nextPageToken||'');if(!page)return out;
 }
 throw Error('FULL_SYNC_METADATA_TOO_LARGE');
}
function pfd222Rows_(sheet,width){const n=sheet?sheet.getLastRow():0;return n>1?sheet.getRange(2,1,n-1,width).getValues():[];}
function pfd222Preflight_(d,p){
 const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);verifyFixedResources_();
 const reportDays=pfd223ReportDays_(p.report_days),now=Date.now(),known=pfd223Known_(p.report_known);
 const pc=Number(p.products_after),rc=Number(p.reports_after);
 if(!Number.isSafeInteger(pc)||pc<0||!Number.isSafeInteger(rc)||rc<0)throw Error('FULL_SYNC_CURSOR_INVALID');
 const snapshot=withGatewayLockV2_(()=>{
  deviceV210AssertApproved_(auth);requireReportReadPermissionV140_(auth.profile);
  const owner=p.include_owner===true&&deviceV210Read_(d.device_id).ever_owner===true;
  const book=SpreadsheetApp.openById(CFG.SPREADSHEET_ID);
  const reports=pfd222Rows_(getDataSheet_(),REPORT_HEADERS_V140.length).filter(r=>String(r[0]||'').trim()).map(rowToChangeV140_);
  const products=pfd222Rows_(book.getSheetByName('SKU_Catalog'),PRODUCT_HEADERS_V140.length).filter(r=>String(r[0]||'').trim()&&Number(r[6]||0)>pc).map(r=>({sku:String(r[0]||''),product_name:String(r[1]||''),base_unit:String(r[2]||''),first_seen_at:asIsoV140_(r[3]),last_seen_at:asIsoV140_(r[4]),source_file:String(r[5]||''),change_seq:Number(r[6]||0)}));
  const tombstones=hardDeleteAuditChangesV1410_(p.verify_source_v227===true?0:rc,true);
  const changes=reports.filter(r=>r.change_seq>rc).concat(tombstones.filter(r=>r.change_seq>rc)).map(c=>pfd223ScopeChange_(c,reportDays,now,known));
  const props=PropertiesService.getScriptProperties(),seq=props.getProperty('REPORT_CHANGE_SEQ_V140'),days=pfd214RetentionDays_(),rev=props.getProperty('PFD217_TRASH_PURGE_REV')||'0';
  const version=seq===null?null:String(seq)+':'+days+':'+rev;
  const trash=version!==null&&p.trash_version===version?[]:reports.filter(r=>r.deleted&&r.report.sku!=='__DELETED__');
  const data={products:{count:products.length,bytes:pfd222Bytes_(products)},reports:{count:changes.length,bytes:pfd222Bytes_(changes)},trash:{count:trash.length,bytes:pfd222Bytes_(trash)},audit:{count:0,bytes:0},usage:{count:0,bytes:0}};
  if(owner){
   deviceV213RequireHistory_(deviceV210Read_(d.device_id));
   const rows=pfd222Rows_(book.getSheetByName('AuditHistory'),AUDIT_HEADERS_V140.length),generation=props.getProperty('PFD217_AUDIT_RESET')||'0',a=p.audit||{};
   let after=Number(a.after_row||1);if(!Number.isSafeInteger(after)||after<1)throw Error('FULL_SYNC_AUDIT_CURSOR_INVALID');
   if(a.generation!==generation||after>rows.length+1||(after>1&&String(rows[after-2][0]||'')!==String(a.tail||'')))after=1;
   const entries=rows.slice(after-1).map(pfd217AuditRow_);data.audit={count:entries.length,bytes:pfd222Bytes_(entries)};
   const usageVersion=props.getProperty('PFD218_USAGE_VERSION')||'0';if(usageVersion!==p.usage_version){const entries=pfd222Rows_(book.getSheetByName('UsageSnapshots218'),AUDIT_HEADERS_V140.length).map(pfd217AuditRow_);data.usage={count:entries.length,bytes:pfd222Bytes_(entries)};}
  }
  const refs=new Map();let invalid=0;
  for(const r of reports){if(r.report.sku==='__DELETED__'||(!r.deleted&&!pfd223InReportRange_(r.report,reportDays,now)))continue;for(const im of r.images||[]){const id=String(im.file_id||''),sha=String(im.sha256||'').toLowerCase();if(!/^[A-Za-z0-9_-]{1,200}$/.test(id)){invalid++;continue;}const prior=refs.get(id);if(prior&&prior.sha256&&sha&&prior.sha256!==sha)throw Error('FULL_SYNC_IMAGE_CONFLICT');refs.set(id,{file_id:id,sha256:sha||prior?.sha256||''});}}
  const report_state=p.verify_source_v227===true?pfd227ReportState_(reports,tombstones,reportDays,now,seq).state:null;
  return {owner,data,refs,invalid,report_state};
 });
 const images=[],missing=[];const metadata=pfd222FolderMeta_(CFG.IMAGE_FOLDER_ID);
 for(const ref of snapshot.refs.values()){const m=metadata.get(ref.file_id);if(!m){missing.push(ref.file_id);continue;}images.push({...ref,size:m.size,modified:m.modified});}
 const logs=[];if(snapshot.owner){for(const [id,m] of pfd222FolderMeta_(CFG.LOG_FOLDER_ID)){if(m.mime_type==='text/plain'&&m.size<=8*1024*1024)logs.push({id,size:m.size,modified:m.modified});}}
 deviceV210AssertApproved_(auth);if(snapshot.owner)deviceV213RequireHistory_(deviceV210Read_(d.device_id));
 return {schema:1,image_batch_v227:true,report_days:reportDays,ever_owner:snapshot.owner,data:snapshot.data,images,missing_images:missing.length+snapshot.invalid,logs,...(snapshot.report_state?{report_state:snapshot.report_state}:{})};
}

// Read-only source comparison is opt-in for v2.2.7, not a change to the
// existing C# or Rust delta contract. Canonical field arrays avoid object-key
// order differences across V8 and Rust. The digest is of authorized active rows.
const PFD227_REPORT_FIELDS=['report_id','occurred_date','hour','minute','shift','sku','product_name','location','quantity','base_unit','created_at','created_by','version','updated_at','updated_by'];
function pfd227ReportCanonical_(r,images){
 const txt=x=>x==null?'':String(x);
 return [PFD227_REPORT_FIELDS.map(k=>txt(r[k])),(images||[]).map(im=>['sequence','url','file_id','sha256'].map(k=>txt(im[k])))];
}
function pfd227ReportState_(reports,tombstones,days,now,raw){
 let cursor=0;const seen=new Set(),active=[];
 for(const x of [...reports,...tombstones]){
  const n=x.change_seq;if(!Number.isSafeInteger(n)||n<0)throw Error('REPORT_SOURCE_SEQUENCE_INVALID');cursor=Math.max(cursor,n);
 }
 if(raw!==null){const n=Number(raw);if(!Number.isSafeInteger(n)||n<cursor)throw Error('REPORT_SOURCE_COUNTER_INCONSISTENT');cursor=n;}
 for(const x of reports){
  const id=String(x.report.report_id||'');if(!id||seen.has(id))throw Error('REPORT_SOURCE_ID_CONFLICT');seen.add(id);
  if(x.deleted||x.report.sku==='__DELETED__'||!pfd223InReportRange_(x.report,days,now))continue;
  active.push(x);
 }
 active.sort((a,b)=>a.report.report_id<b.report.report_id?-1:a.report.report_id>b.report.report_id?1:0);
 const digest=sha256TextV140_(JSON.stringify(active.map(x=>pfd227ReportCanonical_(x.report,x.images))));
 return {state:{schema:1,days,cursor,count:active.length,digest},active};
}
function pfd227ReportSnapshot_(d,p){
 const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);verifyFixedResources_();
 const days=pfd223ReportDays_(p.report_days),offset=p.offset;
 if(!Number.isSafeInteger(offset)||offset<0||!Number.isSafeInteger(p.expected_cursor)||p.expected_cursor<0||!/^[a-f0-9]{64}$/.test(String(p.expected_digest||'')))throw Error('REPORT_SNAPSHOT_INVALID');
 return withGatewayLockV2_(()=>{
  deviceV210AssertApproved_(auth);requireReportReadPermissionV140_(auth.profile);
  const reports=pfd222Rows_(getDataSheet_(),REPORT_HEADERS_V140.length).filter(r=>String(r[0]||'').trim()).map(rowToChangeV140_);
  const raw=PropertiesService.getScriptProperties().getProperty('REPORT_CHANGE_SEQ_V140');
  const tombstones=raw===null?hardDeleteAuditChangesV1410_(0,true):[];
  const {state,active}=pfd227ReportState_(reports,tombstones,days,Date.now(),raw);
  if(state.digest!==p.expected_digest||state.cursor!==p.expected_cursor||offset>state.count)throw Error('REPORT_SNAPSHOT_CHANGED');
  let count=Math.min(150,state.count-offset),rows=active.slice(offset,offset+count);
  while(pfd222Bytes_(rows)>1500000&&count>1){count=Math.ceil(count/2);rows=active.slice(offset,offset+count);}
  if(pfd222Bytes_(rows)>1500000)throw Error('REPORT_SNAPSHOT_ROW_TOO_LARGE');
  deviceV210AssertApproved_(auth);
  return {state,offset,next_offset:offset+count,has_more:offset+count<state.count,rows};
 });
}
