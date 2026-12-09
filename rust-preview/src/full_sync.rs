//! Full local image archive. Existing SHA-addressed image cache is reused.
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},fs,path::{Path,PathBuf},io::{Read,Write}};
use reqwest::blocking::Client;
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
fn valid_id(v:&str)->bool{!v.is_empty()&&v.len()<=200&&v.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
fn valid_hash(v:&str)->bool{v.len()==64&&v.bytes().all(|b|b.is_ascii_hexdigit())}
fn val<'a>(v:&'a Value,k:&str)->&'a str{v[k].as_str().unwrap_or("")}
fn checked_meta(p:&Path)->R<fs::Metadata>{
 let m=fs::symlink_metadata(p).map_err(err)?;
 #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if m.file_attributes()&0x400!=0{return Err("Không dùng liên kết trong kho ảnh".into())}}
 if m.file_type().is_symlink(){return Err("Không dùng liên kết trong kho ảnh".into())}Ok(m)
}
fn mkdir(p:&Path)->R<()>{if !p.exists(){fs::create_dir_all(p).map_err(err)?;}if !checked_meta(p)?.is_dir(){return Err("Kho ảnh không hợp lệ".into())}Ok(())}
fn root(uid:&str)->R<PathBuf>{if !valid_id(uid){return Err("Định danh kho ảnh không hợp lệ".into())}let base=crate::storage::path("image-cache")?;mkdir(&base)?;let p=base.join(uid);mkdir(&p)?;Ok(p)}
fn map_path(dir:&Path,id:&str)->R<PathBuf>{if !valid_id(id){return Err("ID ảnh không hợp lệ".into())}Ok(dir.join(format!("file-{id}.json")))}
fn hash_path(dir:&Path,sha:&str)->R<PathBuf>{if !valid_hash(sha){return Err("SHA-256 ảnh không hợp lệ".into())}Ok(dir.join(format!("{}.img",sha.to_lowercase())))}
fn read_map(dir:&Path,id:&str)->Option<Value>{let p=map_path(dir,id).ok()?;let m=checked_meta(&p).ok()?;if !m.is_file()||m.len()>4096{return None}serde_json::from_slice(&fs::read(p).ok()?).ok()}
fn valid_file(p:&Path,sha:&str,size:Option<u64>)->bool{
 let Ok(m)=checked_meta(p)else{return false};if !m.is_file()||m.len()>40*1024*1024||size.is_some_and(|n|n!=m.len()){return false}
 let Ok(mut f)=fs::File::open(p)else{return false};let mut h=Sha256::new();let mut buf=[0u8;65536];
 loop{match f.read(&mut buf){Ok(0)=>break,Ok(n)=>h.update(&buf[..n]),Err(_)=>return false}}
 format!("{:x}",h.finalize())==sha.to_lowercase()
}
fn atomic(p:&Path,bytes:&[u8])->R<()>{if p.exists(){checked_meta(p)?;}let tmp=p.with_extension(format!("tmp-{}",uuid::Uuid::new_v4().simple()));let result=(||{let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(err)?;f.write_all(bytes).map_err(err)?;f.sync_all().map_err(err)?;drop(f);crate::secure::replace(&tmp,p)})();if result.is_err(){let _=fs::remove_file(&tmp);}result}
fn marker(uid:&str)->R<String>{let p=root(uid)?.join("full-sync.enabled");let m=checked_meta(&p)?;if !m.is_file()||m.len()>100{return Err("Dấu đồng bộ không hợp lệ".into())}fs::read_to_string(p).map_err(err)}
pub fn enabled(uid:&str)->bool{let Ok(days)=crate::cache::Cache::open().and_then(|c|c.report_days(uid))else{return false};marker(uid).is_ok_and(|v|v==format!("full-sync-v227-{days}-batch")||v==format!("full-sync-v227-{days}-legacy"))}
fn batch_enabled(uid:&str)->bool{marker(uid).is_ok_and(|v|v.ends_with("-batch"))}
pub fn reconciliation_due(uid:&str)->bool{(root(uid).and_then(|dir|checked_meta(&dir.join("full-sync.enabled"))).ok().and_then(|m|m.modified().ok()).and_then(|t|t.elapsed().ok())).is_none_or(|age|age.as_secs()>=86400)}
pub fn incomplete(uid:&str)->R<()>{atomic(&root(uid)?.join("full-sync.enabled"),b"full-sync-v227-incomplete")}
pub fn pin(uid:&str)->R<()>{atomic(&root(uid)?.join("full-sync.pinned"),b"full-sync-v222")}
pub fn enable(uid:&str,batch:bool)->R<()>{let days=crate::cache::Cache::open()?.report_days(uid)?;let dir=root(uid)?;atomic(&dir.join("delta-image-queue-v227.json"),b"{}")?;atomic(&dir.join("full-sync.enabled"),format!("full-sync-v227-{days}-{}",if batch{"batch"}else{"legacy"}).as_bytes())}
pub fn pinned_dir(dir:&Path)->bool{dir.join("full-sync.pinned").is_file()||dir.join("full-sync.enabled").is_file()}
fn local_sha(dir:&Path,im:&Value,strict:bool)->Option<String>{
 let hash=val(im,"sha256").to_lowercase();let size=im["size"].as_u64();
 let sha=if valid_hash(&hash){hash}else{
  let m=read_map(dir,val(im,"file_id"))?;
  if size.is_some_and(|n|m["size"].as_u64()!=Some(n))||im["modified"].as_u64().is_some_and(|n|m["modified"].as_u64()!=Some(n)){return None}
  let s=val(&m,"sha256").to_owned();if !valid_hash(&s){return None}s
 };
 let p=hash_path(dir,&sha).ok()?;
 if strict{if !valid_file(&p,&sha,size){return None}}else{let m=checked_meta(&p).ok()?;if !m.is_file()||m.len()==0||size.is_some_and(|n|n!=m.len()){return None}}
 Some(sha)
}
pub fn cached(uid:&str,im:&Value)->R<Option<Vec<u8>>>{let dir=root(uid)?;let Some(sha)=local_sha(&dir,im,false)else{return Ok(None)};let p=hash_path(&dir,&sha)?;let b=fs::read(p).map_err(err)?;if format!("{:x}",Sha256::digest(&b))!=sha{return Ok(None)}Ok(Some(b))}
pub fn save(uid:&str,im:&Value,bytes:&[u8],modified:Option<u64>)->R<()>{
 let sha=format!("{:x}",Sha256::digest(bytes));save_verified(uid,im,bytes,modified,&sha)
}
fn save_verified(uid:&str,im:&Value,bytes:&[u8],modified:Option<u64>,sha:&str)->R<()>{
 let dir=root(uid)?;let expected=val(im,"sha256").to_lowercase();
 if valid_hash(&expected)&&sha!=expected{return Err("SHA-256 ảnh không khớp".into())}
 if bytes.len()>40*1024*1024||im["size"].as_u64().is_some_and(|n|n!=bytes.len() as u64){return Err("Dung lượng ảnh thay đổi hoặc vượt giới hạn".into())}
 let p=hash_path(&dir,&sha)?;if !valid_file(&p,&sha,Some(bytes.len() as u64)){if fs2::available_space(&dir).map_err(err)?<(bytes.len() as u64).saturating_add(64*1024*1024){return Err("Không đủ dung lượng ổ đĩa để lưu ảnh".into())}atomic(&p,bytes)?;}
 if !valid_hash(&expected){let body=json!({"sha256":sha,"size":bytes.len(),"modified":modified});atomic(&map_path(&dir,val(im,"file_id"))?,&serde_json::to_vec(&body).map_err(err)?)?;}
 Ok(())
}
#[derive(Clone,Debug)]
pub struct Plan{pub id:String,pub missing:Vec<Value>,pub meta:Value,pub total:u64}
impl Plan{
 pub fn build(dir:&Path,manifest:&Value,known_logs:&BTreeMap<String,u64>)->R<Self>{
  if manifest["schema"]!=1{return Err("Gateway chưa hỗ trợ kiểm tra dung lượng đầy đủ".into())}
  let images=manifest["images"].as_array().ok_or("Thiếu danh sách ảnh")?;
  let logs=manifest["logs"].as_array().ok_or("Thiếu danh sách nhật ký")?;
  let data=manifest["data"].as_object().ok_or("Thiếu dung lượng dữ liệu")?;
  let mut data_bytes=0u64;let mut data_count=0u64;for v in data.values(){data_bytes=data_bytes.checked_add(v["bytes"].as_u64().ok_or("Dung lượng dữ liệu không hợp lệ")?).ok_or("Dung lượng quá lớn")?;data_count=data_count.checked_add(v["count"].as_u64().ok_or("Số lượng dữ liệu không hợp lệ")?).ok_or("Số lượng quá lớn")?;}
  let mut missing=Vec::new();let mut image_bytes=0u64;let mut skipped=0u64;let mut seen=BTreeSet::new();
  for im in images{let id=val(im,"file_id");let sha=val(im,"sha256");let size=im["size"].as_u64().filter(|x|*x<=40*1024*1024).ok_or("Dung lượng ảnh không hợp lệ")?;
   if !valid_id(id)||im["modified"].as_u64().is_none()||(!sha.is_empty()&&!valid_hash(sha)){return Err("Metadata ảnh không hợp lệ".into())}
   if local_sha(dir,im,true).is_some(){skipped+=1;continue}
   let key=if valid_hash(sha){format!("sha:{}",sha.to_lowercase())}else{format!("id:{id}")};
   if !seen.insert(key){skipped+=1;continue}image_bytes=image_bytes.checked_add(size).ok_or("Dung lượng ảnh quá lớn")?;missing.push(im.clone());
  }
  let mut log_bytes=0u64;let mut log_count=0u64;for l in logs{let id=val(l,"id");let m=l["modified"].as_u64().ok_or("Metadata log không hợp lệ")?;let n=l["size"].as_u64().ok_or("Dung lượng log không hợp lệ")?;if !valid_id(id)||n>8*1024*1024{return Err("Metadata log không hợp lệ".into())}if known_logs.get(id).is_some_and(|v|*v>=m){continue}log_count+=1;log_bytes=log_bytes.checked_add(n).ok_or("Dung lượng log quá lớn")?;}
  let total=image_bytes.checked_add(data_bytes).and_then(|n|n.checked_add(log_bytes)).ok_or("Dung lượng quá lớn")?;
  let id=uuid::Uuid::new_v4().simple().to_string();
  let remote_missing=manifest["missing_images"].as_u64().ok_or("Thiếu trạng thái ảnh nguồn")?;
  let meta=json!({"id":id,"data":data,"data_count":data_count,"data_bytes":data_bytes,"images_total":images.len(),"images_missing":missing.len(),"images_skipped":skipped,"image_bytes":image_bytes,"missing_remote":remote_missing,"log_count":log_count,"log_bytes":log_bytes,"total":total,"network_estimate":data_bytes.saturating_add(log_bytes.saturating_mul(2)).saturating_add(image_bytes.saturating_mul(4).saturating_add(2)/3),"owner":manifest["ever_owner"]==true,"image_batch_v227":manifest["image_batch_v227"]==true,"report_state":manifest["report_state"]});
  Ok(Self{id,missing,meta,total})
 }
 pub fn check_disk(&self)->R<()>{let reserve=64*1024*1024u64;let needed=self.total.saturating_mul(2).saturating_add(reserve);for g in ["cache","archive","image-cache"]{let p=crate::storage::group_dir(g)?;if fs2::available_space(&p).map_err(err)?<needed{return Err(format!("Không đủ dung lượng trống: {}",p.display()))}}Ok(())}
}
pub fn preflight(c:&Client,id:&crate::device::Identity,uid:&str)->R<Plan>{
 let cache=crate::cache::Cache::open()?;let days=cache.report_days(uid)?;let a=crate::local_store::Archive::open()?;
 let v=crate::live::post(c,id.envelope("full_sync_preflight_v222",json!({"include_owner":crate::device::ever_owner(),"verify_source_v227":true,"report_days":days,"products_after":cache.position(uid,0)?.0,"reports_after":cache.position(uid,1)?.0,"report_known":cache.report_known(uid,cache.position(uid,1)?.0)?,"trash_version":a.trash(uid)?.and_then(|x|x["version"].as_str().map(str::to_owned)),"audit":if crate::device::ever_owner(){a.audit_cursor(uid)?}else{Value::Null},"usage_version":a.usage(uid)?.and_then(|x|x["version"].as_str().map(str::to_owned))})))?;
 if days!=0&&v["report_days"].as_u64()!=Some(u64::from(days)){return Err("Gateway chưa hỗ trợ phạm vi đồng bộ".into())}
 let known=if v["ever_owner"]==true{a.log_versions(uid)?}else{BTreeMap::new()};Plan::build(&root(uid)?,&v,&known)
}
pub fn download(c:&Client,id:&crate::device::Identity,uid:&str,im:&Value)->R<bool>{
 let dir=root(uid)?;if local_sha(&dir,im,true).is_some(){return Ok(false)}
 let fid=val(im,"file_id");if !valid_id(fid){return Err("ID ảnh không hợp lệ".into())}
 if let Some(size)=im["size"].as_u64(){if fs2::available_space(&dir).map_err(err)?<size.saturating_add(64*1024*1024){return Err("Không đủ dung lượng trống".into())}}
 let r=crate::live::post(c,id.envelope("get_image",json!({"file_id":fid,"include_modified":true})))?;
 if r["file_id"]!=fid{return Err("ID ảnh phản hồi sai".into())}
 let modified=r["modified"].as_u64();
 if im["modified"].as_u64().is_some_and(|v|modified!=Some(v)){return Err("Ảnh nguồn đã đổi; kiểm tra lại dung lượng trước khi tải".into())}
 let text=r["data_base64"].as_str().filter(|s|s.len()<=55*1024*1024).ok_or("Dữ liệu ảnh không hợp lệ")?;
 use base64::Engine;let b=base64::engine::general_purpose::STANDARD.decode(text).map_err(err)?;
 save(uid,im,&b,modified)?;Ok(true)
}

const BATCH_TARGET:u64=4_000_000;
const IMAGE_HARD_MAX:u64=40*1024*1024;
pub fn batches(images:&[Value])->R<Vec<Vec<Value>>>{
 let mut out=Vec::new();let mut batch=Vec::new();let mut total=0u64;
 for im in images{
  let size=im["size"].as_u64().filter(|n|*n>0&&*n<=IMAGE_HARD_MAX).ok_or("Dung lượng ảnh không hợp lệ")?;
  if !batch.is_empty()&&(batch.len()==10||total.saturating_add(size)>BATCH_TARGET){out.push(std::mem::take(&mut batch));total=0;}
  batch.push(im.clone());total+=size;
  if size>BATCH_TARGET{out.push(std::mem::take(&mut batch));total=0;}
 }
 if !batch.is_empty(){out.push(batch)}
 Ok(out)
}
pub fn download_batch(c:&Client,id:&crate::device::Identity,uid:&str,images:&[Value])->R<u64>{download_batch_inner(c,id,uid,images,false).map(|(n,_)|n)}
fn download_batch_inner(c:&Client,id:&crate::device::Identity,uid:&str,images:&[Value],delta:bool)->R<(u64,bool)>{
 let dir=root(uid)?;let mut pending=BTreeMap::<String,&Value>::new();let mut items=Vec::new();let mut bytes=0u64;
 for im in images{
  if local_sha(&dir,im,true).is_some(){continue}
  let fid=val(im,"file_id");let size=im["size"].as_u64().filter(|n|*n>0&&*n<=IMAGE_HARD_MAX);if !delta&&size.is_none(){return Err("Dung lượng ảnh không hợp lệ".into())}
  if !valid_id(fid)||pending.insert(fid.to_owned(),im).is_some(){return Err("ID ảnh không hợp lệ hoặc trùng".into())}
  bytes=bytes.checked_add(size.unwrap_or(0)).ok_or("Dung lượng ảnh quá lớn")?;
  items.push(json!({"file_id":fid,"size":size,"modified":im["modified"],"sha256":im["sha256"]}));
 }
 if pending.is_empty(){return Ok((0,false))}
 if pending.len()>10||!delta&&pending.len()>1&&bytes>BATCH_TARGET{return Err("Lô ảnh vượt giới hạn".into())}
 if fs2::available_space(&dir).map_err(err)?<(if delta{IMAGE_HARD_MAX}else{bytes}).saturating_add(64*1024*1024){return Err("Không đủ dung lượng trống".into())}
 let mut response=crate::live::post(c,id.envelope("get_images_batch_v227",json!({"items":items,"delta":delta})))?;
 if response["schema"]!=1{return Err("Schema lô ảnh không hợp lệ".into())}
 let results=response["items"].as_array().ok_or("Thiếu kết quả lô ảnh")?;
 if results.len()!=pending.len(){return Err("Thiếu kết quả lô ảnh".into())}
 let mut seen=BTreeSet::new();let mut received=0u64;let mut successes=0u64;
 for r in results{
  let fid=val(r,"file_id");let im=pending.get(fid).ok_or("ID ảnh phản hồi sai")?;
  if !seen.insert(fid.to_owned()){return Err("ID ảnh phản hồi trùng".into())}
  if r["status"]=="ok"{
   let size=r["size"].as_u64().filter(|n|*n>0&&*n<=IMAGE_HARD_MAX&&im["size"].as_u64().is_none_or(|v|v==*n)).ok_or("Dung lượng ảnh phản hồi sai")?;successes+=1;
   received=received.checked_add(size).ok_or("Dung lượng ảnh phản hồi sai")?;
   if im["modified"].as_u64().is_some_and(|n|r["modified"].as_u64()!=Some(n))||!valid_hash(val(r,"sha256")){return Err("Metadata ảnh phản hồi sai".into())}
  }
 }
 if response["original_bytes"].as_u64()!=Some(received)||(!delta&&received>bytes)||(delta&&received>BATCH_TARGET&&successes!=1){return Err("Tổng dung lượng phản hồi sai".into())}
 // Commit each successful image independently; a later retry preflight skips it.
 let mut count=0u64;let mut failed=false;let mut deferred=false;
 for r in response["items"].as_array_mut().unwrap(){
  if delta&&r["status"]=="deferred"{deferred=true;continue}if r["status"]!="ok"{failed=true;continue}
  let fid=val(r,"file_id").to_owned();let im=pending[&fid];
  let data=std::mem::take(&mut r["data_base64"]);
  let result=(||->R<()>{use base64::Engine;
   let text=data.as_str().filter(|s|s.len()<=55*1024*1024).ok_or("Dữ liệu ảnh không hợp lệ")?;
   let raw=base64::engine::general_purpose::STANDARD.decode(text).map_err(err)?;
   let sha=format!("{:x}",Sha256::digest(&raw));
   if r["size"].as_u64()!=Some(raw.len() as u64)||sha!=val(r,"sha256").to_lowercase()||r["modified"].as_u64().is_none(){return Err("Hash, phiên bản hoặc dung lượng ảnh sai".into())}
   save_verified(uid,im,&raw,r["modified"].as_u64(),&sha)
  })();
  if result.is_ok(){count+=1}else{failed=true}
 }
 if failed{return Err("Một số ảnh chưa tải được; giữ ảnh đã xác minh, thử lại để tiếp tục".into())}Ok((count,deferred))
}

// A derived queue keyed by the durable report cursor, range and trash version.
// It can be rebuilt from SQLite at any point; it never replaces the outbox
// or the authoritative report/trash cache.
const QUEUE_LIMIT:u64=16*1024*1024;
struct ImageQueue{schema:u8,report_cursor:u64,days:u32,trash_version:String,after:String,pending:BTreeMap<String,Value>}
impl ImageQueue{
 fn load(p:&Path,cursor:u64,days:u32,version:&str)->Option<Self>{
  let m=checked_meta(p).ok()?;if !m.is_file()||m.len()>QUEUE_LIMIT{return None}
  let v:Value=serde_json::from_slice(&fs::read(p).ok()?).ok()?;
  let q=Self{schema:u8::try_from(v["schema"].as_u64()?).ok()?,report_cursor:v["report_cursor"].as_u64()?,days:u32::try_from(v["days"].as_u64()?).ok()?,trash_version:v["trash_version"].as_str()?.to_owned(),after:v["after"].as_str()?.to_owned(),pending:v["pending"].as_object()?.iter().map(|(k,v)|(k.clone(),v.clone())).collect()};
  if q.schema!=1||q.report_cursor!=cursor||q.days!=days||q.trash_version!=version||version.is_empty()||q.pending.iter().any(|(id,v)|!valid_id(id)||id!=val(v,"file_id")){return None}Some(q)
 }
 fn save(&self,p:&Path)->R<()>{let bytes=serde_json::to_vec(&json!({"schema":self.schema,"report_cursor":self.report_cursor,"days":self.days,"trash_version":self.trash_version,"after":self.after,"pending":self.pending})).map_err(err)?;if bytes.len() as u64>QUEUE_LIMIT{return Err("Hàng đợi ảnh vượt giới hạn; giữ dữ liệu local".into())}atomic(p,&bytes)}
 fn select(&self,n:usize)->Vec<Value>{self.pending.iter().filter(|(k,_)|k.as_str()>self.after.as_str()).chain(self.pending.iter().filter(|(k,_)|k.as_str()<=self.after.as_str())).take(n).map(|(_,v)|v.clone()).collect()}
 fn build<'a>(dir:&Path,cursor:u64,days:u32,version:&str,images:impl Iterator<Item=&'a Value>)->R<Self>{
  let mut refs=BTreeMap::<String,Value>::new();
  for im in images{
   let fid=val(im,"file_id");if !valid_id(fid){return Err("Phiếu có tham chiếu ảnh không hợp lệ; cần đối soát".into())}
   let hash=val(im,"sha256");if !hash.is_empty()&&!valid_hash(hash){return Err("Hash ảnh không hợp lệ; cần đối soát".into())}
   if let Some(old)=refs.get(fid){let a=val(old,"sha256");if !a.is_empty()&&!hash.is_empty()&&!a.eq_ignore_ascii_case(hash){return Err("Metadata ảnh xung đột; cần đối soát".into())}if !a.is_empty(){continue}}
   refs.insert(fid.to_owned(),im.clone());
  }
  refs.retain(|_,im|local_sha(dir,im,false).is_none());
  Ok(Self{schema:1,report_cursor:cursor,days,trash_version:version.into(),after:String::new(),pending:refs})
 }
}
pub fn auto_batch(c:&Client,id:&crate::device::Identity,uid:&str)->R<bool>{
 if !enabled(uid){return Ok(false)}let dir=root(uid)?;
 let cache=crate::cache::Cache::open()?;let (cursor,complete)=cache.position(uid,1)?;if !complete{return Ok(true)}
 let days=cache.report_days(uid)?;
 let trash=crate::local_store::Archive::open()?.trash(uid)?;
 let version=trash.as_ref().and_then(|v|v["version"].as_str()).unwrap_or("");
 let p=dir.join("delta-image-queue-v227.json");
 let mut q=if let Some(q)=ImageQueue::load(&p,cursor,days,version){q}else{
  let (actual,complete,reports)=cache.report_snapshot(uid)?;
  if cursor!=actual||!complete{return Ok(true)}
  let images=reports.values().flat_map(|r|r["_images"].as_array().into_iter().flatten()).chain(trash.as_ref().into_iter().flat_map(|t|t["rows"].as_array().into_iter().flatten()).flat_map(|r|r["images"].as_array().into_iter().flatten()));
  let q=ImageQueue::build(&dir,cursor,days,version,images)?;q.save(&p)?;q
 };
 if q.pending.is_empty(){return Ok(false)}
 let use_batch=batch_enabled(uid);
 let selected=q.select(if use_batch{10}else{3});
 // Always advance and persist the scan position even on a partially failed
 // batch. This prevents a bad reference from starving other valid images.
 q.after=val(selected.last().ok_or("Hàng đợi ảnh không hợp lệ")?,"file_id").to_owned();q.save(&p)?;
 let result=if use_batch{download_batch_inner(c,id,uid,&selected,true).map(|_|())}else{let mut result=Ok(());for im in &selected{if let Err(e)=download(c,id,uid,im){result=Err(e);break}}result};
 // On restart after a crash, the verified image file is checked again before
 // any network call. Never acknowledge a failed or corrupt image as complete.
 for im in &selected{if local_sha(&dir,im,true).is_some(){q.pending.remove(val(im,"file_id"));}}
 q.save(&p)?;result?;Ok(!q.pending.is_empty())
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn excludes_verified_and_duplicate_images(){let d=tempfile::tempdir().unwrap();let bytes=b"abc";let sha=format!("{:x}",Sha256::digest(bytes));fs::write(hash_path(d.path(),&sha).unwrap(),bytes).unwrap();
 let manifest=json!({"schema":1,"ever_owner":false,"data":{"reports":{"count":2,"bytes":40}},"logs":[],"missing_images":0,"images":[{"file_id":"a","sha256":sha,"size":3,"modified":1},{"file_id":"b","sha256":"","size":5,"modified":1},{"file_id":"b","sha256":"","size":5,"modified":1}]});
 let p=Plan::build(d.path(),&manifest,&BTreeMap::new()).unwrap();assert_eq!(p.meta["images_missing"],1);assert_eq!(p.total,45);fs::write(hash_path(d.path(),&sha).unwrap(),b"bad").unwrap();let p=Plan::build(d.path(),&manifest,&BTreeMap::new()).unwrap();assert_eq!(p.meta["images_missing"],2);assert_eq!(p.total,48);}
 #[test]fn legacy_mapping_checks_version_and_bytes(){let d=tempfile::tempdir().unwrap();let sha=format!("{:x}",Sha256::digest(b"abc"));fs::write(hash_path(d.path(),&sha).unwrap(),b"abc").unwrap();fs::write(map_path(d.path(),"a").unwrap(),json!({"sha256":sha,"size":3,"modified":12}).to_string()).unwrap();assert!(local_sha(d.path(),&json!({"file_id":"a","size":3,"modified":12}),true).is_some());assert!(local_sha(d.path(),&json!({"file_id":"a","size":3,"modified":13}),true).is_none());}
}

#[cfg(test)]mod pfd227_batch_tests{use super::*;#[test]fn batches_respect_bytes_count_and_large_single(){let images=(0..12).map(|i|json!({"file_id":format!("a{i}"),"size":1})).chain([json!({"file_id":"large","size":5_000_000}),json!({"file_id":"b","size":2_100_000}),json!({"file_id":"c","size":2_100_000})]).collect::<Vec<_>>();let b=batches(&images).unwrap();assert_eq!(b.iter().map(Vec::len).collect::<Vec<_>>(),vec![10,2,1,1,1]);assert!(batches(&[json!({"size":IMAGE_HARD_MAX+1})]).is_err());}}

#[cfg(test)]mod queue_v227_tests{use super::*;#[test]fn queue_restart_fairness_and_rebuild(){let d=tempfile::tempdir().unwrap();let path=d.path().join("queue.json");let images=(0..780).map(|i|json!({"file_id":format!("f{i:04}"),"sha256":""})).collect::<Vec<_>>();let mut q=ImageQueue::build(d.path(),750,0,"v1",images.iter()).unwrap();assert_eq!(q.pending.len(),780);let first=q.select(10);q.after=val(first.last().unwrap(),"file_id").into();q.pending.remove("f0000");q.save(&path).unwrap();let q=ImageQueue::load(&path,750,0,"v1").unwrap();assert_eq!(q.pending.len(),779);assert_eq!(val(&q.select(10)[0],"file_id"),"f0010");assert!(ImageQueue::load(&path,751,0,"v1").is_none());assert!(ImageQueue::load(&path,750,30,"v1").is_none());assert!(ImageQueue::load(&path,750,0,"v2").is_none());}#[test]fn conflict_detected_even_if_first_hash_is_local(){let d=tempfile::tempdir().unwrap();let sha=format!("{:x}",Sha256::digest(b"abc"));fs::write(hash_path(d.path(),&sha).unwrap(),b"abc").unwrap();let ims=[json!({"file_id":"a","sha256":sha}),json!({"file_id":"a","sha256":"0".repeat(64)})];assert!(ImageQueue::build(d.path(),1,0,"v",ims.iter()).is_err());}}

pub fn reconcile_source(c:&Client,id:&crate::device::Identity,uid:&str,state:&Value,cancel:&std::sync::atomic::AtomicBool)->R<bool>{
 if state.is_null(){return Ok(false)} // Older approved Gateway compatibility.
 let mut cache=crate::cache::Cache::open()?;let days=cache.report_days(uid)?;
 let cursor=state["cursor"].as_u64().ok_or("Cursor nguồn không hợp lệ")?;
 let count=state["count"].as_u64().filter(|n|*n<=200_000).ok_or("Số phiếu nguồn vượt giới hạn đối soát")?;
 let hash=state["digest"].as_str().filter(|s|valid_hash(s)).ok_or("Hash nguồn không hợp lệ")?;
 if state["schema"]!=1||state["days"].as_u64()!=Some(u64::from(days)){return Err("Phạm vi đối soát đã thay đổi".into())}
 let (local,complete,rows)=cache.report_snapshot(uid)?;
 if complete&&local==cursor&&rows.len() as u64==count&&crate::cache::report_digest(&rows)?==hash{return Ok(false)}
 drop(rows);let mut collected=Vec::new();let mut offset=0u64;let mut bytes=0u64;
 loop{
  if cancel.load(std::sync::atomic::Ordering::Relaxed){return Err("Đã dừng đối soát".into())}
  let v=crate::live::post(c,id.envelope("report_snapshot_v227",json!({"report_days":days,"expected_cursor":cursor,"expected_digest":hash,"offset":offset})))?;
  if v["state"]!=*state||v["offset"].as_u64()!=Some(offset){return Err("Nguồn đã thay đổi; đối soát lại".into())}
  let page=v["rows"].as_array().filter(|a|a.len()<=150).ok_or("Trang đối soát không hợp lệ")?;
  let next=offset+page.len() as u64;let more=v["has_more"]==true;
  if next>count||v["next_offset"].as_u64()!=Some(next)||more!=(next<count)||more&&page.is_empty(){return Err("Cursor trang đối soát không hợp lệ".into())}
  bytes=bytes.saturating_add(serde_json::to_vec(page).map_err(err)?.len() as u64);if bytes>128*1024*1024{return Err("Ảnh chụp nguồn vượt giới hạn local".into())}
  collected.extend(page.iter().cloned());offset=next;if !more{break}
 }
 if cancel.load(std::sync::atomic::Ordering::Relaxed){return Err("Đã dừng đối soát".into())}
 cache.reconcile_reports(uid,local,days,state,&collected)?;Ok(true)
}

// Phase receipt is independent of verified files and SQLite cursors. After
// interruption the plan is refreshed, never reusing stale source metadata.
pub fn bootstrap_phase(uid:&str,phase:&str,plan:Option<&Plan>)->R<()>{
 if !matches!(phase,"planning"|"metadata"|"data"|"logs"|"images"|"reconcile"|"complete"|"paused"|"error"){return Err("Trạng thái bootstrap không hợp lệ".into())}
 let dir=root(uid)?;let p=dir.join("bootstrap-v227.json");let days=crate::cache::Cache::open()?.report_days(uid)?;
 let prior=checked_meta(&p).ok().filter(|m|m.is_file()&&m.len()<=8192).and_then(|_|fs::read(&p).ok()).and_then(|b|serde_json::from_slice::<Value>(&b).ok()).filter(|v|v["days"].as_u64()==Some(u64::from(days))).unwrap_or_else(||json!({}));
 let previous=if matches!(phase,"paused"|"error"){prior["phase"].clone()}else{Value::Null};
 let summary=if let Some(plan)=plan{json!({"missing":plan.meta["images_missing"],"image_bytes":plan.meta["image_bytes"],"missing_remote":plan.meta["missing_remote"],"data_bytes":plan.meta["data_bytes"]})}else{prior["plan"].clone()};
 let v=json!({"schema":1,"days":days,"phase":phase,"previous_phase":previous,"updated_at":chrono::Utc::now().to_rfc3339(),"plan":summary});
 atomic(&p,&serde_json::to_vec(&v).map_err(err)?)
}
