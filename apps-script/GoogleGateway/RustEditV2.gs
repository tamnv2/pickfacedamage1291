// Staged endpoint for revision-checked edits. Existing images may be retained,
// reordered or omitted, but never permanently deleted by this action.
function rustEditAuthorize_(profile,old,deviceVerified=false) {
 const role=String(profile.role||'').toLowerCase();
 if(role==='admin'||(role==='user'&&deviceVerified===true&&profile.permissions?.view_reports===true))return;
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
 return {report_id:id,sku:r.sku,occurred_date:date,hour:r.hour,minute:r.minute,quantity:r.quantity,shift:r.shift,location:r.location,base_override:r.base_override==null?null:rustBaseOverrideV2_(r.base_override)};
}
function rustEditReportV2_(auth,payload){
 const input=rustEditValidate_(payload),lock=LockService.getScriptLock();
 if(!lock.tryLock(10000))throw new Error('Hệ thống bận, thử lại sau.');
 try{
  if(auth.device_id)deviceV210AssertApproved_(auth);verifyFixedResources_();ensureReportHeadersV140_();
  const sheet=getDataSheet_(),index=findReportRow_(sheet,input.report_id);
  if(!index)return {conflict:true,reason:'MISSING_OR_DELETED',report_id:input.report_id};
  const raw=sheet.getRange(index,1,1,REPORT_HEADERS_V140.length).getValues()[0];
  const current=rowToChangeV140_(raw),old=current.report;
  if(current.deleted)return {conflict:true,reason:'DELETED',report_id:input.report_id};
  if(!auth.device_id&&[old.created_by,old.updated_by].some(v=>/^pc-[a-f0-9]{32}$/.test(String(v||''))))throw Error('Phiếu được quản lý bằng ID máy; sử dụng v2.1.0.');
  rustEditAuthorize_(auth.profile,old,typeof auth.device_id==='string'&&auth.device_id===auth.uid&&/^pc-[a-f0-9]{32}$/.test(auth.device_id));
  const expected=payload.expected_version;
  const key='PFD210_EDIT_'+payload.operation_id;
  const device=!!auth.device_id;
  const requestHash=device?sha256TextV140_(JSON.stringify(payload)):null;
  const done=device?deviceV210FindAudit_(key):null;
  const intent=device?deviceV210FindAudit_(key+'_INTENT'):null;
  for(const event of [done,intent])if(event&&(event.uid!==auth.uid||event.details.request_hash!==requestHash||event.details.report_id!==input.report_id))throw Error('OPERATION_ID_CONFLICT');
  if(done)return done.details.receipt;
  const newSequences=new Set((Array.isArray(payload.image_plan)?payload.image_plan:[]).map((x,n)=>x.retain_sequence===undefined?n+1:0).filter(Boolean));
  if(!rustEditVersion_(old.version,expected)){
   if(device&&intent&&rustEditMatchesRetry_(auth,input,current,payload)){
    pfd223FinalizeImages_(old,current.images,newSequences);
    const receipt={report_id:old.report_id,version:old.version,change_seq:current.change_seq,fingerprint:current.fingerprint,images:current.images};
    try{deviceV210Audit_(auth,key,'DAMAGE_REPORT_UPDATED',{...intent.details,after:{report:old,images:current.images},receipt});}
    catch(_){return {...receipt,audit_pending:true};}
    return receipt;
   }
   if(!device&&rustEditMatchesRetry_(auth,input,current,payload)){
    pfd223FinalizeImages_(old,current.images,newSequences);
    const receipt={report_id:old.report_id,version:old.version,change_seq:current.change_seq,fingerprint:current.fingerprint,images:current.images};
    try{appendAuditV140_(auth,{event_id:'RUST_EDIT_'+payload.operation_id,device_id:auth.device_id||'rust-v2',action:'DAMAGE_REPORT_UPDATED',client_time:old.updated_at,details:{report_id:old.report_id,version:old.version,recovered:true}});}
    catch(_){return {...receipt,audit_pending:true};}
    return receipt;
   }
   return {conflict:true,reason:'VERSION',remote_version:old.version,report_id:input.report_id};
  }
  const r=Object.assign({},input,rustV2Catalog_(input.sku),{created_at:old.created_at,created_by:old.created_by,version:expected+1,updated_at:new Date().toISOString(),updated_by:String(auth.profile.username||'')});
  r.base_unit=rustEffectiveBaseV2_(r.base_unit,input.base_override,old.sku===r.sku?old.base_unit:null);
  if(!r.updated_by||/^[=+@-]/.test(r.updated_by))throw new Error('Tài khoản không hợp lệ.');
  const plan=rustEditImages_(auth,input,current,payload);
  const hashes=plan.map(i=>i.sha256).filter(Boolean);
  const candidate=buildFingerprintV140_(r,hashes);
  const dup=findFingerprintRowV140_(sheet,candidate,r.report_id);
  if(dup)return {report_id:r.report_id,duplicate:true,duplicate_report_id:dup.reportId};
  const images=rustEditMaterialize_(r,plan);
  const fp=buildFingerprintV140_(r,images.map(i=>i.sha256).filter(Boolean));
  if(current.fingerprint&&current.fingerprint===fp&&JSON.stringify(current.images.map(i=>[i.sequence,i.sha256]))===JSON.stringify(images.map(i=>[i.sequence,i.sha256])))return {unchanged:true,report_id:r.report_id,version:old.version,change_seq:current.change_seq};
  const detail={report_id:r.report_id,request_hash:requestHash,expected_version:expected,before:{report:old,images:current.images},after:{report:r,images:images.map(i=>({sequence:i.sequence,file_id:i.drive_file_id,url:i.drive_link,sha256:i.sha256}))}};
  if(device&&!intent)deviceV210Audit_(auth,key+'_INTENT','DEVICE_REPORT_INTENT',detail);
  const result=syncReportV140_(r,images);
  if(result.conflict||result.duplicate)return result;
  pfd223FinalizeImages_(r,images,newSequences);
  // A successful data write with failed audit is explicitly reported; never claim an audited success.
  try{
   if(device){
    const receipt={...result,version:r.version};
    deviceV210Audit_(auth,key,'DAMAGE_REPORT_UPDATED',{...detail,receipt});
    return receipt;
   }
   appendAuditV140_(auth,{event_id:'RUST_EDIT_'+payload.operation_id,device_id:auth.device_id||'rust-v2',action:'DAMAGE_REPORT_UPDATED',client_time:r.updated_at,details:{report_id:r.report_id,before:old,after:r,image_count:images.length}});
  }catch(_){return {...result,version:r.version,audit_pending:true};}
  return {...result,version:r.version};
 }finally{lock.releaseLock();}
}

function rustEditImages_(auth,input,current,payload){
 const old=new Map(current.images.map(i=>[i.sequence,i]));
 const requested=payload.image_plan===undefined?current.images.map(i=>({retain_sequence:i.sequence})):payload.image_plan;
 if(!Array.isArray(requested)||requested.length>5)throw new Error('Tối đa 5 ảnh.');
 const plan=[],seen=new Set(),hashes=new Set();let total=0;
 for(let n=0;n<requested.length;n++){
  const item=requested[n]||{};
  if(item.drive_file_id||item.drive_link||item.url||item.file_id)throw new Error('Không nhận link Drive từ máy khách.');
  let next;
  if(item.retain_sequence!==undefined){
   if(item.data_base64||!Number.isInteger(item.retain_sequence)||seen.has(item.retain_sequence))throw new Error('Ảnh giữ lại không hợp lệ.');
   seen.add(item.retain_sequence);
   const im=old.get(item.retain_sequence);if(!im||!im.file_id||!im.url)throw new Error('Ảnh cũ không còn tồn tại.');
   const file=DriveApp.getFileById(im.file_id);assertHasParent_(file,CFG.IMAGE_FOLDER_ID,'Ảnh phiếu');
   const sha=String(im.sha256||sha256BytesV140_(file.getBlob().getBytes()));
   if(item.retain_sha256&&String(item.retain_sha256).toLowerCase()!==sha.toLowerCase())throw new Error('Ảnh gốc đã thay đổi; tải lại phiếu.');
   next={sequence:n+1,drive_file_id:im.file_id,drive_link:im.url,sha256:sha};
  }else{
   // Reuse validated new-image byte, size, signature and hash checks; server owns IDs.
   const validated=rustV2Validate_({profile:{role:'admin',username:auth.profile.username}},{
    report:{...input,report_id:'a'.repeat(32),version:1},images:[{sequence:1,mime_type:item.mime_type,sha256:item.sha256,data_base64:item.data_base64}]
   }).images[0];
   total+=validated.bytes.length;if(total>12*1024*1024)throw new Error('Tổng ảnh mới vượt 12 MB.');
   next={sequence:n+1,sha256:validated.sha,mime_type:validated.mime,bytes:validated.bytes};
  }
  if(hashes.has(next.sha256))throw new Error('Ảnh trùng nội dung.');hashes.add(next.sha256);plan.push(next);
 }
 return plan;
}
function rustEditMaterialize_(r,plan){
 const folder=DriveApp.getFolderById(CFG.IMAGE_FOLDER_ID);
 return plan.map(i=>{
  if(i.drive_file_id)return i;
  const name='PFDv2_'+r.report_id+'_'+i.sequence+'_'+i.sha256+rustImageExtension_(i.mime_type);
  const files=folder.getFilesByName(name);let file;
  if(files.hasNext()){file=files.next();if(files.hasNext()||sha256BytesV140_(file.getBlob().getBytes())!==i.sha256)throw new Error('Xung đột ảnh trên Drive.');}
  else{file=folder.createFile(Utilities.newBlob(i.bytes,i.mime_type,name));}
  assertHasParent_(file,CFG.IMAGE_FOLDER_ID,'Ảnh phiếu');
  return {sequence:i.sequence,drive_file_id:file.getId(),drive_link:file.getUrl(),sha256:i.sha256};
 });
}

function rustEditMatchesRetry_(auth,input,current,payload){
 const old=current.report;
 if(old.version!==payload.expected_version+1||String(old.updated_by||'')!==String(auth.profile.username||''))return false;
 for(const key of ['sku','occurred_date','hour','minute','quantity','shift','location'])if(String(old[key])!==String(input[key]))return false;
 if(input.base_override!=null&&String(old.base_unit)!==String(input.base_override))return false;
 if(!Array.isArray(payload.image_plan)||payload.image_plan.length!==current.images.length)return false;
 return payload.image_plan.every((p,i)=>{
  const sha=String(p.retain_sequence!==undefined?p.retain_sha256||'':p.sha256||'').toLowerCase();
  return /^[a-f0-9]{64}$/.test(sha)&&Number(current.images[i].sequence)===i+1&&String(current.images[i].sha256||'').toLowerCase()===sha;
 });
}
