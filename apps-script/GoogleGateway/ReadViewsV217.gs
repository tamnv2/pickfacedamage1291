// PFD-011: conditional views under the scoped device gateway lock.
function pfd217AuditRow_(r){
 let details=null;try{details=JSON.parse(String(r[8]||'null'));}catch(_){details=String(r[8]||'');}
 return {event_id:String(r[0]||''),server_time:Number(r[1]||0),client_time:String(r[2]||''),uid:String(r[3]||''),username:String(r[4]||''),device_id:String(r[5]||''),session_id:String(r[6]||''),action:String(r[7]||''),details};
}
function pfd217AuditView_(p){
 verifyFixedResources_();
 const sheet=getOrCreateSheetV140_('AuditHistory',AUDIT_HEADERS_V140),last=Math.max(1,sheet.getLastRow());
 const generation=PropertiesService.getScriptProperties().getProperty('PFD217_AUDIT_RESET')||'0';
 const lastId=last>1?String(sheet.getRange(last,1).getValue()||''):'';
 const version=generation+':'+last+':'+lastId;
 const meta={version,generation,last_row:last,total_rows:last-1};
 if(p.if_version===version)return {...meta,not_modified:true};
 const prior=Number(p.last_row||0);
 if(p.before_server_time_exclusive==null&&p.generation===generation&&Number.isSafeInteger(prior)&&prior>=1&&prior<last&&last-prior<=100){
  const oldId=prior>1?String(sheet.getRange(prior,1).getValue()||''):'';
  if(p.if_version===generation+':'+prior+':'+oldId){
   const entries=sheet.getRange(prior+1,1,last-prior,AUDIT_HEADERS_V140.length).getValues().map(pfd217AuditRow_).reverse();
   return {...meta,delta:true,entries};
  }
 }
 if(p.before_server_time_exclusive!=null)return {...listAuditV140_(p),...meta};
 const count=Math.min(100,last-1),entries=count?sheet.getRange(last-count+1,1,count,AUDIT_HEADERS_V140.length).getValues().map(pfd217AuditRow_).reverse():[];
 return {...meta,entries,has_more:last-1>count,next_before_server_time:last-1>count?entries[entries.length-1].server_time:null};
}
function pfd217TrashView_(p){
 const props=PropertiesService.getScriptProperties(),seq=props.getProperty('REPORT_CHANGE_SEQ_V140'),retention=pfd214RetentionDays_(),purge=props.getProperty('PFD217_TRASH_PURGE_REV')||'0';
 const version=seq===null?null:String(seq)+':'+retention+':'+purge;
 if(version!==null&&p.if_version===version)return {version,not_modified:true};
 return {...deviceV210Trash_(p),version};
}
