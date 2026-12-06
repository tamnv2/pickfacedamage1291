// Local-first cursor protocol. Existing C# and v217 endpoints are unchanged.
function pfd218AuditPage_(p){
 const sheet=getOrCreateSheetV140_('AuditHistory',AUDIT_HEADERS_V140),last=Math.max(1,sheet.getLastRow());
 const generation=PropertiesService.getScriptProperties().getProperty('PFD217_AUDIT_RESET')||'0';
 let after=Number(p.after_row||1);
 if(!Number.isSafeInteger(after)||after<1)throw Error('AUDIT_CURSOR_INVALID');
 let reset=p.generation!==generation||after>last||(after>1&&String(sheet.getRange(after,1).getValue()||'')!==String(p.tail||''));
 if(reset)after=1;
 const count=Math.min(200,last-after),raw=count?sheet.getRange(after+1,1,count,AUDIT_HEADERS_V140.length).getValues():[];
 const entries=raw.map(pfd217AuditRow_);
 const next=after+count,tail=count?entries[entries.length-1].event_id:(after>1?String(p.tail||''):'');
 if(entries.some(x=>!x.event_id))throw Error('AUDIT_ROW_INVALID');
 return {generation,reset,after_row:after,next_row:next,tail,entries,has_more:next<last,total_rows:last-1};
}
function pfd218TrashAll_(p){
 const props=PropertiesService.getScriptProperties(),seq=props.getProperty('REPORT_CHANGE_SEQ_V140'),days=pfd214RetentionDays_(),rev=props.getProperty('PFD217_TRASH_PURGE_REV')||'0';
 const version=seq===null?null:String(seq)+':'+days+':'+rev;
 if(version!==null&&p.if_version===version)return {version,not_modified:true};
 // One read per physical row page; no request when the server version is unchanged.
 let after=1,rows=[];
 for(let n=0;n<100;n++){
  const page=deviceV210Trash_({after_row:after});
  rows.push(...page.rows);
  if(rows.length>10000)throw Error('TRASH_TOO_LARGE');
  if(!page.has_more)return {version,rows,has_more:false,retention_days:days};
  if(page.next_after_row<=after)throw Error('TRASH_CURSOR_INVALID');
  after=page.next_after_row;
 }
 throw Error('TRASH_TOO_LARGE');
}
function pfd218LocalSync_(d,p){
 const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);verifyFixedResources_();
 // Maintenance is source-scoped and internally rate-limited, never called for a report-only request.
 if(p.products_after!=null){try{pfdV214SkuMaintenance(false);}catch(_){}try{pfd214TrashIfDue_();}catch(_){}}
 return withGatewayLockV2_(()=>{
  const current=deviceV210Read_(d.device_id);deviceV210AssertApproved_(deviceV210Auth_(current));
  const result=p.products_after!=null||p.reports_after!=null?rustSyncPagesV2_(auth,p):{};
  result.ever_owner=current.ever_owner===true;
  if(p.trash!=null)result.trash=pfd218TrashAll_(p.trash);
  if(p.audit!=null&&result.ever_owner)result.audit=pfd218AuditPage_(p.audit);
  return result;
 });
}
// Only the fixed Logs folder. Cursor is generated and retained server-side, bound
// to the authenticated device. An expired cursor restarts the same bounded query.
function pfd218LogPage_(d,p){
 deviceV210AssertApproved_(deviceV210Auth_(d));deviceV213RequireHistory_(deviceV210Read_(d.device_id));verifyFixedResources_();
 const folder=DriveApp.getFolderById(CFG.LOG_FOLDER_ID);
 assertHasParent_(folder,CFG.ROOT_FOLDER_ID,'thư mục Logs');
 const since=Number(p.since||0);
 if(!Number.isSafeInteger(since)||since<0||since>Date.now())throw Error('LOG_CURSOR_INVALID');
 const cache=CacheService.getScriptCache(),prefix='PFD218_LOG_ITER_'+d.device_id+'_';
 let saved=null,iterator,started,token;
 if(p.cursor){
  if(!/^[a-f0-9-]{36}$/i.test(String(p.cursor)))throw Error('LOG_CURSOR_INVALID');
  try{saved=JSON.parse(cache.get(prefix+p.cursor)||'null');}catch(_){}
  if(!saved||saved.cursor!==p.cursor||saved.since!==since)return {restart:true};
  try{iterator=DriveApp.continueFileIterator(saved.token);}catch(_){return {restart:true};}
  started=saved.started;token=Utilities.getUuid();
 }else{
  started=Date.now();token=Utilities.getUuid();
  const query="trashed = false"+(since>0?" and modifiedDate > '"+new Date(Math.max(0,since-60000)).toISOString()+"'":"");
  iterator=folder.searchFiles(query);
 }
 const entries=[];let rawBytes=0,inspected=0;
 while(iterator.hasNext()&&inspected<40&&rawBytes<1500000){
  const file=iterator.next();inspected++;
  assertHasParent_(file,CFG.LOG_FOLDER_ID,'file log');
  const size=Number(file.getSize());if(size>8*1024*1024||file.getMimeType()!=='text/plain')continue;
  const blob=file.getBlob(),bytes=blob.getBytes();rawBytes+=bytes.length;
  const text=sanitizeLogV140_(blob.getDataAsString('UTF-8'));
  const compressed=Utilities.gzip(Utilities.newBlob(text,'text/plain'));
  entries.push({id:file.getId(),name:file.getName(),modified:file.getLastUpdated().getTime(),size,encoding:'gzip',body:Utilities.base64Encode(compressed.getBytes())});
 }
 const more=iterator.hasNext();
 if(more)cache.put(prefix+token,JSON.stringify({cursor:token,token:iterator.getContinuationToken(),since,started}),21600);
 return {entries,cursor:more?token:null,watermark:started,has_more:more};
}
