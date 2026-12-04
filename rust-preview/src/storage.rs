use std::{path::{Path,PathBuf},fs::{File,OpenOptions},io::{Read,Write},sync::OnceLock};
use sha2::{Digest,Sha256};
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
static ROOT:OnceLock<R<PathBuf>>=OnceLock::new();
fn base()->R<PathBuf>{std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or("Thiếu LocalAppData".into())}
fn locator()->R<PathBuf>{Ok(base()?.join("PickfaceDamage1291-RustPreview.storage.json"))}
fn load()->R<PathBuf>{
 let file=locator()?;
 let p=match std::fs::read_to_string(file){
  Ok(s)=>{let v:serde_json::Value=serde_json::from_str(&s).map_err(err)?;let p=PathBuf::from(v["root"].as_str().ok_or("Cấu hình nơi lưu trữ không hợp lệ")?);if !p.is_absolute()||!p.is_dir(){return Err("Không tìm thấy nơi lưu trữ đã cấu hình; không tự tạo CSDL mới.".into())}p},
  Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{let p=base()?.join("PickfaceDamage1291-RustPreview");std::fs::create_dir_all(&p).map_err(err)?;p},
  Err(e)=>return Err(err(e))
 };
 p.canonicalize().map_err(err)
}
pub fn root()->R<PathBuf>{ROOT.get_or_init(load).clone()}
pub fn instance_lock()->R<File>{use fs2::FileExt;let p=base()?.join("PickfaceDamage1291-RustPreview.lock");let f=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(p).map_err(err)?;FileExt::try_lock_exclusive(&f).map_err(|_|"Ứng dụng Rust đang chạy trong tài khoản Windows này. Vui lòng đóng phiên trước.")?;Ok(f)}
fn safe(meta:&std::fs::Metadata)->bool{
 if meta.file_type().is_symlink(){return false}
 #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if meta.file_attributes()&0x400!=0{return false}}
 meta.is_file()||meta.is_dir()
}
fn hash(p:&Path)->R<Vec<u8>>{let mut f=File::open(p).map_err(err)?;let mut h=Sha256::new();let mut buf=[0u8;65536];loop{let n=f.read(&mut buf).map_err(err)?;if n==0{break}h.update(&buf[..n]);}Ok(h.finalize().to_vec())}
fn copy_dir(src:&Path,dst:&Path)->R<()>{
 let meta=std::fs::symlink_metadata(src).map_err(err)?;if !safe(&meta)||!meta.is_dir(){return Err("Không sao chép thư mục liên kết/reparse".into())}
 for entry in std::fs::read_dir(src).map_err(err)?{let entry=entry.map_err(err)?;let p=entry.path();let m=std::fs::symlink_metadata(&p).map_err(err)?;if !safe(&m){return Err("Dữ liệu chứa liên kết/reparse; dừng để bảo toàn phạm vi.".into())}
  let target=dst.join(entry.file_name());
  if m.is_dir(){std::fs::create_dir(&target).map_err(err)?;copy_dir(&p,&target)?;}
  else{let before=hash(&p)?;let mut from=File::open(&p).map_err(err)?;let mut to=OpenOptions::new().write(true).create_new(true).open(&target).map_err(err)?;std::io::copy(&mut from,&mut to).map_err(err)?;to.sync_all().map_err(err)?;drop(to);if hash(&target)?!=before||hash(&p)?!=before{return Err("Dữ liệu thay đổi trong lúc sao chép; giữ nguyên nơi cũ.".into())}}
 }
 Ok(())
}
pub fn relocate(parent:&Path)->R<PathBuf>{
 let src=root()?;let parent=parent.canonicalize().map_err(err)?;
 let requested=parent.join("PickfaceDamage1291-Rust");if requested.exists(){return Err("Thư mục đích đã tồn tại. Chọn thư mục cha khác; không ghi đè.".into())}
 if parent.starts_with(&src)||src.starts_with(&requested){return Err("Không chọn thư mục nằm trong hoặc bao ngoài dữ liệu hiện tại.".into())}
 std::fs::create_dir(&requested).map_err(err)?;
 copy_dir(&src,&requested)?;
 for name in ["outbox-v2.db","read-cache-v2.db"]{let p=requested.join(name);if p.exists(){let c=rusqlite::Connection::open_with_flags(p,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(err)?;let result:String=c.query_row("PRAGMA integrity_check",[],|r|r.get(0)).map_err(err)?;if result!="ok"{return Err("Kiểm tra SQLite tại nơi mới không đạt; nơi cũ còn nguyên.".into())}}}
 let locator=locator()?;let tmp=locator.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));
 let mut f=OpenOptions::new().create_new(true).write(true).open(&tmp).map_err(err)?;
 let raw=serde_json::to_vec(&serde_json::json!({"root":requested})).map_err(err)?;f.write_all(&raw).map_err(err)?;f.sync_all().map_err(err)?;drop(f);
 crate::secure::replace(&tmp,&locator)?;
 Ok(requested)
}
#[cfg(test)]mod tests{use super::*;#[test]fn copy_preserves_original(){let a=tempfile::tempdir().unwrap();let b=tempfile::tempdir().unwrap();std::fs::write(a.path().join("a"),b"synthetic").unwrap();copy_dir(a.path(),b.path()).unwrap();assert_eq!(std::fs::read(a.path().join("a")).unwrap(),std::fs::read(b.path().join("a")).unwrap());assert!(copy_dir(a.path(),b.path()).is_err());}}
