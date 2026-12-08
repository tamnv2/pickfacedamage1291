// Scope by input date (Vietnam calendar); preserve change sequence and tombstones.
function pfd223ReportDays_(v){if(v==null)return 0;if(![0,30,60,90].includes(v))throw Error('REPORT_DAYS_INVALID');return v;}
function pfd223InReportRange_(r,days,now=Date.now()){if(!days)return true;const t=Date.parse(r.created_at);return !Number.isFinite(t)||t>=Math.floor((now+7*3600000)/86400000)*86400000-7*3600000-(days-1)*86400000;}
function pfd223Known_(ranges){if(ranges==null)return ()=>false;if(!Array.isArray(ranges)||ranges.length>2000)throw Error('REPORT_KNOWN_INVALID');let last=0;for(const r of ranges){if(!Array.isArray(r)||r.length!==2||!r.every(Number.isSafeInteger)||r[0]<=last||r[1]<r[0])throw Error('REPORT_KNOWN_INVALID');last=r[1];}return seq=>{let l=0,h=ranges.length-1;while(l<=h){const m=(l+h)>>1,r=ranges[m];if(seq<r[0])h=m-1;else if(seq>r[1])l=m+1;else return true;}return false;};}
function pfd223ScopeChange_(c,days,now,known=()=>false){return !known(c.change_seq)&&(c.deleted||pfd223InReportRange_(c.report,days,now))?c:{change_seq:c.change_seq,skip_cache:true};}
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
 const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);
 if(p.delta_v224===true&&p.products_after==null&&p.trash==null&&p.audit==null&&Number.isSafeInteger(p.reports_after)&&p.reports_after>=0){const quick=withGatewayLockV2_(()=>{deviceV210AssertApproved_(auth);requireReportReadPermissionV140_(auth.profile);const raw=PropertiesService.getScriptProperties().getProperty("REPORT_CHANGE_SEQ_V140");if(raw===null||Number(raw)!==p.reports_after)return null;const current=deviceV210Read_(d.device_id);return {products:null,reports:{changes:[],latest_seq:p.reports_after,has_more:false},sku_source:null,report_days:pfd223ReportDays_(p.report_days),ever_owner:current.ever_owner===true};});if(quick)return quick;}
 verifyFixedResources_();
 // Maintenance is source-scoped and internally rate-limited, never called for a report-only request.
 if(p.products_after!=null){try{pfdV214SkuMaintenance(false);}catch(_){}try{pfd214TrashIfDue_();}catch(_){}}
 return withGatewayLockV2_(()=>{
  deviceV210AssertApproved_(auth);const current=deviceV210Read_(d.device_id);
  const result=p.products_after!=null||p.reports_after!=null?rustSyncPagesV2_(auth,p):{};
  const reportDays=pfd223ReportDays_(p.report_days);result.report_days=reportDays;if(result.reports&&(reportDays||p.report_known!=null)){const now=Date.now(),known=pfd223Known_(p.report_known);result.reports.changes=result.reports.changes.map(c=>pfd223ScopeChange_(c,reportDays,now,known));}
  result.ever_owner=current.ever_owner===true;
  if(p.trash!=null)result.trash=pfd218TrashAll_(p.trash);
  if(p.audit!=null&&result.ever_owner){result.audit=pfd218AuditPage_(p.audit);result.usage=pfd218UsageView_(p.usage||{});}
  return result;
 });
}
// Only the fixed Logs folder. Cursor is generated and retained server-side, bound
// to the authenticated device. An expired cursor restarts the same bounded query.
function pfd218LogPage_(d,p){
 const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);deviceV213RequireHistory_(deviceV210Read_(d.device_id));verifyFixedResources_();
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
  // New Rust clients send local versions; unchanged file bodies are not downloaded again.
  if(p.known&&typeof p.known==='object'&&Object.prototype.hasOwnProperty.call(p.known,file.getId())&&Number(p.known[file.getId()])>=file.getLastUpdated().getTime())continue;
  const blob=file.getBlob(),bytes=blob.getBytes();rawBytes+=bytes.length;
  const text=sanitizeLogV140_(blob.getDataAsString('UTF-8'));
  const compressed=Utilities.gzip(Utilities.newBlob(text,'text/plain'));
  entries.push({id:file.getId(),name:file.getName(),modified:file.getLastUpdated().getTime(),size,encoding:'gzip',body:Utilities.base64Encode(compressed.getBytes())});
 }
 deviceV210AssertApproved_(auth);deviceV213RequireHistory_(deviceV210Read_(d.device_id));
 const more=iterator.hasNext();
 if(more)cache.put(prefix+token,JSON.stringify({cursor:token,token:iterator.getContinuationToken(),since,started}),21600);
 return {entries,cursor:more?token:null,watermark:started,has_more:more};
}

// Technical usage is a current cumulative per-device snapshot, not a business
// history event. Legacy audit rows remain untouched. Same-hour manual retries
// update the same row instead of growing AuditHistory.
function pfd218UsageUpsert_(d,p){
 const auth=deviceV210Auth_(d);deviceV210AssertApproved_(auth);verifyFixedResources_();
 const src=p.snapshot;
 if(!src||src.schema!==1||typeof src.app_version!=='string'||!/^2\.\d+\.\d+$/.test(src.app_version))throw Error('USAGE_INVALID');
 const now=new Date(),hour=Utilities.formatDate(now,'Asia/Ho_Chi_Minh','yyyy-MM-dd-HH'),day=hour.slice(0,10),month=day.slice(0,7);
 const details={schema:1,app_version:src.app_version,hour,day,month};
 for(const [period,key,expected] of [['hour','hour_metrics',hour],['day','day_metrics',day],['month','month_metrics',month]]){
  const v=src[key],out={};if(src[period]===expected&&v&&typeof v==='object'&&!Array.isArray(v)){
   for(const k of Object.keys(v).slice(0,100)){const n=v[k];if(/^[a-z0-9_]{1,128}$/.test(k)&&Number.isSafeInteger(n)&&n>=0)out[k]=n;}
  }details[key]=out;
 }
 details.gauges={};for(const k of ['local_database_bytes','local_images_bytes','local_ram_bytes']){let n=(src.gauges||{})[k];if(Number.isSafeInteger(n)&&n>=0)details.gauges[k]=n;}
 return withGatewayLockV2_(()=>{
  deviceV210AssertApproved_(auth);
  const sheet=getOrCreateSheetV140_('UsageSnapshots218',AUDIT_HEADERS_V140),last=sheet.getLastRow(),key='PFD218_USAGE_'+d.device_id;
  const ids=last>1?sheet.getRange(2,1,last-1,1).getValues():[];
  const index=ids.findIndex(r=>r[0]===key);
  const row=[key,now.getTime(),now.toISOString(),auth.uid,d.device_id,d.device_id,'','USAGE_SNAPSHOT_V146',JSON.stringify(details)];
  if(index<0)sheet.appendRow(row);else sheet.getRange(index+2,1,1,row.length).setValues([row]);
  PropertiesService.getScriptProperties().setProperty('PFD218_USAGE_VERSION',Utilities.getUuid());SpreadsheetApp.flush();
  return {stored:true};
 });
}
function pfd218UsageView_(p){
 const version=PropertiesService.getScriptProperties().getProperty('PFD218_USAGE_VERSION')||'0';
 if(p.if_version===version)return {version,not_modified:true};
 if(version==='0')return {version,entries:[]};
 const sheet=getOrCreateSheetV140_('UsageSnapshots218',AUDIT_HEADERS_V140),last=sheet.getLastRow();
 return {version,entries:last>1?sheet.getRange(2,1,last-1,AUDIT_HEADERS_V140.length).getValues().map(pfd217AuditRow_):[]};
}
