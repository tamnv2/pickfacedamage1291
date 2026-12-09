use rusqlite::{Connection,params};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,path::PathBuf,time::Duration};
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
pub struct Cache{db:Connection}
pub struct Snapshot{pub products:BTreeMap<String,Value>,pub reports:BTreeMap<String,Value>,pub product_cursor:u64,pub report_cursor:u64,pub products_complete:bool,pub reports_complete:bool}
impl Cache{
 pub fn open()->R<Self>{Self::at(crate::storage::path("read-cache-v2.db")?)}
 pub(crate) fn at(path:PathBuf)->R<Self>{let db=Connection::open(path).map_err(err)?;db.busy_timeout(Duration::from_secs(5)).map_err(err)?;db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; CREATE TABLE IF NOT EXISTS cache(uid TEXT NOT NULL,kind INTEGER NOT NULL,id TEXT NOT NULL,body TEXT NOT NULL,PRIMARY KEY(uid,kind,id));CREATE TABLE IF NOT EXISTS cursor(uid TEXT NOT NULL,kind INTEGER NOT NULL,seq INTEGER NOT NULL,complete INTEGER NOT NULL,PRIMARY KEY(uid,kind));CREATE TABLE IF NOT EXISTS sync_scope(uid TEXT PRIMARY KEY,days INTEGER NOT NULL);CREATE TABLE IF NOT EXISTS report_coverage(uid TEXT PRIMARY KEY,all_through INTEGER NOT NULL);CREATE TABLE IF NOT EXISTS report_seen(uid TEXT NOT NULL,seq INTEGER NOT NULL,PRIMARY KEY(uid,seq));CREATE TABLE IF NOT EXISTS view_page(uid TEXT NOT NULL,kind TEXT NOT NULL,page INTEGER NOT NULL,body BLOB NOT NULL,PRIMARY KEY(uid,kind,page));").map_err(err)?;Ok(Self{db})}
 pub fn view_page(&self,uid:&str,kind:&str,page:u64)->R<Option<Value>>{
  use rusqlite::OptionalExtension;
  let body:Option<Vec<u8>>=self.db.query_row("SELECT body FROM view_page WHERE uid=?1 AND kind=?2 AND page=?3",params![uid,kind,page],|r|r.get(0)).optional().map_err(err)?;
  let Some(body)=body else{return Ok(None)};
  let plain=if kind=="audit"{crate::secure::crypt(&body,false)?}else{body};
  serde_json::from_slice(&plain).map(Some).map_err(err)
 }
 pub fn put_view_page(&self,uid:&str,kind:&str,page:u64,v:&Value)->R<()>{
  if page!=0&&page!=1{return Ok(())}
  let raw=serde_json::to_vec(v).map_err(err)?;
  if raw.len()>900_000{return Ok(())}
  let body=if kind=="audit"{crate::secure::crypt(&raw,true)?}else{raw};
  self.db.execute("INSERT INTO view_page(uid,kind,page,body) VALUES (?1,?2,?3,?4) ON CONFLICT(uid,kind,page) DO UPDATE SET body=excluded.body",params![uid,kind,page,body]).map_err(err)?;Ok(())
 }
 pub(crate) fn position(&self,uid:&str,kind:i32)->R<(u64,bool)>{let mut s=self.db.prepare("SELECT seq,complete FROM cursor WHERE uid=?1 AND kind=?2").map_err(err)?;let mut rows=s.query(params![uid,kind]).map_err(err)?;match rows.next().map_err(err)?{Some(r)=>Ok((r.get(0).map_err(err)?,r.get(1).map_err(err)?)),None=>Ok((0,false))}}
 fn load(&self,uid:&str,kind:i32)->R<BTreeMap<String,Value>>{let mut s=self.db.prepare("SELECT id,body FROM cache WHERE uid=?1 AND kind=?2").map_err(err)?;let mut rows=s.query(params![uid,kind]).map_err(err)?;let mut out=BTreeMap::new();while let Some(r)=rows.next().map_err(err)?{let id:String=r.get(0).map_err(err)?;let body:String=r.get(1).map_err(err)?;out.insert(id,serde_json::from_str(&body).map_err(err)?);}Ok(out)}
 pub fn product(&self,uid:&str,sku:&str)->R<Value>{let body:String=self.db.query_row("SELECT body FROM cache WHERE uid=?1 AND kind=0 AND id=?2",params![uid,sku],|r|r.get(0)).map_err(|_|"SKU chưa có trong danh mục local")?;serde_json::from_str(&body).map_err(err)}
 pub fn report_days(&self,uid:&str)->R<u32>{let days:u32=self.db.query_row("SELECT COALESCE((SELECT days FROM sync_scope WHERE uid=?1),0)",params![uid],|r|r.get(0)).map_err(err)?;if !matches!(days,0|30|60|90){return Err("Phạm vi đồng bộ không hợp lệ".into())}Ok(days)}
 pub fn set_report_days(&mut self,uid:&str,days:u32)->R<()>{if !matches!(days,0|30|60|90){return Err("Phạm vi đồng bộ không hợp lệ".into())}let old=self.report_days(uid)?;if old==days{return Ok(())}let (cursor,_)=self.position(uid,1)?;let t=self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;if old==0{t.execute("INSERT INTO report_coverage(uid,all_through) VALUES (?1,?2) ON CONFLICT(uid) DO UPDATE SET all_through=MAX(all_through,excluded.all_through)",params![uid,cursor]).map_err(err)?;}t.execute("INSERT INTO sync_scope(uid,days) VALUES (?1,?2) ON CONFLICT(uid) DO UPDATE SET days=excluded.days",params![uid,days]).map_err(err)?;if old!=0&&(days==0||days>old){t.execute("INSERT INTO cursor(uid,kind,seq,complete) VALUES (?1,1,0,0) ON CONFLICT(uid,kind) DO UPDATE SET seq=0,complete=0",params![uid]).map_err(err)?;}t.commit().map_err(err)}
 pub fn report_known(&self,uid:&str,after:u64)->R<Value>{let floor:u64=self.db.query_row("SELECT COALESCE((SELECT all_through FROM report_coverage WHERE uid=?1),0)",params![uid],|r|r.get(0)).map_err(err)?;let mut ranges:Vec<[u64;2]>=vec![];if floor>after{ranges.push([after+1,floor]);}let mut stmt=self.db.prepare("SELECT seq FROM report_seen WHERE uid=?1 AND seq>?2 ORDER BY seq LIMIT 50000").map_err(err)?;let mut rows=stmt.query(params![uid,after.max(floor)]).map_err(err)?;while let Some(r)=rows.next().map_err(err)?{let n:u64=r.get(0).map_err(err)?;if let Some(last)=ranges.last_mut(){if n==last[1].saturating_add(1){last[1]=n;continue;}}if ranges.len()>=2000{break}ranges.push([n,n]);}Ok(serde_json::json!(ranges))}
 fn scoped_reports(&self,uid:&str)->R<BTreeMap<String,Value>>{let days=self.report_days(uid)?;let mut rows=self.load(uid,1)?;rows.retain(|_,r|in_report_range(r,days));Ok(rows)}
 pub fn report_snapshot(&self,uid:&str)->R<(u64,bool,BTreeMap<String,Value>)>{let (cursor,complete)=self.position(uid,1)?;Ok((cursor,complete,self.scoped_reports(uid)?))}
 pub fn snapshot(&self,uid:&str,read:bool)->R<Snapshot>{let (pc,pp)=self.position(uid,0)?;let (rc,rp)=if read{self.position(uid,1)?}else{(0,false)};Ok(Snapshot{products:self.load(uid,0)?,reports:if read{self.scoped_reports(uid)?}else{BTreeMap::new()},product_cursor:pc,report_cursor:rc,products_complete:pp,reports_complete:rp})}
 // Replace only proven stale report cache entries, not pending outbox, images,
 // history, products or reports outside the current requested range.
 pub fn reconcile_reports(&mut self,uid:&str,expected_local:u64,days:u32,state:&Value,rows:&[Value])->R<()>{
  let cursor=state["cursor"].as_u64().ok_or("Cursor đối soát không hợp lệ")?;
  if state["schema"]!=1||state["days"].as_u64()!=Some(u64::from(days))||state["count"].as_u64()!=Some(rows.len() as u64){return Err("Metadata đối soát không hợp lệ".into())}
  let mut verified=BTreeMap::new();let mut seqs=Vec::new();
  for x in rows{let n=x["change_seq"].as_u64().filter(|n|*n<=cursor).ok_or("Sequence đối soát không hợp lệ")?;
   let mut r=x["report"].clone();let id=r["report_id"].as_str().filter(|s|!s.is_empty()).ok_or("Thiếu ID đối soát")?.to_owned();
   if x["deleted"]==true||r["sku"]=="__DELETED__"||!r.is_object()||!x["images"].is_array()||!in_report_range(&r,days){return Err("Phiếu đối soát ngoài phạm vi".into())}
   r["_images"]=x["images"].clone();if verified.insert(id,r).is_some(){return Err("Trùng ID đối soát".into())}if n>0{seqs.push(n);}
  }
  if state["digest"].as_str()!=Some(report_digest(&verified)?.as_str()){return Err("Hash ảnh chụp nguồn không khớp".into())}
  let t=self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
  let current:u64=t.query_row("SELECT COALESCE((SELECT seq FROM cursor WHERE uid=?1 AND kind=1),0)",params![uid],|r|r.get(0)).map_err(err)?;
  let current_days:u32=t.query_row("SELECT COALESCE((SELECT days FROM sync_scope WHERE uid=?1),0)",params![uid],|r|r.get(0)).map_err(err)?;
  if current!=expected_local||current_days!=days{return Err("Cache đã đổi từ phiên khác; đối soát lại".into())}
  let mut absent=vec![];
  {let mut q=t.prepare("SELECT id,body FROM cache WHERE uid=?1 AND kind=1").map_err(err)?;let mut old=q.query(params![uid]).map_err(err)?;while let Some(x)=old.next().map_err(err)?{let id:String=x.get(0).map_err(err)?;if verified.contains_key(&id){continue}let body:String=x.get(1).map_err(err)?;let r:Value=serde_json::from_str(&body).map_err(err)?;if in_report_range(&r,days){absent.push(id);}}}
  for id in absent{t.execute("DELETE FROM cache WHERE uid=?1 AND kind=1 AND id=?2",params![uid,id]).map_err(err)?;}
  for (id,r) in &verified{t.execute("INSERT INTO cache(uid,kind,id,body) VALUES (?1,1,?2,?3) ON CONFLICT(uid,kind,id) DO UPDATE SET body=excluded.body",params![uid,id,r.to_string()]).map_err(err)?;}
  t.execute("DELETE FROM report_seen WHERE uid=?1",params![uid]).map_err(err)?;
  t.execute("INSERT INTO report_coverage(uid,all_through) VALUES (?1,?2) ON CONFLICT(uid) DO UPDATE SET all_through=excluded.all_through",params![uid,if days==0{cursor}else{0}]).map_err(err)?;
  if days!=0{for n in seqs{t.execute("INSERT OR IGNORE INTO report_seen(uid,seq) VALUES (?1,?2)",params![uid,n]).map_err(err)?;}}
  t.execute("INSERT INTO cursor(uid,kind,seq,complete) VALUES (?1,1,?2,1) ON CONFLICT(uid,kind) DO UPDATE SET seq=excluded.seq,complete=1",params![uid,cursor]).map_err(err)?;
  t.commit().map_err(err)
 }
 pub fn apply(&mut self,uid:&str,products:bool,after:u64,cursor:u64,more:bool,rows:&[Value])->R<()>{
  self.apply_pages(uid,&[(products,after,cursor,more,rows)])
 }
 pub fn apply_pages(&mut self,uid:&str,pages:&[(bool,u64,u64,bool,&[Value])])->R<()>{
  let t=self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(err)?;
  for &(products,after,cursor,more,rows) in pages{Self::apply_one(&t,uid,products,after,cursor,more,rows)?;}
  t.commit().map_err(err)
 }
 fn apply_one(t:&rusqlite::Transaction<'_>,uid:&str,products:bool,after:u64,cursor:u64,more:bool,rows:&[Value])->R<()>{
  let kind=if products{0}else{1};
  let (stored,complete):(u64,bool)=t.query_row("SELECT COALESCE((SELECT seq FROM cursor WHERE uid=?1 AND kind=?2),0),COALESCE((SELECT complete FROM cursor WHERE uid=?1 AND kind=?2),0)",params![uid,kind],|r|Ok((r.get(0)?,r.get(1)?))).map_err(err)?;
  if stored!=after||cursor<after{return Err("Cache đã đổi từ phiên khác; đăng nhập lại để đọc cursor mới.".into());}
  if rows.is_empty()&&!more&&complete&&cursor==after{return Ok(())}
  let mut seq=after;
  for x in rows{
   let next=x["change_seq"].as_u64().ok_or("Thiếu change_seq")?;if next<=seq{return Err("change_seq không tăng".into());}seq=next;
   if !products&&x["skip_cache"]==true{continue}
   if !products{t.execute("INSERT OR IGNORE INTO report_seen(uid,seq) VALUES (?1,?2)",params![uid,next]).map_err(err)?;}
   let id=if products{x["sku"].as_str()}else{x["report"]["report_id"].as_str()}.filter(|x|!x.is_empty()).ok_or("Thiếu ID dữ liệu")?;
   if !products&&x["deleted"]==true{t.execute("DELETE FROM cache WHERE uid=?1 AND kind=?2 AND id=?3",params![uid,kind,id]).map_err(err)?;}else{
    let body=if products{x.clone()}else{let mut r=x["report"].clone();if !r.is_object()||!x["images"].is_array(){return Err("Phiếu hoặc ảnh không hợp lệ".into())}r["_images"]=x["images"].clone();r};
    t.execute("INSERT INTO cache(uid,kind,id,body) VALUES (?1,?2,?3,?4) ON CONFLICT(uid,kind,id) DO UPDATE SET body=excluded.body",params![uid,kind,id,body.to_string()]).map_err(err)?;
   }
  }
  if seq!=cursor||more&&seq==after{return Err("Cursor trang không hợp lệ".into())}
  if !products{let days:u32=t.query_row("SELECT COALESCE((SELECT days FROM sync_scope WHERE uid=?1),0)",params![uid],|r|r.get(0)).map_err(err)?;if days==0{t.execute("INSERT INTO report_coverage(uid,all_through) VALUES (?1,?2) ON CONFLICT(uid) DO UPDATE SET all_through=MAX(all_through,excluded.all_through)",params![uid,cursor]).map_err(err)?;t.execute("DELETE FROM report_seen WHERE uid=?1 AND seq<=?2",params![uid,cursor]).map_err(err)?;}}
  t.execute("INSERT INTO cursor(uid,kind,seq,complete) VALUES (?1,?2,?3,?4) ON CONFLICT(uid,kind) DO UPDATE SET seq=excluded.seq,complete=excluded.complete",params![uid,kind,cursor,!more]).map_err(err)?;Ok(())
 }
}
#[cfg(test)]mod tests{use super::*;use serde_json::json;
 #[test]fn transactional_and_per_user(){let d=tempfile::tempdir().unwrap();let p=d.path().join("c.db");let mut c=Cache::at(p.clone()).unwrap();let row=json!({"change_seq":1,"report":{"report_id":"r"},"images":[]});c.apply("a",false,0,1,false,&[row.clone()]).unwrap();assert_eq!(c.snapshot("a",true).unwrap().reports.len(),1);assert!(c.snapshot("b",true).unwrap().reports.is_empty());assert!(c.snapshot("a",false).unwrap().reports.is_empty());assert!(c.apply("a",false,1,3,false,&[json!({"change_seq":2,"report":{"report_id":"s"},"images":[]}),json!({"change_seq":3})]).is_err());drop(c);let mut c=Cache::at(p).unwrap();assert_eq!(c.snapshot("a",true).unwrap().report_cursor,1);assert_eq!(c.snapshot("a",true).unwrap().reports.len(),1);c.apply("a",false,1,2,false,&[json!({"change_seq":2,"deleted":true,"report":{"report_id":"r"}})]).unwrap();assert!(c.snapshot("a",true).unwrap().reports.is_empty());}
 #[test]fn stale_cursor_rejected(){let d=tempfile::tempdir().unwrap();let mut c=Cache::at(d.path().join("c.db")).unwrap();c.apply("a",true,0,1,false,&[json!({"change_seq":1,"sku":"10000001"})]).unwrap();assert!(c.apply("a",true,0,0,false,&[]).is_err());}
}

#[cfg(test)]mod combined_tests{use super::*;use serde_json::json;#[test]fn both_pages_are_atomic(){let d=tempfile::tempdir().unwrap();let mut c=Cache::at(d.path().join("cache.db")).unwrap();let products=[json!({"change_seq":1,"sku":"10000001"})];let bad=[json!({"change_seq":2})];assert!(c.apply_pages("a",&[(true,0,1,false,&products),(false,0,2,false,&bad)]).is_err());assert!(c.snapshot("a",true).unwrap().products.is_empty());}}

pub fn in_report_range(r:&Value,days:u32)->bool{if days==0{return true}let tz=chrono::FixedOffset::east_opt(7*3600).unwrap();let now=chrono::Utc::now().with_timezone(&tz).date_naive();let cutoff=now-chrono::Duration::days(i64::from(days)-1);r["created_at"].as_str().and_then(|s|chrono::DateTime::parse_from_rfc3339(s).ok()).map_or(true,|d|d.with_timezone(&tz).date_naive()>=cutoff)}
#[cfg(test)]mod range_tests{use super::*;use serde_json::json;#[test]fn range_reset_keeps_rows_and_advances_skip(){let d=tempfile::tempdir().unwrap();let mut c=Cache::at(d.path().join("db")).unwrap();let old=json!({"change_seq":1,"report":{"report_id":"old","created_at":"2020-01-01T00:00:00Z"},"images":[]});c.apply("a",false,0,1,false,&[old]).unwrap();c.set_report_days("a",30).unwrap();assert_eq!(c.position("a",1).unwrap(),(1,true));c.apply("a",false,1,2,false,&[json!({"change_seq":2,"skip_cache":true})]).unwrap();assert!(c.report_snapshot("a").unwrap().2.is_empty());c.set_report_days("a",0).unwrap();assert_eq!(c.position("a",1).unwrap(),(0,false));assert_eq!(c.report_snapshot("a").unwrap().2.len(),1);assert_eq!(c.report_known("a",0).unwrap(),json!([[1,1]]));c.apply("a",false,0,2,false,&[json!({"change_seq":1,"skip_cache":true}),json!({"change_seq":2,"report":{"report_id":"new","created_at":"2020-01-02T00:00:00Z"},"images":[]})]).unwrap();assert_eq!(c.report_snapshot("a").unwrap().2.len(),2);assert_eq!(c.report_known("a",2).unwrap(),json!([]));}}

fn digest_text(v:&Value)->String{match v{Value::String(s)=>s.clone(),Value::Number(n)=>n.to_string(),Value::Bool(b)=>b.to_string(),_=>String::new()}}
pub fn report_digest(rows:&BTreeMap<String,Value>)->R<String>{
 const FIELDS:[&str;15]=["report_id","occurred_date","hour","minute","shift","sku","product_name","location","quantity","base_unit","created_at","created_by","version","updated_at","updated_by"];
 let mut ordered=rows.iter().collect::<Vec<_>>();ordered.sort_by(|(a,_),(b,_)|a.encode_utf16().cmp(b.encode_utf16()));
 let canonical=ordered.into_iter().map(|(_,r)|{
  let fields=FIELDS.iter().map(|k|digest_text(&r[*k])).collect::<Vec<_>>();
  let images=r["_images"].as_array().into_iter().flatten().map(|im|["sequence","url","file_id","sha256"].iter().map(|k|digest_text(&im[*k])).collect::<Vec<_>>()).collect::<Vec<_>>();
  json!([fields,images])
 }).collect::<Vec<_>>();
 Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(&canonical).map_err(err)?)))
}
#[cfg(test)]mod reconcile_tests{use super::*;
 #[test]fn reconcile_reset_only_report_cache_and_reject_stale_snapshot(){
  let d=tempfile::tempdir().unwrap();let mut c=Cache::at(d.path().join("db")).unwrap();
  let old=json!({"change_seq":10,"report":{"report_id":"old","sku":"10000001","quantity":1},"images":[]});
  c.apply("a",false,0,10,false,&[old]).unwrap();c.apply("b",false,0,1,false,&[json!({"change_seq":1,"report":{"report_id":"other"},"images":[]})]).unwrap();
  c.apply("a",true,0,1,false,&[json!({"change_seq":1,"sku":"10000001"})]).unwrap();
  let row=json!({"change_seq":2,"report":{"report_id":"new","sku":"10000001","quantity":3},"images":[]});
  let mut body=row["report"].clone();body["_images"]=json!([]);let expected=BTreeMap::from([("new".to_owned(),body)]);
  let mut state=json!({"schema":1,"days":0,"cursor":2,"count":1,"digest":report_digest(&expected).unwrap()});
  assert!(c.reconcile_reports("a",9,0,&state,&[row.clone()]).is_err());state["digest"]=json!("wrong");assert!(c.reconcile_reports("a",10,0,&state,&[row.clone()]).is_err());
  assert!(c.snapshot("a",true).unwrap().reports.contains_key("old"));state["digest"]=json!(report_digest(&expected).unwrap());
  c.reconcile_reports("a",10,0,&state,&[row]).unwrap();assert_eq!(c.position("a",1).unwrap(),(2,true));assert_eq!(c.snapshot("a",true).unwrap().reports,expected);assert_eq!(c.snapshot("a",true).unwrap().products.len(),1);assert!(c.snapshot("b",true).unwrap().reports.contains_key("other"));
 }
 #[test]fn canonical_cross_language(){let r=json!({"report_id":"a","sku":"10000001","quantity":3,"version":2,"product_name":"Hàng mẫu","_images":[{"sequence":1,"file_id":"x","sha256":"a".repeat(64),"url":"https://example.invalid/x"}]});
 let canonical=json!([[["a","","","","","10000001","Hàng mẫu","","3","","","","2","",""],[["1","https://example.invalid/x","x","a".repeat(64)]]]]);
 let expected=format!("{:x}",Sha256::digest(serde_json::to_vec(&canonical).unwrap()));assert_eq!(report_digest(&BTreeMap::from([("a".into(),r)])).unwrap(),expected);}
}
