// Staged endpoint for revision-checked edits. Existing images may be retained,
// reordered or omitted, but never permanently deleted by this action.
function rustEditAuthorize_(profile,old) {
 const role=String(profile.role||'').toLowerCase();
 if(role==='admin')return;
 if(role!=='user'||profile.permissions?.view_reports!==true||
    !old.created_by||String(old.created_by).toLowerCase()!==String(profile.username||'').toLowerCase())
   throw new Error('USER chỉ được sửa phiếu của mình và phải có quyền xem lịch sử.');
}
function rustEditVersion_(actual,expected){
 if(!Number.isSafeInteger(expected)||expected<1||!Number.isSafeInteger(actual))throw new Error('Phiên bản không hợp lệ.');
 return actual===expected;
}
function rustEditValidate_(payload) {
 const r=payload.report||{},id=String(r.report_id||'');
 if(!/^[a-f0-9]{32}$|^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/i.test(id))throw new Error('ID phiếu không hợp lệ.');
 if(!/^[a-f0-9]{32}$/.test(String(payload.operation_id||'')))throw new Error('Thiếu ID thao tác.');
 if(!/^\d{8}$/.test(r.sku||''))throw new Error('SKU phải có 8 chữ số.');
 const date=String(r.occurred_date||''),d=new Date(date+'T00:00:00Z');
 if(!/^\d{4}-\d{2}-\d{2}$/.test(date)||isNaN(d.getTime())||d.toISOString().slice(0,10)!==date)throw new Error('Ngày không hợp lệ.');
 if(!Number.isInteger(r.hour)||r.hour<0||r.hour>23||!Number.isInteger(r.minute)||r.minute<0||r.minute>59||!Number.isSafeInteger(r.quantity)||r.quantity<1||r.quantity>999999999)throw new Error('Giờ hoặc số lượng không hợp lệ.');
 if(!['Ca 1','Ca 2'].includes(r.shift)||! /^(?:LTA \d{2}\.\d{2}|Shelving \d{2}\.\d{2}\.\d{2})$/.test(r.location||''))throw new Error('Ca hoặc vị trí không hợp lệ.');
 if(!Number.isSafeInteger(payload.expected_version)||payload.expected_version<1)throw new Error('Phiên bản không hợp lệ.');
 return {report_id:id,sku:r.sku,occurred_date:date,hour:r.hour,minute:r.minute,quantity:r.quantity,shift:r.shift,location:r.location};
}
function rustEditReportV2_(auth,payload){
 const input=rustEditValidate_(payload),lock=LockService.getScriptLock();
 if(!lock.tryLock(10000))throw new Error('Hệ thống bận, thử lại sau.');
 try{
  verifyFixedResources_();ensureReportHeadersV140_();
  const sheet=getDataSheet_(),index=findReportRow_(sheet,input.report_id);
  if(!index)return {conflict:true,reason:'MISSING_OR_DELETED',report_id:input.report_id};
  const raw=sheet.getRange(index,1,1,REPORT_HEADERS_V140.length).getValues()[0];
  const current=rowToChangeV140_(raw),old=current.report;
  if(current.deleted)return {conflict:true,reason:'DELETED',report_id:input.report_id};
  rustEditAuthorize_(auth.profile,old);
  const expected=payload.expected_version;
  if(!rustEditVersion_(old.version,expected))return {conflict:true,reason:'VERSION',remote_version:old.version,report_id:input.report_id};
  const r=Object.assign({},input,rustV2Catalog_(input.sku),{created_at:old.created_at,created_by:old.created_by,version:expected+1,updated_at:new Date().toISOString(),updated_by:String(auth.profile.username||'')});
  if(!r.updated_by||/^[=+@-]/.test(r.updated_by))throw new Error('Tài khoản không hợp lệ.');
  // Metadata-only first implementation: preserve every existing image and its sequence.
  // No client-supplied links/IDs are accepted.
  const images=current.images.map(i=>{
   if(!i.file_id||!i.url)throw new Error('Ảnh lịch sử chưa đầy đủ; dừng chỉnh sửa để không làm mất ảnh.');
   return {sequence:i.sequence,drive_file_id:i.file_id,drive_link:i.url,sha256:i.sha256};
  });
  const fp=buildFingerprintV140_(r,images.map(i=>i.sha256).filter(Boolean));
  if(current.fingerprint&&current.fingerprint===fp)return {unchanged:true,report_id:r.report_id,version:old.version,change_seq:current.change_seq};
  const result=syncReportV140_(r,images);
  if(result.conflict||result.duplicate)return result;
  // A successful data write with failed audit is explicitly reported; never claim an audited success.
  try{
   appendAuditV140_(auth,{event_id:'RUST_EDIT_'+payload.operation_id,device_id:'rust-v2',action:'DAMAGE_REPORT_UPDATED',client_time:r.updated_at,details:{report_id:r.report_id,before:old,after:r,image_count:images.length}});
  }catch(_){return {...result,version:r.version,audit_pending:true};}
  return {...result,version:r.version};
 }finally{lock.releaseLock();}
}
