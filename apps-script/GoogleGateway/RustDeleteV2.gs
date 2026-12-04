// Destructive legacy operation, exposed only to an explicitly confirmed ADMIN request.
// Never invoked by CI, deployment smoke tests, or automatic sync.
function rustDeleteReportV2_(auth,payload){
 requireAdmin_(auth.profile);
 const id=String(payload.report_id||''),expected=payload.expected_version;
 if(!/^[a-f0-9]{32}$|^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/i.test(id)||!Number.isSafeInteger(expected)||expected<1||payload.confirmed!==true)throw new Error('Thiếu xác nhận hoặc phiên bản phiếu.');
 const lock=LockService.getScriptLock();
 if(!lock.tryLock(10000))throw new Error('Hệ thống bận, thử lại sau.');
 try{
  verifyFixedResources_();
  const sheet=getDataSheet_(),row=findReportRow_(sheet,id);
  if(!row){if(findHardDeleteAuditV1410_(id))return {report_id:id,already_deleted:true};return {report_id:id,conflict:true,reason:'MISSING'};}
  const values=sheet.getRange(row,1,1,REPORT_HEADERS_V140.length).getValues()[0],actual=Math.max(1,Number(values[17]||1));
  if(actual!==expected)return {report_id:id,conflict:true,remote_version:actual};
  const result=hardDeleteReportsV1410_(auth,{reports:[{report_id:id,version:expected}],device_id:'rust-v2',client_time:new Date().toISOString()});
  const item=result.results?.[0];
  if(!item||item.report_id!==id)throw new Error('Không nhận được xác nhận xóa.');
  return item;
 }finally{lock.releaseLock();}
}
