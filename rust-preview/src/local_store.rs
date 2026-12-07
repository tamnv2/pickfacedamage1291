//! Derived, device-scoped local archive. No pending reports or originals live here.
use rusqlite::{Connection,params,OptionalExtension};
use serde_json::{Value,json};
use std::{path::PathBuf,time::Duration,io::Read};
use base64::Engine;
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
fn encode(v:&Value)->R<Vec<u8>>{crate::secure::crypt(&serde_json::to_vec(v).map_err(err)?,true)}
fn decode(b:&[u8])->R<Value>{serde_json::from_slice(&crate::secure::crypt(b,false)?).map_err(err)}
fn strval<'a>(v:&'a Value,k:&str)->&'a str{v[k].as_str().unwrap_or("")}
pub struct Archive{db:Connection}
impl Archive{
 pub fn open()->R<Self>{Self::at(crate::storage::path("local-archive-v218.db")?)}
 fn at(path:PathBuf)->R<Self>{
  let db=Connection::open(path).map_err(err)?;db.busy_timeout(Duration::from_secs(5)).map_err(err)?;
  db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
   CREATE TABLE IF NOT EXISTS audit_meta(uid TEXT PRIMARY KEY,generation TEXT NOT NULL,seq INTEGER NOT NULL,tail TEXT NOT NULL,total INTEGER NOT NULL,complete INTEGER NOT NULL);
   CREATE TABLE IF NOT EXISTS audit_chunk(uid TEXT NOT NULL,first_row INTEGER NOT NULL,last_row INTEGER NOT NULL,body BLOB NOT NULL,PRIMARY KEY(uid,first_row));
   CREATE TABLE IF NOT EXISTS trash_snapshot(uid TEXT PRIMARY KEY,body BLOB NOT NULL);
   CREATE TABLE IF NOT EXISTS usage_snapshot(uid TEXT PRIMARY KEY,body BLOB NOT NULL);
   CREATE TABLE IF NOT EXISTS log_meta(uid TEXT PRIMARY KEY,since INTEGER NOT NULL,cursor TEXT,complete INTEGER NOT NULL);
   CREATE TABLE IF NOT EXISTS log_chunk(chunk INTEGER PRIMARY KEY,uid TEXT NOT NULL,body BLOB NOT NULL);
   CREATE TABLE IF NOT EXISTS log_index(uid TEXT NOT NULL,id TEXT NOT NULL,modified INTEGER NOT NULL,size INTEGER NOT NULL,chunk INTEGER NOT NULL,pos INTEGER NOT NULL,PRIMARY KEY(uid,id));
   CREATE INDEX IF NOT EXISTS log_order ON log_index(uid,modified DESC,id);
   CREATE INDEX IF NOT EXISTS log_chunk_ref ON log_index(uid,chunk);").map_err(err)?;
  Ok(Self{db})
 }
 pub fn audit_cursor(&self,uid:&str)->R<Value>{
  self.db.query_row("SELECT generation,seq,tail,total,complete FROM audit_meta WHERE uid=?1",[uid],|r|Ok(json!({"generation":r.get::<_,String>(0)?,"after_row":r.get::<_,u64>(1)?,"tail":r.get::<_,String>(2)?,"total":r.get::<_,u64>(3)?,"complete":r.get::<_,bool>(4)?}))).optional().map_err(err).map(|x|x.unwrap_or(json!({"after_row":1,"generation":null,"tail":"","total":0,"complete":false})))
 }
 pub fn apply_audit(&mut self,uid:&str,prior:&Value,v:&Value)->R<bool>{
  let generation=v["generation"].as_str().filter(|x|!x.is_empty()).ok_or("Thiếu thế hệ lịch sử")?;
  let after=v["after_row"].as_u64().ok_or("Thiếu cursor lịch sử")?;
  let next=v["next_row"].as_u64().ok_or("Thiếu cursor lịch sử mới")?;
  let total=v["total_rows"].as_u64().ok_or("Thiếu tổng lịch sử")?;
  let tail=v["tail"].as_str().ok_or("Thiếu ID cuối lịch sử")?;
  let entries=v["entries"].as_array().ok_or("Thiếu lịch sử")?;
  let reset=v["reset"]==true;let complete=v["has_more"]!=true;
  if after<1||next<after||next-after!=entries.len() as u64||next>total+1||complete!=(next==total+1)||(!complete&&entries.is_empty())||entries.len()>200||entries.iter().any(|x|strval(x,"event_id").is_empty())||entries.last().is_some_and(|x|strval(x,"event_id")!=tail){return Err("Trang lịch sử không hợp lệ".into())}
  if reset{if after!=1{return Err("Reset lịch sử không hợp lệ".into())}}else if prior["generation"]!=generation||prior["after_row"]!=after||entries.is_empty()&&prior["tail"]!=tail{return Err("Cursor lịch sử không khớp".into())}
  if self.audit_cursor(uid)?!=*prior{return Err("Lịch sử local đã thay đổi".into())}
  if !reset&&entries.is_empty()&&prior["complete"]==complete&&prior["total"]==total{return Ok(false)}
  let body=if entries.is_empty(){None}else{Some(encode(&v["entries"])?)};
  let t=self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
  if reset{t.execute("DELETE FROM audit_chunk WHERE uid=?1",[uid]).map_err(err)?;}
  if let Some(body)=body{t.execute("INSERT INTO audit_chunk(uid,first_row,last_row,body) VALUES(?1,?2,?3,?4)",params![uid,after+1,next,body]).map_err(err)?;}
  t.execute("INSERT INTO audit_meta VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(uid) DO UPDATE SET generation=excluded.generation,seq=excluded.seq,tail=excluded.tail,total=excluded.total,complete=excluded.complete",params![uid,generation,next,tail,total,complete]).map_err(err)?;
  t.commit().map_err(err)?;Ok(true)
 }
 pub fn audit_query(&self,uid:&str,p:&Value)->R<Value>{
  let meta=self.audit_cursor(uid)?;let search=strval(p,"search").trim().to_lowercase();let kind=strval(p,"kind");let from=strval(p,"from");let to=strval(p,"to");let offset=p["offset"].as_u64().unwrap_or(0).min(10000000);
  let filter=!search.is_empty()||!kind.is_empty()||!from.is_empty()||!to.is_empty();
  let mut found=0u64;let mut result=Vec::new();
  let mut st=self.db.prepare("SELECT first_row,last_row,body FROM audit_chunk WHERE uid=?1 ORDER BY first_row DESC").map_err(err)?;
  let mut rows=st.query([uid]).map_err(err)?;
  while let Some(row)=rows.next().map_err(err)?{
   let first:u64=row.get(0).map_err(err)?;let last:u64=row.get(1).map_err(err)?;
   if !filter&&found+last-first+1<=offset{found+=last-first+1;continue}
   if !filter&&result.len()>=100{break}
   let b:Vec<u8>=row.get(2).map_err(err)?;let data=decode(&b)?;
   for v in data.as_array().ok_or("Chunk lịch sử không hợp lệ")?.iter().rev(){
    if !kind.is_empty()&&strval(v,"action")!=kind{continue}
    if !from.is_empty()||!to.is_empty(){let time=strval(v,"client_time");let day=chrono::DateTime::parse_from_rfc3339(time).ok().map(|t|t.with_timezone(&chrono::FixedOffset::east_opt(7*3600).unwrap()).format("%Y-%m-%d").to_string()).unwrap_or_else(||time.chars().take(10).collect());if (!from.is_empty()&&day.as_str()<from)||(!to.is_empty()&&day.as_str()>to){continue}}
    if !search.is_empty()&&!v.to_string().to_lowercase().contains(&search){continue}
    if found>=offset&&result.len()<100{result.push(v.clone())}found+=1;
   }
  }
  if !filter{found=meta["after_row"].as_u64().unwrap_or(1).saturating_sub(1)}
  Ok(json!({"rows":result,"total":found,"offset":offset,"complete":meta["complete"],"synced":meta["after_row"].as_u64().unwrap_or(1).saturating_sub(1),"source_total":meta["total"]}))
 }
 pub fn trash(&self,uid:&str)->R<Option<Value>>{
  let body:Option<Vec<u8>>=self.db.query_row("SELECT body FROM trash_snapshot WHERE uid=?1",[uid],|r|r.get(0)).optional().map_err(err)?;
  body.map(|b|serde_json::from_slice(&b).map_err(err)).transpose()
 }
 pub fn apply_trash(&self,uid:&str,v:&Value)->R<bool>{
  if v["not_modified"]==true{return Ok(false)}
  let rows=v["rows"].as_array().ok_or("Thiếu thùng rác")?;if v["has_more"]==true||rows.len()>10000{return Err("Thùng rác chưa đầy đủ".into())}
  if self.trash(uid)?.as_ref()==Some(v){return Ok(false)}
  let raw=serde_json::to_vec(v).map_err(err)?;
  self.db.execute("INSERT INTO trash_snapshot VALUES(?1,?2) ON CONFLICT(uid) DO UPDATE SET body=excluded.body",params![uid,raw]).map_err(err)?;Ok(true)
 }
 pub fn usage(&self,uid:&str)->R<Option<Value>>{
  let b:Option<Vec<u8>>=self.db.query_row("SELECT body FROM usage_snapshot WHERE uid=?1",[uid],|r|r.get(0)).optional().map_err(err)?;
  b.map(|b|decode(&b)).transpose()
 }
 pub fn apply_usage(&self,uid:&str,v:&Value)->R<()>{
  if v["not_modified"]==true{return Ok(())}
  if v["version"].as_str().is_none()||v["entries"].as_array().is_none(){return Err("Snapshot usage không hợp lệ".into())}
  let b=encode(v)?;self.db.execute("INSERT INTO usage_snapshot VALUES(?1,?2) ON CONFLICT(uid) DO UPDATE SET body=excluded.body",params![uid,b]).map_err(err)?;Ok(())
 }
 pub fn usage_aggregate(&self,uid:&str)->R<Value>{
  let mut latest=std::collections::BTreeMap::<String,Value>::new();
  let mut add=|v:&Value|{if v["action"]=="USAGE_SNAPSHOT_V146"&&v["details"]["schema"]==1{let id=strval(v,"device_id");if !id.is_empty()&&latest.get(id).is_none_or(|old|old["server_time"].as_i64()<v["server_time"].as_i64()){latest.insert(id.into(),v.clone());}}};
  let mut st=self.db.prepare("SELECT body FROM audit_chunk WHERE uid=?1 ORDER BY first_row DESC").map_err(err)?;let mut rows=st.query([uid]).map_err(err)?;
  while let Some(r)=rows.next().map_err(err)?{let b:Vec<u8>=r.get(0).map_err(err)?;let data=decode(&b)?;for e in data.as_array().ok_or("Lịch sử không hợp lệ")?{add(e);}}
  let usage=self.usage(uid)?;if let Some(v)=&usage{for e in v["entries"].as_array().ok_or("Usage không hợp lệ")?{add(e);}}
  let partial=self.audit_cursor(uid)?["complete"]!=true||usage.is_none();
  Ok(crate::diagnostics::aggregate(&latest.into_values().collect::<Vec<_>>(),partial))
 }
 pub fn log_versions(&self,uid:&str)->R<std::collections::BTreeMap<String,u64>>{
  let mut st=self.db.prepare("SELECT id,modified FROM log_index WHERE uid=?1").map_err(err)?;
  let mut rows=st.query([uid]).map_err(err)?;let mut out=std::collections::BTreeMap::new();
  while let Some(r)=rows.next().map_err(err)?{out.insert(r.get(0).map_err(err)?,r.get(1).map_err(err)?);}Ok(out)
 }
 pub fn log_cursor(&self,uid:&str)->R<Value>{
  self.db.query_row("SELECT since,cursor,complete FROM log_meta WHERE uid=?1",[uid],|r|Ok(json!({"since":r.get::<_,u64>(0)?,"cursor":r.get::<_,Option<String>>(1)?,"complete":r.get::<_,bool>(2)?}))).optional().map_err(err).map(|v|v.unwrap_or(json!({"since":0,"cursor":null,"complete":false})))
 }
 pub fn apply_logs(&mut self,uid:&str,prior:&Value,v:&Value)->R<bool>{
  if self.log_cursor(uid)?!=*prior{return Err("Cursor nhật ký đã thay đổi".into())}
  let since=prior["since"].as_u64().unwrap_or(0);
  if v["restart"]==true{self.db.execute("INSERT INTO log_meta VALUES(?1,?2,NULL,0) ON CONFLICT(uid) DO UPDATE SET cursor=NULL,complete=0",params![uid,since]).map_err(err)?;return Ok(true)}
  let watermark=v["watermark"].as_u64().filter(|x|*x>=since).ok_or("Mốc nhật ký không hợp lệ")?;
  let more=v["has_more"]==true;
  let cursor=v["cursor"].as_str();if more!=cursor.is_some(){return Err("Cursor nhật ký không hợp lệ".into())}
  let entries=v["entries"].as_array().filter(|a|a.len()<=40).ok_or("Trang nhật ký không hợp lệ")?;
  let mut changed=Vec::new();
  for e in entries{
   let id=strval(e,"id");let modified=e["modified"].as_u64().ok_or("Thiếu thời gian nhật ký")?;
   if id.is_empty()||id.len()>200||!id.bytes().all(|x|x.is_ascii_alphanumeric()||x==b'-'||x==b'_')||strval(e,"encoding")!="gzip"||e["size"].as_u64().is_none_or(|n|n>8*1024*1024)||e["body"].as_str().is_none_or(|s|s.len()>12*1024*1024){return Err("File nhật ký không hợp lệ".into())}
   let old:Option<u64>=self.db.query_row("SELECT modified FROM log_index WHERE uid=?1 AND id=?2",params![uid,id],|r|r.get(0)).optional().map_err(err)?;
   if old.is_none_or(|n|n<modified){changed.push(e.clone())}
  }
  let t=self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
  if !changed.is_empty(){
   let body=encode(&json!(changed))?;t.execute("INSERT INTO log_chunk(uid,body) VALUES(?1,?2)",params![uid,body]).map_err(err)?;let chunk=t.last_insert_rowid();
   for(i,e)in changed.iter().enumerate(){t.execute("INSERT INTO log_index VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(uid,id) DO UPDATE SET modified=excluded.modified,size=excluded.size,chunk=excluded.chunk,pos=excluded.pos WHERE excluded.modified>log_index.modified",params![uid,strval(e,"id"),e["modified"].as_u64().unwrap(),e["size"].as_u64().unwrap(),chunk,i as u64]).map_err(err)?;}
   t.execute("DELETE FROM log_chunk WHERE uid=?1 AND NOT EXISTS(SELECT 1 FROM log_index i WHERE i.uid=?1 AND i.chunk=log_chunk.chunk)",[uid]).map_err(err)?;
  }
  t.execute("INSERT INTO log_meta VALUES(?1,?2,?3,?4) ON CONFLICT(uid) DO UPDATE SET since=excluded.since,cursor=excluded.cursor,complete=excluded.complete",params![uid,if more{since}else{watermark},cursor,!more]).map_err(err)?;
  t.commit().map_err(err)?;Ok(!changed.is_empty()||prior["complete"]!=!more)
 }
 pub fn log_catalog(&self,uid:&str)->R<Value>{
  // Avoid repeatedly decrypting the same encrypted chunk by reading each chunk once.
  let mut st=self.db.prepare("SELECT i.chunk,i.pos FROM log_index i WHERE uid=?1 ORDER BY i.chunk,i.pos").map_err(err)?;let mut rows=st.query([uid]).map_err(err)?;
  let mut last=-1i64;let mut data=Value::Null;let mut out=Vec::new();
  while let Some(r)=rows.next().map_err(err)?{let chunk:i64=r.get(0).map_err(err)?;let pos:usize=r.get(1).map_err(err)?;if chunk!=last{let b:Vec<u8>=self.db.query_row("SELECT body FROM log_chunk WHERE uid=?1 AND chunk=?2",params![uid,chunk],|r|r.get(0)).map_err(err)?;data=decode(&b)?;last=chunk;}
   let v=data.get(pos).ok_or("Index nhật ký không hợp lệ")?;out.push(json!({"id":v["id"],"name":v["name"],"modified":v["modified"],"size":v["size"]}));
  }
  out.sort_by(|a,b|b["modified"].as_u64().cmp(&a["modified"].as_u64()).then_with(||strval(a,"id").cmp(strval(b,"id"))));
  Ok(json!({"files":out,"complete":self.log_cursor(uid)?["complete"]}))
 }
 pub fn log_read(&self,uid:&str,id:&str,offset:u64)->R<Value>{
  let (b,pos):(Vec<u8>,usize)=self.db.query_row("SELECT c.body,i.pos FROM log_index i JOIN log_chunk c ON c.chunk=i.chunk AND c.uid=i.uid WHERE i.uid=?1 AND i.id=?2",params![uid,id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
  let data=decode(&b)?;let v=data.get(pos).ok_or("Thiếu nhật ký local")?;let compressed=base64::engine::general_purpose::STANDARD.decode(strval(v,"body")).map_err(err)?;
  let mut raw=Vec::new();flate2::read::GzDecoder::new(compressed.as_slice()).take(8*1024*1024+1).read_to_end(&mut raw).map_err(err)?;
  if raw.len()>8*1024*1024{return Err("Nhật ký vượt giới hạn".into())}
  let text=String::from_utf8_lossy(&raw);let start=(offset as usize).min(text.len());let mut start=start;while !text.is_char_boundary(start){start-=1;}let mut end=(start+200000).min(text.len());while !text.is_char_boundary(end){end-=1;}
  Ok(json!({"id":id,"name":v["name"],"text":&text[start..end],"next":if end<text.len(){Some(end)}else{None},"offset":start}))
 }
}
#[cfg(all(test,windows))]mod tests{
 use super::*;
 #[test]fn history_full_delta_reset_and_local_query(){let d=tempfile::tempdir().unwrap();let mut a=Archive::at(d.path().join("a.db")).unwrap();let p=a.audit_cursor("u").unwrap();let rows=(1..=200).map(|n|json!({"event_id":format!("e{n}"),"action":"TEST","client_time":"2026-12-06T00:00:00Z","details":{"sku":n}})).collect::<Vec<_>>();
  assert!(a.apply_audit("u",&p,&json!({"generation":"g","reset":true,"after_row":1,"next_row":201,"tail":"e200","entries":rows,"has_more":true,"total_rows":201})).unwrap());let p=a.audit_cursor("u").unwrap();
  assert!(a.apply_audit("u",&p,&json!({"generation":"g","reset":false,"after_row":201,"next_row":202,"tail":"e201","entries":[{"event_id":"e201","action":"NEW","details":"new"}],"has_more":false,"total_rows":201})).unwrap());
  let q=a.audit_query("u",&json!({"offset":100})).unwrap();assert_eq!(q["total"],201);assert_eq!(q["rows"].as_array().unwrap().len(),100);assert_eq!(a.audit_query("u",&json!({"kind":"NEW"})).unwrap()["total"],1);assert_eq!(a.audit_query("other",&json!({})).unwrap()["total"],0);
  let p=a.audit_cursor("u").unwrap();assert!(a.apply_audit("u",&p,&json!({"generation":"g2","reset":true,"after_row":1,"next_row":1,"tail":"","entries":[],"has_more":false,"total_rows":0})).unwrap());assert_eq!(a.audit_query("u",&json!({})).unwrap()["total"],0);
 }
 #[test]fn compressed_archive_dedup_and_read(){use std::io::Write;let d=tempfile::tempdir().unwrap();let mut a=Archive::at(d.path().join("a.db")).unwrap();let mut z=flate2::write::GzEncoder::new(Vec::new(),flate2::Compression::default());z.write_all(b"hello").unwrap();let b=base64::engine::general_purpose::STANDARD.encode(z.finish().unwrap());let p=a.log_cursor("u").unwrap();let v=json!({"entries":[{"id":"file1","name":"test.log","modified":10,"size":5,"encoding":"gzip","body":b}],"has_more":false,"watermark":20,"cursor":null});assert!(a.apply_logs("u",&p,&v).unwrap());let p=a.log_cursor("u").unwrap();assert!(!a.apply_logs("u",&p,&v).unwrap());assert_eq!(a.log_catalog("u").unwrap()["files"].as_array().unwrap().len(),1);assert_eq!(a.log_read("u","file1",0).unwrap()["text"],"hello");assert!(a.log_read("other","file1",0).is_err());}
}
