use rusqlite::{Connection,OpenFlags};
use std::{path::{Path,PathBuf},time::Duration};
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
#[derive(Debug,Default,PartialEq,Eq)]
pub struct LegacyState{pub exists:bool,pub pending:u64,pub deleted_pending:u64,pub audit:u64,pub catalog_dirty:bool}
impl LegacyState{
 pub fn safe(&self)->bool{self.pending==0&&self.deleted_pending==0&&self.audit==0&&!self.catalog_dirty}
 pub fn text(&self)->String{
  if !self.exists{return "Không phát hiện CSDL phiên bản cũ.".into()}
  if self.safe(){return "CSDL cũ không có trạng thái chờ đồng bộ theo kiểm tra local. Dữ liệu gốc được giữ nguyên.".into()}
  format!("Cần đồng bộ ở v1.4.33 trước khi thay phiên bản: {} phiếu chờ/lỗi/xung đột, {} yêu cầu xóa chưa chốt, {} audit chờ, danh mục {}.",self.pending,self.deleted_pending,self.audit,if self.catalog_dirty{"chờ gửi"}else{"đã chốt"})
 }
}
fn root(base:&Path)->R<PathBuf>{
 let locator=base.join("PickfaceDamage1291.storage.json");
 match std::fs::read_to_string(locator){
  Ok(raw)=>{let j:serde_json::Value=serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(err)?;
   let s=j["Root"].as_str().or_else(||j["root"].as_str()).ok_or("Thiếu Root trong cấu hình cũ")?;
   let p=PathBuf::from(s);if !p.is_absolute()||!p.is_dir(){return Err("Không tìm thấy nơi lưu trữ tùy chỉnh của phiên bản cũ; không thể xác nhận an toàn chuyển phiên bản.".into())}Ok(p)},
  Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(base.join("PickfaceDamage1291")),
  Err(e)=>Err(err(e))
 }
}
pub fn inspect()->R<LegacyState>{let base=std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or("Thiếu LocalAppData")?;inspect_at(&root(&base)?.join("data").join("pickface.db"))}
fn inspect_at(path:&Path)->R<LegacyState>{
 match path.try_exists(){Ok(false)=>return Ok(LegacyState::default()),Ok(true)=>{},Err(e)=>return Err(err(e))}
 let c=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(err)?;
 c.busy_timeout(Duration::from_secs(3)).map_err(err)?;
 c.execute_batch("PRAGMA query_only=ON;BEGIN;").map_err(err)?;
 let has=|name:&str|c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",[name],|r|r.get::<_,bool>(0)).map_err(err);
 let count=|sql:&str|c.query_row(sql,[],|r|r.get::<_,u64>(0)).map_err(err);
 if !has("damage_reports")?||!has("deleted_reports")?{return Err("Cấu trúc SQLite phiên bản cũ không đúng; dừng xác nhận nâng cấp.".into())}
 let x=LegacyState{exists:true,pending:count("SELECT COUNT(*) FROM damage_reports WHERE UPPER(COALESCE(sync_status,''))!='SYNCED'")?,deleted_pending:count("SELECT COUNT(*) FROM deleted_reports WHERE COALESCE(remote_tombstoned,0)=0")?,audit:if has("audit_outbox")?{count("SELECT COUNT(*) FROM audit_outbox")?}else{0},catalog_dirty:if has("sync_state")?{count("SELECT COUNT(*) FROM sync_state WHERE key='products_dirty' AND value!='0'")?>0}else{false}};
 c.execute_batch("COMMIT").map_err(err)?;Ok(x)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn old_database_read_only(){let dir=tempfile::tempdir().unwrap();let p=dir.path().join("pickface.db");let c=Connection::open(&p).unwrap();c.execute_batch("CREATE TABLE damage_reports(sync_status TEXT);INSERT INTO damage_reports VALUES ('SYNCED'),('CONFLICT');CREATE TABLE deleted_reports(remote_tombstoned INTEGER);INSERT INTO deleted_reports VALUES(0);CREATE TABLE audit_outbox(event_id TEXT);INSERT INTO audit_outbox VALUES('x');CREATE TABLE sync_state(key TEXT,value TEXT);INSERT INTO sync_state VALUES('products_dirty','1');").unwrap();drop(c);let before=std::fs::read(&p).unwrap();let v=inspect_at(&p).unwrap();assert_eq!((v.pending,v.deleted_pending,v.audit,v.catalog_dirty),(1,1,1,true));assert!(!v.safe());assert_eq!(before,std::fs::read(&p).unwrap());}
 #[test]fn missing_custom_root_fails_closed(){let d=tempfile::tempdir().unwrap();std::fs::write(d.path().join("PickfaceDamage1291.storage.json"),r#"{"Root":"Z:\\not-existing-test-path"}"#).unwrap();assert!(root(d.path()).is_err());}
}
