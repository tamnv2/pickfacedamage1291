use rusqlite::{Connection,params};
use serde_json::{json,Value};
use base64::{Engine as _,engine::general_purpose::STANDARD};
use sha2::{Sha256,Digest};
use image::{ImageFormat,GenericImageView};
use std::{path::PathBuf,time::Duration,io::Cursor};
type R<T>=Result<T,String>;
fn err<T:std::fmt::Display>(e:T)->String{e.to_string()}
#[derive(Clone)]
pub struct Input{pub sku:String,pub date:String,pub hour:String,pub minute:String,pub shift:String,pub location:String,pub qty:String,pub base_override:Option<String>,pub paths:Vec<PathBuf>}
impl Default for Input{fn default()->Self{let now=chrono::Local::now();Self{sku:String::new(),date:now.format("%Y-%m-%d").to_string(),hour:now.format("%H").to_string(),minute:now.format("%M").to_string(),shift:"Ca 1".into(),location:String::new(),qty:"1".into(),base_override:None,paths:vec![]}}}
#[derive(Clone)]
pub struct Pending{pub id:String,pub sku:String,pub status:String,pub message:String,pub images:usize,pub report:Value}
pub struct Queue{db:Connection}
impl Queue{
 pub fn open()->R<Self>{
  let base=crate::storage::root()?;
  std::fs::create_dir_all(&base).map_err(err)?;
  Self::at(base.join("outbox-v2.db"))
 }
 pub(crate) fn at(path:PathBuf)->R<Self>{let db=Connection::open(path).map_err(err)?;db.busy_timeout(Duration::from_secs(5)).map_err(err)?;
 db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; CREATE TABLE IF NOT EXISTS pending(id TEXT PRIMARY KEY, uid TEXT NOT NULL, payload TEXT NOT NULL, status TEXT NOT NULL, message TEXT NOT NULL DEFAULT '', receipt TEXT NOT NULL DEFAULT '', created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP); CREATE INDEX IF NOT EXISTS pending_uid ON pending(uid,status);CREATE TABLE IF NOT EXISTS audit_pending(uid TEXT NOT NULL,event_id TEXT PRIMARY KEY,payload TEXT NOT NULL,sent INTEGER NOT NULL DEFAULT 0,created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);CREATE INDEX IF NOT EXISTS audit_pending_uid ON audit_pending(uid,sent);CREATE TABLE IF NOT EXISTS edit_pending(uid TEXT NOT NULL,op TEXT PRIMARY KEY,payload TEXT NOT NULL,status TEXT NOT NULL,message TEXT NOT NULL DEFAULT '',created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);CREATE INDEX IF NOT EXISTS edit_pending_uid ON edit_pending(uid,status);CREATE TABLE IF NOT EXISTS sku_local(uid TEXT NOT NULL,sku TEXT NOT NULL,body TEXT NOT NULL,source TEXT NOT NULL,hash TEXT NOT NULL,PRIMARY KEY(uid,sku));CREATE TABLE IF NOT EXISTS sku_local_receipts(uid TEXT NOT NULL,sku TEXT NOT NULL,hash TEXT NOT NULL,body TEXT NOT NULL,PRIMARY KEY(uid,sku,hash,body));").map_err(err)?;Ok(Self{db})}
 pub fn save(&self,uid:&str,payload:&Value)->R<String>{let id=payload["report"]["report_id"].as_str().ok_or("Thiếu ID")?;
 self.db.execute("INSERT INTO pending(id,uid,payload,status) VALUES (?1,?2,?3,'PENDING')",params![id,uid,payload.to_string()]).map_err(err)?;Ok(id.into())}
 pub fn save_local_skus(&mut self,uid:&str,changes:&[Value],source:&str,hash:&str)->R<()>{
  let t=self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
  for v in changes{let sku=v["sku"].as_str().ok_or("Thiếu SKU")?;t.execute("INSERT INTO sku_local(uid,sku,body,source,hash) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(uid,sku) DO UPDATE SET body=excluded.body,source=excluded.source,hash=excluded.hash",params![uid,sku,v.to_string(),source,hash]).map_err(err)?;}
  t.commit().map_err(err)
 }
 pub fn local_skus(&self,uid:&str,admin:bool)->R<Vec<Value>>{let mut s=self.db.prepare("SELECT s.uid,s.body,s.source,s.hash FROM sku_local s WHERE (s.uid=?1 OR ?2) AND NOT EXISTS(SELECT 1 FROM sku_local_receipts a WHERE a.uid=s.uid AND a.sku=s.sku AND a.hash=s.hash AND a.body=s.body) ORDER BY s.sku,s.uid").map_err(err)?;
  let rows=s.query_map(params![uid,admin],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).map_err(err)?;
  let mut result=vec![];for r in rows{let (owner,body,source,hash)=r.map_err(err)?;let mut v:Value=serde_json::from_str(&body).map_err(err)?;v["_owner"]=owner.into();v["_source"]=source.into();v["_hash"]=hash.into();result.push(v);}Ok(result)
 }
 pub fn approve_local_sku(&self,v:&Value)->R<()>{
  let owner=v["_owner"].as_str().ok_or("Thiếu chủ đề xuất")?;let sku=v["sku"].as_str().ok_or("Thiếu SKU")?;let hash=v["_hash"].as_str().ok_or("Thiếu hash")?;
  let body:String=self.db.query_row("SELECT body FROM sku_local WHERE uid=?1 AND sku=?2 AND hash=?3",params![owner,sku,hash],|r|r.get(0)).map_err(err)?;
  let mut actual=v.clone();let obj=actual.as_object_mut().ok_or("SKU không hợp lệ")?;for k in ["_owner","_source","_hash"]{obj.remove(k);}
  if serde_json::from_str::<Value>(&body).map_err(err)?!=actual{return Err("Đề xuất đã thay đổi local".into())}
  self.db.execute("INSERT OR IGNORE INTO sku_local_receipts(uid,sku,hash,body) VALUES(?1,?2,?3,?4)",params![owner,sku,hash,body]).map_err(err)?;Ok(())
 }
 pub fn rebase_edit(&mut self,uid:&str,old:&str,new:&Value)->R<String>{
  let id=new["operation_id"].as_str().ok_or("Thiếu ID mới")?;
  let t=self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
  let n=t.execute("UPDATE edit_pending SET status='ARCHIVED',message='Đã tạo thao tác mới sau so sánh' WHERE uid=?1 AND op=?2 AND status='CONFLICT'",params![uid,old]).map_err(err)?;if n!=1{return Err("Xung đột không còn chờ".into())}
  t.execute("INSERT INTO edit_pending(uid,op,payload,status) VALUES(?1,?2,?3,'PENDING')",params![uid,id,new.to_string()]).map_err(err)?;
  t.commit().map_err(err)?;Ok(id.into())
 }
 pub fn save_migrated(&self,uid:&str,p:&Value)->R<bool>{
  let id=p["report"]["report_id"].as_str().ok_or("Thiếu ID")?;
  let n=self.db.execute("INSERT INTO pending(id,uid,payload,status) VALUES (?1,?2,?3,'PENDING') ON CONFLICT(id) DO NOTHING",params![id,uid,p.to_string()]).map_err(err)?;
  if n==1{return Ok(true)}
  let existing:String=self.db.query_row("SELECT payload FROM pending WHERE id=?1 AND uid=?2",params![id,uid],|r|r.get(0)).map_err(err)?;
  let old:Value=serde_json::from_str(&existing).map_err(err)?;
  if old["report"]!=p["report"]||old["images"]!=p["images"]{return Err("Phiếu cũ xung đột với phiếu đã nhập; không ghi đè".into())}Ok(false)
 }
 pub fn list(&self,uid:&str)->R<Vec<Pending>>{let mut s=self.db.prepare("SELECT id,COALESCE(json_extract(payload,'$.report.sku'),'?'),status,message,COALESCE(json_array_length(payload,'$.images'),0),json_extract(payload,'$.report') FROM pending WHERE uid=?1 AND status!='SYNCED' ORDER BY created DESC").map_err(err)?;
 let rows=s.query_map([uid],|r|{Ok(Pending{id:r.get(0)?,sku:r.get(1)?,status:r.get(2)?,message:r.get(3)?,images:r.get::<_,u32>(4)? as usize,report:serde_json::from_str(&r.get::<_,String>(5)?).map_err(|e|rusqlite::Error::FromSqlConversionFailure(5,rusqlite::types::Type::Text,Box::new(e)))?})}).map_err(err)?;
 rows.collect::<Result<Vec<_>,_>>().map_err(err)}
 pub fn audit_add(&self,uid:&str,action:&str,details:Value)->R<()>{self.audit_add_device(uid,"rust-v2",action,details)}
 pub fn audit_add_device(&self,uid:&str,device:&str,action:&str,details:Value)->R<()>{
  let id=uuid::Uuid::new_v4().simple().to_string();let p=json!({"event_id":id,"device_id":device,"session_id":"","action":action,"client_time":chrono::Utc::now().to_rfc3339(),"details":details});
  self.db.execute("INSERT INTO audit_pending(uid,event_id,payload) VALUES(?1,?2,?3)",params![uid,id,p.to_string()]).map_err(err)?;Ok(())
 }
 pub fn audit_pending(&self,uid:&str)->R<Vec<Value>>{let mut s=self.db.prepare("SELECT payload FROM audit_pending WHERE uid=?1 AND sent=0 ORDER BY created,event_id LIMIT 20").map_err(err)?;let rows=s.query_map([uid],|r|r.get::<_,String>(0)).map_err(err)?;let mut out=vec![];for r in rows{out.push(serde_json::from_str(&r.map_err(err)?).map_err(err)?);}Ok(out)}
 pub fn audit_ack(&self,uid:&str,id:&str)->R<()>{self.db.execute("UPDATE audit_pending SET sent=1 WHERE uid=?1 AND event_id=?2",params![uid,id]).map_err(err)?;Ok(())}
 pub fn update_queue_counts(&self)->R<(u64,u64,u64)>{self.db.query_row("SELECT (SELECT COUNT(*) FROM pending WHERE status NOT IN ('SYNCED','ARCHIVED')),(SELECT COUNT(*) FROM edit_pending WHERE status NOT IN ('SYNCED','ARCHIVED')),(SELECT COUNT(*) FROM audit_pending WHERE sent=0)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(err)}
 pub fn unsent_count(&self)->R<u64>{self.db.query_row("SELECT (SELECT COUNT(*) FROM pending WHERE status IN ('PENDING','ERROR'))+(SELECT COUNT(*) FROM edit_pending WHERE status IN ('PENDING','ERROR','CONFLICT'))+(SELECT COUNT(*) FROM audit_pending WHERE sent=0)",[],|r|r.get(0)).map_err(err)}
 pub fn save_edit(&self,uid:&str,p:&Value)->R<String>{
  let op=p["operation_id"].as_str().ok_or("Thiếu ID thao tác")?;
  let raw=p.to_string();
  let n=self.db.execute("INSERT INTO edit_pending(uid,op,payload,status) VALUES(?1,?2,?3,'PENDING') ON CONFLICT(op) DO NOTHING",params![uid,op,raw]).map_err(err)?;
  if n==0{let existing:String=self.db.query_row("SELECT payload FROM edit_pending WHERE uid=?1 AND op=?2",params![uid,op],|r|r.get(0)).map_err(err)?;if existing!=raw{return Err("Thao tác đã lưu với nội dung khác; dùng hàng đợi sửa phiếu.".into())}}
  Ok(op.into())
 }
 pub fn pending_edit_ids(&self,uid:&str)->R<Vec<String>>{let mut s=self.db.prepare("SELECT op FROM edit_pending WHERE uid=?1 AND status IN ('PENDING','ERROR') ORDER BY created,op LIMIT 5").map_err(err)?;let rows=s.query_map([uid],|r|r.get::<_,String>(0)).map_err(err)?;rows.collect::<Result<Vec<_>,_>>().map_err(err)}
 pub fn edit_payload(&self,uid:&str,op:&str)->R<Value>{let s:String=self.db.query_row("SELECT payload FROM edit_pending WHERE uid=?1 AND op=?2 AND status IN ('PENDING','ERROR','CONFLICT')",params![uid,op],|r|r.get(0)).map_err(err)?;serde_json::from_str(&s).map_err(err)}
 pub fn edit_mark(&self,uid:&str,op:&str,status:&str,msg:&str)->R<()>{let n=self.db.execute("UPDATE edit_pending SET status=?1,message=?2 WHERE uid=?3 AND op=?4 AND status IN ('PENDING','ERROR','CONFLICT')",params![status,msg,uid,op]).map_err(err)?;if n!=1{return Err("Thao tác không còn chờ".into())}Ok(())}
 pub fn edits(&self,uid:&str)->R<Vec<(String,Value,String,String)>>{let mut s=self.db.prepare("SELECT op,payload,status,message FROM edit_pending WHERE uid=?1 AND status IN ('PENDING','ERROR','CONFLICT') ORDER BY created LIMIT 500").map_err(err)?;let rows=s.query_map([uid],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).map_err(err)?;let mut out=vec![];for x in rows{let (id,raw,status,msg)=x.map_err(err)?;let mut p:Value=serde_json::from_str(&raw).map_err(err)?;if let Some(a)=p["image_plan"].as_array_mut(){for im in a{if let Some(obj)=im.as_object_mut(){obj.remove("data_base64");}}}out.push((id,p,status,msg));}Ok(out)}

 pub fn pending_ids(&self,uid:&str)->R<Vec<String>>{
 let mut stmt=self.db.prepare("SELECT id FROM pending WHERE uid=?1 AND status IN ('PENDING','ERROR') ORDER BY created,id LIMIT 10").map_err(err)?;
 let rows=stmt.query_map([uid],|r|r.get::<_,String>(0)).map_err(err)?;rows.collect::<Result<Vec<_>,_>>().map_err(err)
 }
 pub fn payload(&self,uid:&str,id:&str)->R<Value>{let raw:String=self.db.query_row("SELECT payload FROM pending WHERE uid=?1 AND id=?2 AND status IN ('PENDING','ERROR')",params![uid,id],|r|r.get(0)).map_err(err)?;serde_json::from_str(&raw).map_err(err)}
 pub fn mark(&self,uid:&str,id:&str,status:&str,msg:&str,receipt:&Value)->R<()>{
 let n=self.db.execute("UPDATE pending SET status=?1,message=?2,receipt=?3 WHERE uid=?4 AND id=?5 AND status IN ('PENDING','ERROR')",params![status,msg,receipt.to_string(),uid,id]).map_err(err)?;
 if n!=1{return Err("Phiếu không còn chờ gửi".into())}Ok(())
 }
}
pub fn preserve_originals(uid:&str,id:&str,paths:&[PathBuf],images:&[Value])->R<()>{
 if paths.len()!=images.len()||!uid.bytes().all(|x|x.is_ascii_alphanumeric()||x==b'-'||x==b'_')||!id.bytes().all(|x|x.is_ascii_alphanumeric()||x==b'-'){return Err("Đường dẫn lưu ảnh không hợp lệ".into())}
 let root=crate::storage::root()?.join("originals").join(uid).join(id);
 if !paths.is_empty(){std::fs::create_dir_all(&root).map_err(err)?;}
 for (i,(p,im)) in paths.iter().zip(images).enumerate(){
  let raw=std::fs::read(p).map_err(err)?;if raw.len()>32*1024*1024{return Err("Ảnh gốc vượt giới hạn".into())}
  let hash=format!("{:x}",Sha256::digest(&raw));if im["original_sha256"]!=hash{return Err("Ảnh gốc đã thay đổi trong lúc lưu".into())}
  let target=root.join(format!("{}-{}.original",i+1,hash));
  match std::fs::OpenOptions::new().write(true).create_new(true).open(&target){Ok(mut f)=>{use std::io::Write;f.write_all(&raw).map_err(err)?;f.sync_all().map_err(err)?;},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{if std::fs::read(&target).map_err(err)?!=raw{return Err("Ảnh gốc local xung đột".into())}},Err(e)=>return Err(err(e))}
 }
 Ok(())
}
pub fn normalize_location(raw:&str)->R<String>{
 let t=raw.trim();let lower=t.to_ascii_lowercase();let t=if lower.starts_with("lta "){&t[4..]}else if lower.starts_with("shelving "){&t[9..]}else{t};
 let parts:Vec<_>=t.split('.').map(str::trim).collect();
 if !matches!(parts.len(),2|3)||parts.iter().any(|x|x.is_empty()||x.len()>2||!x.bytes().all(|b|b.is_ascii_digit())){return Err("Vị trí phải có dạng xx.yy hoặc xx.yy.zz".into());}
 let v:Vec<String>=parts.iter().map(|x|format!("{:02}",x.parse::<u32>().unwrap())).collect();Ok(format!("{} {}",if v.len()==2{"LTA"}else{"Shelving"},v.join(".")))
}
// v1.4.33 caps the long edge; never enlarge a heavy but small-dimension photo.
fn cap_upload_dimensions(img:image::DynamicImage)->image::DynamicImage{
    if img.width().max(img.height())>2560{img.resize(2560,2560,image::imageops::FilterType::Triangle)}else{img}
}
pub fn prepare(i:Input)->R<Value>{
 let sku=i.sku.trim();if sku.len()!=8||!sku.bytes().all(|b|b.is_ascii_digit()){return Err("SKU phải có 8 chữ số".into());}
 chrono::NaiveDate::parse_from_str(&i.date,"%Y-%m-%d").map_err(|_|"Ngày không hợp lệ")?;
 let h:u32=i.hour.parse().map_err(|_|"Giờ không hợp lệ")?;let m:u32=i.minute.parse().map_err(|_|"Phút không hợp lệ")?;
 let q:u32=i.qty.parse().map_err(|_|"Số lượng không hợp lệ")?;
 let loc=normalize_location(&i.location)?;
 if h>23||m>59||q==0||q>2147483647||loc.is_empty()||loc.chars().count()>200||loc.starts_with(['=','+','@','-'])||!matches!(i.shift.as_str(),"Ca 1"|"Ca 2")||i.paths.len()>5{return Err("Thông tin phiếu không hợp lệ".into());}
 let mut images=Vec::new();let mut total=0usize;let mut hashes=std::collections::HashSet::new();
 for (idx,p) in i.paths.iter().enumerate(){
   let meta=std::fs::metadata(p).map_err(err)?;if !meta.is_file()||meta.len()>32*1024*1024{return Err("Ảnh không hợp lệ hoặc vượt 32 MB".into());}
   let raw=std::fs::read(p).map_err(err)?;
   let original_sha=format!("{:x}",Sha256::digest(&raw));
   let mime=match image::guess_format(&raw).ok(){
    Some(ImageFormat::Jpeg)=>"image/jpeg",Some(ImageFormat::Png)=>"image/png",Some(ImageFormat::WebP)=>"image/webp",
    _ if raw.len()>=12&&&raw[4..8]==b"ftyp"&&[b"heic",b"heix",b"hevc",b"hevx",b"mif1",b"msf1",b"heim",b"heis"].iter().any(|b|raw[8..12]==b[..])=>"image/heic",
    _=>return Err("Chỉ hỗ trợ JPEG, PNG, WEBP, HEIC/HEIF".into())
   };
   let optimized=(||->R<Option<Vec<u8>>>{
    let fmt=match mime{"image/jpeg"=>ImageFormat::Jpeg,"image/png"=>ImageFormat::Png,"image/webp"=>ImageFormat::WebP,_=>return Ok(None)};
    let mut reader=image::ImageReader::with_format(Cursor::new(&raw),fmt);let mut limits=image::Limits::default();limits.max_image_width=Some(12000);limits.max_image_height=Some(12000);limits.max_alloc=Some(256*1024*1024);reader.limits(limits);
    let mut decoder=reader.into_decoder().map_err(err)?;use image::ImageDecoder;
    let orientation=decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img=image::DynamicImage::from_decoder(decoder).map_err(err)?;let (w,h)=img.dimensions();
    if raw.len()<=1024*1024&&w.max(h)<=2560{return Ok(None)}
    img.apply_orientation(orientation);let img=cap_upload_dimensions(img).to_rgba8();
    let rgb=image::RgbImage::from_fn(img.width(),img.height(),|x,y|{let p=img.get_pixel(x,y).0;let a=p[3] as u16;image::Rgb([0,1,2].map(|c|((p[c] as u16*a+255*(255-a)+127)/255) as u8))});
    let mut out=vec![];image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out,90).encode_image(&rgb).map_err(err)?;
    Ok(if out.len()<raw.len(){Some(out)}else{None})
   })();
   // Preserve original bytes if the codec cannot read the image, matching v1.4.33.
   let (bytes,mime)=match optimized{Ok(Some(out))=>(out,"image/jpeg"),_=>(raw,mime)};
   total+=bytes.len();if bytes.len()>8*1024*1024||total>12*1024*1024{return Err("Ảnh vượt giới hạn 8 MB/ảnh hoặc 12 MB/phiếu".into());}
   let sha=format!("{:x}",Sha256::digest(&bytes));if !hashes.insert(sha.clone()){return Err("Có ảnh trùng trong phiếu.".into());}
   images.push(json!({"sequence":idx+1,"mime_type":mime,"sha256":sha,"original_sha256":original_sha,"data_base64":STANDARD.encode(&bytes)}));
 }
 Ok(json!({"report":{"report_id":uuid::Uuid::new_v4().simple().to_string(),"sku":sku,"occurred_date":i.date,"hour":h,"minute":m,"shift":i.shift,"location":loc,"quantity":q,"base_override":i.base_override,"version":1,"created_at":chrono::Utc::now().to_rfc3339()},"images":images}))
}
pub fn validate_receipt(payload:&Value,result:&Value)->R<&'static str>{
 if result["report_id"]!=payload["report"]["report_id"]{return Err("ID phản hồi không khớp".into());}
 if result["duplicate"]==true{return if result["duplicate_report_id"].as_str().is_some_and(|x|!x.is_empty()){Ok("DUPLICATE")}else{Err("Thiếu ID phiếu trùng".into())};}
 if result["conflict"]==true{return Err("Xung đột phiếu, không ghi đè".into());}
 if result["change_seq"].as_u64().unwrap_or(0)==0{return Err("Thiếu change_seq".into());}
 let sent=payload["images"].as_array().ok_or("Ảnh local không hợp lệ")?;
 let got=result["images"].as_array().ok_or("Thiếu phản hồi ảnh")?;
 if sent.len()!=got.len(){return Err("Số ảnh chưa khớp".into());}
 for s in sent{let g=got.iter().find(|g|g["sequence"]==s["sequence"]).ok_or("Thiếu ảnh")?;
 if g["sha256"]!=s["sha256"]||!g["file_id"].as_str().is_some_and(|x|!x.is_empty())||!g["url"].as_str().is_some_and(|x|x.starts_with("https://drive.google.com/")){return Err("Phản hồi ảnh không hợp lệ".into());}}
 Ok("SYNCED")
}
#[cfg(test)]
mod tests{use super::*;
 #[test]fn upload_dimensions_never_enlarge(){for ((w,h),(tw,th)) in [((1200,800),(1200,800)),((2560,640),(2560,640)),((3200,1600),(2560,1280)),((800,3200),(640,2560))]{let a=image::DynamicImage::new_rgb8(w,h);assert_eq!(cap_upload_dimensions(a).dimensions(),(tw,th));}}
 #[test]fn audit_is_scoped_and_retryable(){let d=tempfile::tempdir().unwrap();let q=Queue::at(d.path().join("a.db")).unwrap();q.audit_add("a","LOGIN_SUCCESS",json!({})).unwrap();assert!(q.audit_pending("b").unwrap().is_empty());let rows=q.audit_pending("a").unwrap();assert_eq!(rows.len(),1);let id=rows[0]["event_id"].as_str().unwrap();q.audit_ack("b",id).unwrap();assert_eq!(q.audit_pending("a").unwrap().len(),1);q.audit_ack("a",id).unwrap();assert!(q.audit_pending("a").unwrap().is_empty());}
 #[test] fn legacy_location(){assert_eq!(normalize_location("1 . 2").unwrap(),"LTA 01.02");assert_eq!(normalize_location("shelving 1.2.3").unwrap(),"Shelving 01.02.03");for x in ["","A01","1..2","100.1","1.2.3.4"]{assert!(normalize_location(x).is_err());}}
 #[test] fn pending_scope(){let dir=tempfile::tempdir().unwrap();let q=Queue::at(dir.path().join("q.db")).unwrap();for (u,id) in [("a","1"),("b","2"),("a","3")]{q.save(u,&json!({"report":{"report_id":id},"images":[]})).unwrap();}assert_eq!(q.pending_ids("a").unwrap(),vec!["1","3"]);q.mark("a","1","SYNCED","",&Value::Null).unwrap();assert_eq!(q.pending_ids("a").unwrap(),vec!["3"]);}
 #[test]fn uid_isolation_and_retry(){let dir=tempfile::tempdir().unwrap();let q=Queue::at(dir.path().join("q.db")).unwrap();let p=json!({"report":{"report_id":"id","sku":"10000001"},"images":[]});q.save("a",&p).unwrap();assert!(q.payload("b","id").is_err());assert_eq!(q.payload("a","id").unwrap(),p);q.mark("a","id","ERROR","timeout",&Value::Null).unwrap();assert_eq!(q.payload("a","id").unwrap(),p);q.mark("a","id","SYNCED","",&json!({})).unwrap();assert!(q.payload("a","id").is_err());}
 #[test]fn receipt_must_match(){let p=json!({"report":{"report_id":"id"},"images":[]});assert_eq!(validate_receipt(&p,&json!({"report_id":"id","change_seq":1,"images":[]})).unwrap(),"SYNCED");assert!(validate_receipt(&p,&json!({"report_id":"other","change_seq":1,"images":[]})).is_err());}
 #[test]fn rejects_missing_image(){let p=json!({"report":{"report_id":"id"},"images":[{"sequence":1,"sha256":"hash"}]});assert!(validate_receipt(&p,&json!({"report_id":"id","change_seq":1,"images":[]})).is_err());}
}

#[cfg(test)]mod updater_queue_tests{use super::*;#[test]fn queue_counts_cover_all_rust_users_and_exclude_terminal_rows(){let d=tempfile::tempdir().unwrap();let q=Queue::at(d.path().join("outbox.db")).unwrap();q.db.execute_batch("INSERT INTO pending(id,uid,payload,status) VALUES('a','u1','{}','SYNCED'),('b','u2','{}','ERROR'),('c','u3','{}','SYNCING');INSERT INTO edit_pending(uid,op,payload,status) VALUES('u1','x','{}','ARCHIVED'),('u2','y','{}','CONFLICT');INSERT INTO audit_pending(uid,event_id,payload,sent) VALUES('u1','z','{}',0),('u2','ok','{}',1);").unwrap();assert_eq!(q.update_queue_counts().unwrap(),(2,1,1));assert!(crate::updater::check_counts(2,1,1).unwrap_err().contains("2 phiếu"));assert!(crate::updater::check_counts(0,0,1).unwrap_err().contains("1 nhật ký"));assert!(crate::updater::check_counts(0,0,0).is_ok());}}
