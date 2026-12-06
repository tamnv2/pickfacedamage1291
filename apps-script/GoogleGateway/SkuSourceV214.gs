// D173 catalog receiver: PURE validation and merge planning only.
// No producer API, WMS, Firebase credentials, external requests, or public endpoint.
// A separately provisioned, verified SKU-only transport must supply getJson(path).
function pfd214SkuInfo_(v){
 if(!v||!Number.isSafeInteger(v.count)||v.count<0||v.count>100000||typeof v.version!=='string'||!v.version||v.version.length>512)throw Error('SKU_SOURCE_INFO_INVALID');
 if(v.max_updated_at!==null&&v.max_updated_at!==''&&typeof v.max_updated_at!=='undefined'&&!Number.isFinite(Date.parse(v.max_updated_at)))throw Error('SKU_SOURCE_WATERMARK_INVALID');
 return {count:v.count,version:v.version,max_updated_at:v.max_updated_at||null};
}
function pfd214StageSkuFull_(getJson,cached,clock){
 if(typeof getJson!=='function'||typeof clock!=='function')throw Error('SKU_SOURCE_TRANSPORT_REQUIRED');
 const before=pfd214SkuInfo_(getJson('/api/skus/catalog-info'));
 const checked_at=new Date(clock()).toISOString();
 if(cached&&cached.valid===true&&cached.version===before.version&&cached.count===before.count)return {unchanged:true,...before,checked_at};
 if(before.count===0&&cached&&cached.count>0)throw Error('SKU_SOURCE_EMPTY_REQUIRES_REVIEW');
 const rows=[],seen=new Set();let after='';
 for(let pageNo=0;pageNo<1000;pageNo++){
  const page=getJson('/api/skus/catalog?limit=2000&after='+encodeURIComponent(after));
  if(!page||!Array.isArray(page.items)||page.items.length>2000||page.count!==page.items.length||!(page.next_after===null||typeof page.next_after==='string'))throw Error('SKU_SOURCE_PAGE_INVALID');
  let last=after;
  for(const item of page.items){
   if(!item||typeof item.sku!=='string'||!item.sku||item.sku.length>128||item.sku.trim()!==item.sku||/[\x00-\x1f]/.test(item.sku)||item.sku<=last||seen.has(item.sku)||typeof item.product_name!=='string'||!item.product_name.trim()||item.product_name.length>500||/[\x00-\x1f]/.test(item.product_name)||!Number.isFinite(Date.parse(item.updated_at)))throw Error('SKU_SOURCE_ROW_INVALID');
   last=item.sku;seen.add(item.sku);rows.push({sku:item.sku,product_name:item.product_name.trim(),source_updated_at:item.updated_at});
   if(rows.length>before.count)throw Error('SKU_SOURCE_COUNT_MISMATCH');
  }
  if(page.next_after===null){
   const end=pfd214SkuInfo_(getJson('/api/skus/catalog-info'));
   if(end.version!==before.version||end.count!==before.count||rows.length!==before.count||seen.size!==before.count)throw Error('SKU_SOURCE_CHANGED_DURING_PULL');
   return {unchanged:false,version:before.version,count:before.count,max_updated_at:before.max_updated_at,checked_at,last_successful_pull_at:new Date(clock()).toISOString(),rows};
  }
  if(!page.items.length||page.next_after!==last||page.next_after<=after)throw Error('SKU_SOURCE_CURSOR_INVALID');
  after=page.next_after;
 }
 throw Error('SKU_SOURCE_PAGE_LIMIT');
}
// Plan only: D173 does not supply Base Units. Existing units are retained;
// new SKUs must be completed manually, and absent D173 rows never delete local rows.
function pfd214PlanSkuNames_(localRows,snapshot){
 if(!snapshot||snapshot.unchanged||!Array.isArray(snapshot.rows))throw Error('SKU_SOURCE_SNAPSHOT_REQUIRED');
 const local=new Map(),changes=[],needs_units=[],unsupported=[];
 for(const r of localRows){if(!r.sku)continue;if(local.has(r.sku))throw Error('SKU_LOCAL_DUPLICATE');local.set(r.sku,r);}
 for(const r of snapshot.rows){
  if(!/^\d{8}$/.test(r.sku)||/^[=+@-]/.test(r.product_name)){unsupported.push(r.sku);continue;}
  const old=local.get(r.sku);
  if(!old||!old.base_unit){needs_units.push(r.sku);continue;}
  if(old.product_name!==r.product_name)changes.push({sku:r.sku,product_name:r.product_name,base_unit:old.base_unit,expected:{change_seq:old.change_seq,product_name:old.product_name,base_unit:old.base_unit}});
 }
 return {changes,needs_units,unsupported};
}
