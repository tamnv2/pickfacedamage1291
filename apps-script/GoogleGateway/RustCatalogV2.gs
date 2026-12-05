// Staged Rust catalog commit: admin-only, optimistic comparison and shared report lock.
function rustCatalogPlan_(rows, candidates) {
  if (!Array.isArray(candidates) || candidates.length<1 || candidates.length>1000) throw new Error('Mỗi lượt nhập từ 1 đến 1000 SKU.');
  const bySku = new Map();
  rows.forEach((r,i)=>{const sku=String(r[0]||'').trim();if(sku){if(bySku.has(sku))throw new Error('Danh mục trung tâm có SKU trùng, dừng ghi.');bySku.set(sku,{r,i});}});
  const seen=new Set(), plan=[], conflicts=[];
  const safe = (v,n)=>typeof v==='string' && v.trim()===v && v.length>0 && v.length<=n && !/^[=+@-]/.test(v) && !/[\x00-\x1f]/.test(v);
  for(const c of candidates){
    if(!c || !/^\d{8}$/.test(c.sku||'') || seen.has(c.sku) || !safe(c.product_name,500) || !safe(c.base_unit,100))throw new Error('SKU hoặc dữ liệu nguồn không hợp lệ.');
    seen.add(c.sku);
    const old=bySku.get(c.sku);
    if(old && String(old.r[1])===c.product_name && String(old.r[2])===c.base_unit)continue; // retry/no-op
    if(!old && c.expected===null){plan.push({c,index:-1,old:null});continue;}
    if(old && c.expected && Number.isSafeInteger(c.expected.change_seq) &&
       Number(old.r[6]||0)===c.expected.change_seq && String(old.r[1])===c.expected.product_name && String(old.r[2])===c.expected.base_unit){
      plan.push({c,index:old.i,old:old.r});continue;
    }
    conflicts.push(c.sku);
  }
  return {plan,conflicts};
}
function rustCommitCatalogV2_(auth,payload){
  if(typeof auth.device_id!=='string'||auth.device_id!==auth.uid||!/^pc-[a-f0-9]{32}$/.test(auth.device_id)||auth.profile.device_verified!==true||auth.profile.permissions?.import_sku!==true)requireAdmin_(auth.profile);
  const lock=LockService.getScriptLock();
  if(!lock.tryLock(10000))throw new Error('Hệ thống bận, thử lại sau.');
  try{
    if(auth.device_id)deviceV210AssertApproved_(auth);verifyFixedResources_();
    const source=String(payload.source_file||'').trim(), hash=String(payload.file_hash||'');
    if(!/^[a-f0-9]{64}$/.test(hash)||!source||source.length>250||/^[=+@-]/.test(source)||/[\x00-\x1f]/.test(source))throw new Error('Thông tin file không hợp lệ.');
    const sheet=getOrCreateSheetV140_('SKU_Catalog',PRODUCT_HEADERS_V140);
    const last=sheet.getLastRow();
    const rows=last>=2?sheet.getRange(2,1,last-1,PRODUCT_HEADERS_V140.length).getValues():[];
    const {plan,conflicts}=rustCatalogPlan_(rows,payload.products);
    if(conflicts.length)return {conflict:true,conflict_skus:conflicts,changed:0};
    let seq=getCounterV140_('PRODUCT_CHANGE_SEQ_V140',sheet,7);
    const now=new Date().toISOString();
    for(const p of plan){
      const c=p.c;
      const r=[c.sku,c.product_name,c.base_unit,p.old?asIsoV140_(p.old[3]):now,now,source,++seq,String(auth.profile.username||'')];
      if(p.index<0)rows.push(r);else rows[p.index]=r;
    }
    if(plan.length){sheet.getRange(2,1,rows.length,PRODUCT_HEADERS_V140.length).setValues(rows);PropertiesService.getScriptProperties().setProperty('PRODUCT_CHANGE_SEQ_V140',String(seq));SpreadsheetApp.flush();}
    const batchId=String(payload.batch_id||'');
    if(/^[a-f0-9]{32}$/.test(batchId))appendAuditV140_(auth,{event_id:'RUST_SKU_'+batchId,action:'SKU_IMPORT',device_id:auth.device_id||'rust-v2',client_time:now,details:{file_hash:hash,source_file:source,requested:payload.products.length,changed:plan.length}});
    return {changed:plan.length,latest_seq:seq,server_count:rows.length};
  }finally{lock.releaseLock();}
}
