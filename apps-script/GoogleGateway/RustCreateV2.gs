// Rust v2 create-only endpoint. All mutations share the legacy ScriptLock.
// No permission grants, deployment, or old-client route changes in this source patch.
function rustV2Validate_(auth, payload) {
  const role = String(auth.profile.role || '').toLowerCase();
  if (role !== 'admin' && !(role === 'user' && auth.profile.permissions && auth.profile.permissions.damage_entry === true))
    throw new Error('Tài khoản không có quyền nhập hư hỏng.');
  const src = payload.report || {};
  const id = String(src.report_id || '');
  if (!/^(?:[a-f0-9]{32}|[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12})$/i.test(id)) throw new Error('ID phiếu không hợp lệ.');
  const sku = String(src.sku || '');
  if (!/^\d{8}$/.test(sku)) throw new Error('SKU phải có 8 chữ số.');
  const date = String(src.occurred_date || '');
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  const parsed = new Date(date + 'T00:00:00Z');
  if (!match || isNaN(parsed.getTime()) || parsed.toISOString().slice(0,10) !== date)
    throw new Error('Ngày không hợp lệ.');
  const hour = src.hour, minute = src.minute, quantity = src.quantity;
  if (!Number.isInteger(hour) || hour < 0 || hour > 23 || !Number.isInteger(minute) || minute < 0 || minute > 59 ||
      !Number.isSafeInteger(quantity) || quantity < 1 || quantity > 2147483647)
    throw new Error('Giờ hoặc số lượng không hợp lệ.');
  const shift = String(src.shift || '');
  if (shift !== 'Ca 1' && shift !== 'Ca 2') throw new Error('Ca không hợp lệ.');
  const location = String(src.location || '').trim();
  if (!/^(?:LTA \d{2}\.\d{2}|Shelving \d{2}\.\d{2}\.\d{2})$/.test(location)) throw new Error('Vị trí không hợp lệ.');
  if (src.deleted === true || Number(src.version || 1) !== 1) throw new Error('Chỉ tạo phiếu mới.');
  const username = String(auth.profile.username || '');
  if (!username || /^[=+@-]/.test(username)) throw new Error('Tên tài khoản không hợp lệ.');
  const created = src.created_at === undefined ? new Date() : new Date(String(src.created_at));
  if (isNaN(created.getTime()) || created.getTime()>Date.now()+5*60000 || created.getUTCFullYear()<2000) throw new Error('Thời gian nhập không hợp lệ.');
  const base_override=rustBaseOverrideV2_(src.base_override);
  const images = payload.images || [];
  if (!Array.isArray(images) || images.length > 5) throw new Error('Tối đa 5 ảnh.');
  let total = 0;
  const prepared = images.map((x,i) => {
    const mime = String(x.mime_type || '');
    if (x.sequence !== i+1 || !['image/jpeg','image/png','image/webp','image/heic','image/heif'].includes(mime) || x.drive_file_id || x.drive_link)
      throw new Error('Ảnh không hợp lệ.');
    const encoded = String(x.data_base64 || '');
    if (!encoded || encoded.length > 12*1024*1024) throw new Error('Ảnh vượt giới hạn.');
    const bytes = Utilities.base64Decode(encoded);
    total += bytes.length;
    if (!bytes.length || bytes.length > 8*1024*1024 || total > 12*1024*1024) throw new Error('Dung lượng ảnh vượt giới hạn.');
    const u = n => (bytes[n]+256)%256;
    if (!rustImageSignature_(mime,bytes)) throw new Error('Nội dung ảnh không đúng định dạng.');
    const sha = sha256BytesV140_(bytes);
    if (sha !== String(x.sha256 || '').toLowerCase()) throw new Error('Hash ảnh không khớp.');
    return {sequence:i+1,mime,bytes,sha};
  });
  return {report:{report_id:id,sku,occurred_date:date,hour,minute,shift,location,quantity,
      version:1,created_by:username,created_at:created.toISOString(),base_override},images:prepared};
}
function rustV2Catalog_(sku) {
  const catalog = SpreadsheetApp.openById(CFG.SPREADSHEET_ID).getSheetByName('SKU_Catalog');
  if (!catalog || catalog.getLastRow() < 2) throw new Error('Danh mục SKU chưa sẵn sàng.');
  const hit = catalog.getRange(2,1,catalog.getLastRow()-1,1).createTextFinder(sku).matchEntireCell(true).findNext();
  if (!hit) throw new Error('SKU không có trong danh mục.');
  const values = catalog.getRange(hit.getRow(),2,1,2).getDisplayValues()[0];
  if (!values[0] || !values[1] || values.some(v=>/^[=+@-]/.test(v))) throw new Error('Tên sản phẩm hoặc Base Units không hợp lệ.');
  return {product_name:values[0],base_unit:values[1]};
}
function rustV2Create_(auth,payload) {
  const input = rustV2Validate_(auth,payload);
  const r = input.report;
  const lock = LockService.getScriptLock();
  if (!lock.tryLock(10000)) throw new Error('Hệ thống bận, thử lại sau.');
  try {
    if(auth.device_id)deviceV210AssertApproved_(auth);verifyFixedResources_();
    ensureReportHeadersV140_();
    const sheet = getDataSheet_();
    const row = findReportRow_(sheet,r.report_id);
    if (row) {
      const old = sheet.getRange(row,1,1,REPORT_HEADERS_V140.length).getValues()[0];
      if (old[21] === true || String(old[4]) === '__DELETED__' || String(old[16]) !== r.created_by || Number(old[17]||1) !== 1)
        throw new Error('ID phiếu đã tồn tại hoặc đã thay đổi.');
      r.product_name = String(old[5]); r.base_unit = String(old[8]);
      if(r.base_override!==null&&r.base_override!==r.base_unit)throw new Error('Xung đột Base Units của ID phiếu.');
      const fp = buildFingerprintV140_(r,input.images.map(i=>i.sha));
      if (String(old[22]||'') !== fp) throw new Error('Xung đột ID phiếu, không ghi đè.');
      const saved=existingImagesResultV140_(old);pfd223FinalizeImages_(r,saved);
      rustV2Audit_(auth,r);
      return {report_id:r.report_id,change_seq:Number(old[20]||0),fingerprint:fp,images:saved};
    }
    if(auth.device_id&&input.images.length<1)throw new Error('Cần tối thiểu 1 ảnh hiện trạng.');
    if (findHardDeleteAuditV1410_(r.report_id)) throw new Error('Phiếu đã bị xóa trước đó, không tự khôi phục.');
    Object.assign(r,rustV2Catalog_(r.sku));
    r.base_unit=rustEffectiveBaseV2_(r.base_unit,r.base_override,null);
    const fp = buildFingerprintV140_(r,input.images.map(i=>i.sha));
    const duplicate = findFingerprintRowV140_(sheet,fp,r.report_id);
    if (duplicate) return {report_id:r.report_id,duplicate:true,duplicate_report_id:duplicate.reportId,images:[]};
    const folder=DriveApp.getFolderById(CFG.IMAGE_FOLDER_ID);
    const images=input.images.map(i=>{
      // Immutable deterministic name makes retry after partial Drive writes reuse the same object.
      const name='PFDv2_'+r.report_id+'_'+i.sequence+'_'+i.sha+rustImageExtension_(i.mime);
      const files=folder.getFilesByName(name);
      let file;
      if(files.hasNext()){
        file=files.next();
        if(files.hasNext() || sha256BytesV140_(file.getBlob().getBytes())!==i.sha)
          throw new Error('Xung đột ảnh trên Drive; không ghi đè.');
      }else{file=folder.createFile(Utilities.newBlob(i.bytes,i.mime,name));}
      assertHasParent_(file,CFG.IMAGE_FOLDER_ID,'Ảnh phiếu');
      return {sequence:i.sequence,drive_file_id:file.getId(),drive_link:file.getUrl(),sha256:i.sha,mime_type:i.mime};
    });
    const result=syncReportV140_(r,images);
    if(result.conflict || result.duplicate) return result;
    pfd223FinalizeImages_(r,images);
    rustV2Audit_(auth,r);
    return result;
  } finally {lock.releaseLock();}
}
function rustV2Audit_(auth,r) {
  appendAuditV140_(auth,{event_id:'RUST_CREATE_'+r.report_id,device_id:auth.device_id||'rust-v2',session_id:'',action:'DAMAGE_REPORT_CREATED',client_time:r.created_at,details:{report_id:r.report_id,sku:r.sku}});
}

function rustImageExtension_(mime){return ({'image/jpeg':'.jpg','image/png':'.png','image/webp':'.webp','image/heic':'.heic','image/heif':'.heif'})[mime]||'.img';}
function rustImageSignature_(mime,bytes){
 const u=n=>(bytes[n]+256)%256;
 const text=(start,len)=>Array.from({length:len},(_,i)=>String.fromCharCode(u(start+i))).join('');
 if(mime==='image/jpeg')return bytes.length>=3&&u(0)===255&&u(1)===216&&u(2)===255;
 if(mime==='image/png')return bytes.length>=8&&[137,80,78,71,13,10,26,10].every((v,i)=>u(i)===v);
 if(mime==='image/webp')return bytes.length>=12&&text(0,4)==='RIFF'&&text(8,4)==='WEBP';
 if(mime==='image/heic'||mime==='image/heif')return bytes.length>=12&&text(4,4)==='ftyp'&&['heic','heix','hevc','hevx','mif1','msf1','heim','heis'].includes(text(8,4));
 return false;
}

function rustBaseOverrideV2_(raw){
 if(raw===undefined||raw===null)return null;
 if(typeof raw!=='string'||!raw.trim()||raw!==raw.trim()||raw.length>100||/^[=+@-]|[\x00-\x1f\x7f]/.test(raw))throw new Error('Base Units không hợp lệ.');
 return raw;
}
function rustEffectiveBaseV2_(master,override,old){
 if(override===null)return master;
 if(override===master||override===old)return override;
 const sheet=SpreadsheetApp.openById(CFG.SPREADSHEET_ID).getSheetByName('SKU_Catalog');
 if(!sheet||sheet.getLastRow()<2)throw new Error('Danh mục chưa sẵn sàng.');
 const hit=sheet.getRange(2,3,sheet.getLastRow()-1,1).createTextFinder(override).matchEntireCell(true).matchCase(true).findNext();
 if(!hit)throw new Error('Base Units không còn trong danh mục.');
 return override;
}

function pfd223FinalizeImages_(r,images,onlySequences){for(const im of images){if(onlySequences&&!onlySequences.has(Number(im.sequence)))continue;const fid=String(im.file_id||im.drive_file_id||''),sha=String(im.sha256||'');if(!fid||!/^[a-f0-9]{64}$/.test(sha))continue;const file=DriveApp.getFileById(fid);assertHasParent_(file,CFG.IMAGE_FOLDER_ID,'Ảnh phiếu');const mime=file.getMimeType(),ext=rustImageExtension_(mime);const stage='PFDv2_'+r.report_id+'_'+im.sequence+'_'+sha+ext;if(file.getName()!==stage)continue;if(sha256BytesV140_(file.getBlob().getBytes())!==sha)throw Error('IMAGE_NAME_HASH_MISMATCH');const name=buildImageName_(r,im.sequence,mime,'x'+ext);file.setName(ext==='.heif'?name.replace(/\.jpg$/,'.heif'):name);}}
