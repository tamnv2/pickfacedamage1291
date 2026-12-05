use serde_json::Value;
use std::path::PathBuf;
type R<T>=Result<T,String>;
fn path()->R<PathBuf>{let root=crate::storage::root()?;std::fs::create_dir_all(&root).map_err(|e|e.to_string())?;Ok(root.join("session-v2.dpapi"))}
#[cfg(windows)]
pub(crate) fn crypt(input:&[u8],protect:bool)->R<Vec<u8>>{
 use std::{ffi::c_void,ptr::null_mut};
 #[repr(C)]struct Blob{len:u32,data:*mut u8}
 #[link(name="crypt32")]extern "system"{
  fn CryptProtectData(input:*mut Blob,description:*const u16,entropy:*mut Blob,reserved:*mut c_void,prompt:*mut c_void,flags:u32,output:*mut Blob)->i32;
  fn CryptUnprotectData(input:*mut Blob,description:*mut *mut u16,entropy:*mut Blob,reserved:*mut c_void,prompt:*mut c_void,flags:u32,output:*mut Blob)->i32;
 }
 #[link(name="kernel32")]extern "system"{fn LocalFree(p:*mut c_void)->*mut c_void;}
 if input.is_empty()||input.len()>1024*1024{return Err("Kích thước phiên không hợp lệ".into())}
 let mut copy=input.to_vec();let mut entropy=b"PickfaceDamage1291.Rust.Session.v2".to_vec();
 let mut i=Blob{len:copy.len() as u32,data:copy.as_mut_ptr()};let mut e=Blob{len:entropy.len() as u32,data:entropy.as_mut_ptr()};
 let mut out=Blob{len:0,data:null_mut()};
 let success=unsafe{if protect{CryptProtectData(&mut i,std::ptr::null(),&mut e,null_mut(),null_mut(),1,&mut out)}else{CryptUnprotectData(&mut i,null_mut(),&mut e,null_mut(),null_mut(),1,&mut out)}};
 copy.fill(0);entropy.fill(0);
 if success==0||out.data.is_null()||out.len>1024*1024{if !out.data.is_null(){unsafe{LocalFree(out.data.cast());}}return Err("Windows DPAPI không xác minh được phiên trên tài khoản Windows hiện tại.".into())}
 let result=unsafe{let slice=std::slice::from_raw_parts_mut(out.data,out.len as usize);let v=slice.to_vec();slice.fill(0);LocalFree(out.data.cast());v};Ok(result)
}
#[cfg(not(windows))]
pub(crate) fn crypt(_: &[u8],_:bool)->R<Vec<u8>>{Err("Chỉ lưu phiên bảo mật trên Windows".into())}
#[cfg(windows)]
pub(crate) fn replace(src:&std::path::Path,dst:&std::path::Path)->R<()>{
 use std::os::windows::ffi::OsStrExt;
 #[link(name="kernel32")]extern "system"{fn MoveFileExW(a:*const u16,b:*const u16,flags:u32)->i32;}
 let a:Vec<u16>=src.as_os_str().encode_wide().chain(Some(0)).collect();let b:Vec<u16>=dst.as_os_str().encode_wide().chain(Some(0)).collect();
 if unsafe{MoveFileExW(a.as_ptr(),b.as_ptr(),1|8)}==0{return Err("Không cập nhật được phiên DPAPI".into())}Ok(())
}
#[cfg(not(windows))]
pub(crate) fn replace(_: &std::path::Path,_:&std::path::Path)->R<()>{Err("Chỉ hỗ trợ Windows".into())}
pub fn save(v:&Value)->R<()>{use std::io::Write;
 let mut plain=serde_json::to_vec(v).map_err(|_|"Không tạo được phiên")?;
 let result=crypt(&plain,true);plain.fill(0);let enc=result?;
 let p=path()?;let tmp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));
 let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp).map_err(|e|e.to_string())?;
 f.write_all(&enc).map_err(|e|e.to_string())?;f.sync_all().map_err(|e|e.to_string())?;drop(f);
 let result=replace(&tmp,&p);if result.is_err(){let _=std::fs::remove_file(tmp);}result
}
pub fn load()->R<Value>{
 let p=path()?;if p.metadata().map_err(|_|"Không có phiên đã lưu")?.len()>1024*1024{return Err("Phiên quá lớn".into())}
 let enc=std::fs::read(p).map_err(|_|"Không đọc được phiên")?;let mut plain=crypt(&enc,false)?;
 let result=serde_json::from_slice(&plain).map_err(|_|"Phiên không hợp lệ".into());plain.fill(0);result
}
pub fn clear()->R<()>{match std::fs::remove_file(path()?){Ok(())=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),Err(_)=>Err("Không xóa được phiên đã lưu".into())}}
#[cfg(all(test,windows))]mod tests{use super::*;#[test]fn dpapi_roundtrip(){let p=b"synthetic-test-only";let e=crypt(p,true).unwrap();assert_ne!(p.as_slice(),e.as_slice());assert_eq!(crypt(&e,false).unwrap(),p);}}

pub fn preferences()->(bool,bool){
 let Ok(root)=crate::storage::root()else{return (false,false)};let path=root.join("login-prefs.json");
 let Ok(raw)=std::fs::read(path)else{return (false,false)};if raw.len()>4096{return (false,false)}
 let Ok(v)=serde_json::from_slice::<Value>(&raw)else{return (false,false)};(v["allow_offline"]==true,v["keep_signed_in"]==true)
}
pub fn save_preferences(allow_offline:bool,keep_signed_in:bool)->R<()>{
 use std::io::Write;
 let p=crate::storage::root()?.join("login-prefs.json");let temp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));
 let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&temp).map_err(|e|e.to_string())?;
 let bytes=serde_json::to_vec(&serde_json::json!({"allow_offline":allow_offline,"keep_signed_in":keep_signed_in})).map_err(|e|e.to_string())?;
 f.write_all(&bytes).map_err(|e|e.to_string())?;f.sync_all().map_err(|e|e.to_string())?;drop(f);replace(&temp,&p)?;
 Ok(())
}
