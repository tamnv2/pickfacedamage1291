use rusqlite::{Connection,params};
use serde_json::{json,Value};
use base64::{Engine as _,engine::general_purpose::STANDARD};
use sha2::{Sha256,Digest};
use image::{ImageFormat,GenericImageView};
use std::{path::PathBuf,time::Duration,io::Cursor};
type R<T>=Result<T,String>;
fn err<T:std::fmt::Display>(e:T)->String{e.to_string()}
#[derive(Clone)]
pub struct Input{pub sku:String,pub date:String,pub hour:String,pub minute:String,pub shift:String,pub location:String,pub qty:String,pub paths:Vec<PathBuf>}
impl Default for Input{fn default()->Self{let now=chrono::Local::now();Self{sku:String::new(),date:now.format("%Y-%m-%d").to_string(),hour:now.format("%H").to_string(),minute:now.format("%M").to_string(),shift:"Ca 1".into(),location:String::new(),qty:"1".into(),paths:vec![]}}}
#[derive(Clone)]
pub struct Pending{pub id:String,pub sku:String,pub status:String,pub message:String,pub images:usize}
pub struct Queue{db:Connection}
impl Queue{
 pub fn open()->R<Self>{
  let base=std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or("Không tìm thấy LocalAppData")?.join("PickfaceDamage1291-RustPreview");
  std::fs::create_dir_all(&base).map_err(err)?;
  Self::at(base.join("outbox-v2.db"))
 }
 fn at(path:PathBuf)->R<Self>{let db=Connection::open(path).map_err(err)?;db.busy_timeout(Duration::from_secs(5)).map_err(err)?;
 db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; CREATE TABLE IF NOT EXISTS pending(id TEXT PRIMARY KEY, uid TEXT NOT NULL, payload TEXT NOT NULL, status TEXT NOT NULL, message TEXT NOT NULL DEFAULT '', receipt TEXT NOT NULL DEFAULT '', created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP); CREATE INDEX IF NOT EXISTS pending_uid ON pending(uid,status);").map_err(err)?;Ok(Self{db})}
 pub fn save(&self,uid:&str,payload:&Value)->R<String>{let id=payload["report"]["report_id"].as_str().ok_or("Thiếu ID")?;
 self.db.execute("INSERT INTO pending(id,uid,payload,status) VALUES (?1,?2,?3,'PENDING')",params![id,uid,payload.to_string()]).map_err(err)?;Ok(id.into())}
 pub fn list(&self,uid:&str)->R<Vec<Pending>>{let mut s=self.db.prepare("SELECT id,payload,status,message FROM pending WHERE uid=?1 ORDER BY created DESC LIMIT 500").map_err(err)?;
 let rows=s.query_map([uid],|r|{let data:String=r.get(1)?;let v:Value=serde_json::from_str(&data).unwrap_or(Value::Null);Ok(Pending{id:r.get(0)?,sku:v["report"]["sku"].as_str().unwrap_or("?").into(),status:r.get(2)?,message:r.get(3)?,images:v["images"].as_array().map_or(0,Vec::len)})}).map_err(err)?;
 rows.collect::<Result<Vec<_>,_>>().map_err(err)}
 pub fn payload(&self,uid:&str,id:&str)->R<Value>{let raw:String=self.db.query_row("SELECT payload FROM pending WHERE uid=?1 AND id=?2 AND status IN ('PENDING','ERROR')",params![uid,id],|r|r.get(0)).map_err(err)?;serde_json::from_str(&raw).map_err(err)}
 pub fn mark(&self,uid:&str,id:&str,status:&str,msg:&str,receipt:&Value)->R<()>{
 let n=self.db.execute("UPDATE pending SET status=?1,message=?2,receipt=?3 WHERE uid=?4 AND id=?5 AND status IN ('PENDING','ERROR')",params![status,msg,receipt.to_string(),uid,id]).map_err(err)?;
 if n!=1{return Err("Phiếu không còn chờ gửi".into())}Ok(())
 }
}
pub fn prepare(i:Input)->R<Value>{
 let sku=i.sku.trim();if sku.len()!=8||!sku.bytes().all(|b|b.is_ascii_digit()){return Err("SKU phải có 8 chữ số".into());}
 chrono::NaiveDate::parse_from_str(&i.date,"%Y-%m-%d").map_err(|_|"Ngày không hợp lệ")?;
 let h:u32=i.hour.parse().map_err(|_|"Giờ không hợp lệ")?;let m:u32=i.minute.parse().map_err(|_|"Phút không hợp lệ")?;
 let q:u32=i.qty.parse().map_err(|_|"Số lượng không hợp lệ")?;
 let loc=i.location.trim();
 if h>23||m>59||q==0||q>2147483647||loc.is_empty()||loc.chars().count()>200||loc.starts_with(['=','+','@','-'])||!matches!(i.shift.as_str(),"Ca 1"|"Ca 2")||i.paths.len()>5{return Err("Thông tin phiếu không hợp lệ".into());}
 let mut images=Vec::new();let mut total=0usize;
 for (idx,p) in i.paths.iter().enumerate(){
   let meta=std::fs::metadata(p).map_err(err)?;if !meta.is_file()||meta.len()>32*1024*1024{return Err("Ảnh không hợp lệ hoặc vượt 32 MB".into());}
   let raw=std::fs::read(p).map_err(err)?;
   let fmt=image::guess_format(&raw).map_err(|_|"Chỉ hỗ trợ JPEG/PNG")?;
   if !matches!(fmt,ImageFormat::Jpeg|ImageFormat::Png){return Err("Bản này chỉ hỗ trợ JPEG/PNG".into());}
   let mut reader=image::ImageReader::with_format(Cursor::new(&raw),fmt);
   let mut limits=image::Limits::default();limits.max_image_width=Some(12000);limits.max_image_height=Some(12000);limits.max_alloc=Some(256*1024*1024);reader.limits(limits);
   let mut decoder=reader.into_decoder().map_err(err)?;
   use image::ImageDecoder;
   let orientation=decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
   let mut img=image::DynamicImage::from_decoder(decoder).map_err(err)?;
   let (w,h)=img.dimensions();
   let (bytes,mime)=if raw.len()<=1024*1024&&w.max(h)<=2560{(raw,if fmt==ImageFormat::Jpeg{"image/jpeg"}else{"image/png"})}else{
     img.apply_orientation(orientation);let img=img.resize(2560,2560,image::imageops::FilterType::Triangle).to_rgba8();
     let rgb=image::RgbImage::from_fn(img.width(),img.height(),|x,y|{let p=img.get_pixel(x,y).0;let a=p[3] as u16;image::Rgb([0,1,2].map(|c|((p[c] as u16*a+255*(255-a)+127)/255) as u8))});
     let mut out=vec![];image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out,90).encode_image(&rgb).map_err(err)?;
     if out.len()<raw.len(){(out,"image/jpeg")}else{(raw,if fmt==ImageFormat::Jpeg{"image/jpeg"}else{"image/png"})}
   };
   total+=bytes.len();if bytes.len()>8*1024*1024||total>12*1024*1024{return Err("Ảnh vượt giới hạn 8 MB/ảnh hoặc 12 MB/phiếu".into());}
   let sha=format!("{:x}",Sha256::digest(&bytes));
   images.push(json!({"sequence":idx+1,"mime_type":mime,"sha256":sha,"data_base64":STANDARD.encode(&bytes)}));
 }
 Ok(json!({"report":{"report_id":uuid::Uuid::new_v4().simple().to_string(),"sku":sku,"occurred_date":i.date,"hour":h,"minute":m,"shift":i.shift,"location":loc,"quantity":q,"version":1},"images":images}))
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
 #[test]fn uid_isolation_and_retry(){let dir=tempfile::tempdir().unwrap();let q=Queue::at(dir.path().join("q.db")).unwrap();let p=json!({"report":{"report_id":"id","sku":"10000001"},"images":[]});q.save("a",&p).unwrap();assert!(q.payload("b","id").is_err());assert_eq!(q.payload("a","id").unwrap(),p);q.mark("a","id","ERROR","timeout",&Value::Null).unwrap();assert_eq!(q.payload("a","id").unwrap(),p);q.mark("a","id","SYNCED","",&json!({})).unwrap();assert!(q.payload("a","id").is_err());}
 #[test]fn receipt_must_match(){let p=json!({"report":{"report_id":"id"},"images":[]});assert_eq!(validate_receipt(&p,&json!({"report_id":"id","change_seq":1,"images":[]})).unwrap(),"SYNCED");assert!(validate_receipt(&p,&json!({"report_id":"other","change_seq":1,"images":[]})).is_err());}
 #[test]fn rejects_missing_image(){let p=json!({"report":{"report_id":"id"},"images":[{"sequence":1,"sha256":"hash"}]});assert!(validate_receipt(&p,&json!({"report_id":"id","change_seq":1,"images":[]})).is_err());}
}
