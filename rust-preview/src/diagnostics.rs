use std::{path::{Path,PathBuf},io::Write,sync::{Mutex,OnceLock}};
use serde_json::{Value,json};
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
pub fn root()->R<PathBuf>{Ok(std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or("Thiếu LocalAppData")?.join("PickfaceDamage1291-RustPreview"))}
fn valid_uid(uid:&str)->bool{!uid.is_empty()&&uid.len()<150&&uid.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
pub fn log_dir(uid:&str)->R<PathBuf>{if !valid_uid(uid){return Err("UID sai".into())}let p=root()?.join("logs").join(uid);std::fs::create_dir_all(&p).map_err(err)?;Ok(p)}
fn log_name()->String{format!("rust_{}_{}.log",env!("CARGO_PKG_VERSION"),chrono::Local::now().format("%Y%m%d_%H"))}
pub fn log(uid:&str,operation:&str,ok:bool,elapsed:u128){
 // Only caller-selected static operation names and timings; never serialize request or error details.
 if !operation.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')||operation.len()>64{return}
 if let Ok(dir)=log_dir(uid){if let Ok(mut f)=std::fs::OpenOptions::new().create(true).append(true).open(dir.join(log_name())){let _=writeln!(f,"{}",json!({"time":chrono::Utc::now().to_rfc3339(),"operation":operation,"ok":ok,"duration_ms":elapsed as u64}));}}
}
pub fn files(uid:&str,closed_only:bool)->R<Vec<PathBuf>>{
 let dir=log_dir(uid)?;let current=log_name();let mut out=vec![];
 for entry in std::fs::read_dir(dir).map_err(err)?{let e=entry.map_err(err)?;let p=e.path();let meta=std::fs::symlink_metadata(&p).map_err(err)?;
 if !meta.is_file()||meta.file_type().is_symlink()||p.extension().and_then(|x|x.to_str())!=Some("log"){continue}
 if closed_only&&p.file_name().and_then(|x|x.to_str())==Some(current.as_str()){continue}out.push(p);}
 out.sort();Ok(out)
}
pub fn log_stats(uid:&str)->R<(usize,u64)>{let files=files(uid,false)?;let size=files.iter().filter_map(|p|p.metadata().ok()).fold(0u64,|a,b|a.saturating_add(b.len()));Ok((files.len(),size))}
pub fn size(p:&Path)->u64{
 let Ok(meta)=std::fs::symlink_metadata(p)else{return 0};
 if meta.file_type().is_symlink(){return 0}if meta.is_file(){return meta.len()}if !meta.is_dir(){return 0}
 std::fs::read_dir(p).ok().into_iter().flatten().filter_map(Result::ok).fold(0u64,|sum,e|sum.saturating_add(size(&e.path())))
}
#[cfg(windows)]
pub fn ram()->Option<u64>{
 use std::ffi::c_void;
 #[repr(C)]struct Counters{cb:u32,page_fault_count:u32,peak_working_set_size:usize,working_set_size:usize,quota_peak_paged_pool_usage:usize,quota_paged_pool_usage:usize,quota_peak_non_paged_pool_usage:usize,quota_non_paged_pool_usage:usize,pagefile_usage:usize,peak_pagefile_usage:usize}
 #[link(name="kernel32")]extern "system"{fn GetCurrentProcess()->*mut c_void;}
 #[link(name="psapi")]extern "system"{fn GetProcessMemoryInfo(process:*mut c_void,counters:*mut Counters,size:u32)->i32;}
 unsafe{let mut c:Counters=std::mem::zeroed();c.cb=std::mem::size_of::<Counters>() as u32;if GetProcessMemoryInfo(GetCurrentProcess(),&mut c,c.cb)!=0{Some(c.working_set_size as u64)}else{None}}
}
#[cfg(not(windows))]pub fn ram()->Option<u64>{None}
pub fn human(n:u64)->String{if n>=1024*1024{format!("{:.2} MB",n as f64/1048576.)}else if n>=1024{format!("{:.2} KB",n as f64/1024.)}else{format!("{n} B")}}
pub fn resources()->R<Value>{let p=root()?;Ok(json!({"total":size(&p),"database":size(&p.join("outbox-v2.db"))+size(&p.join("read-cache-v2.db"))+size(&p.join("outbox-v2.db-wal"))+size(&p.join("read-cache-v2.db-wal")),"images":size(&p.join("originals"))+size(&p.join("drafts"))+size(&p.join("image-cache")),"logs":size(&p.join("logs")),"ram":ram()}))}
pub fn open_dir(p:&Path)->R<()>{std::fs::create_dir_all(p).map_err(err)?;std::process::Command::new("explorer.exe").arg(p).spawn().map_err(err)?;Ok(())}
pub fn open_url(url:&str)->R<()>{if !matches!(url,"https://drive.google.com/drive/folders/16jDCy5_Z1X5cKJyNPR1rn_ZqbExQSAeC"|"https://drive.google.com/drive/folders/1Z19VgAAmCN1u7z_xSSztx9IVuq3kFSlK"|"https://github.com/tamnv2/pickfacedamage1291/releases"){return Err("URL ngoài phạm vi".into())}std::process::Command::new("explorer.exe").arg(url).spawn().map_err(err)?;Ok(())}
static COUNTERS:OnceLock<Mutex<Value>>=OnceLock::new();
pub fn meter(key:&str,n:u64){
 if n==0{return}
 let lock=COUNTERS.get_or_init(||Mutex::new(json!({})));if let Ok(mut v)=lock.lock(){let old=v[key].as_u64().unwrap_or(0);v[key]=json!(old.saturating_add(n));}
}
pub fn usage()->Value{COUNTERS.get().and_then(|v|v.lock().ok().map(|v|v.clone())).unwrap_or_else(||json!({}))}
#[cfg(test)]mod tests{use super::*;#[test]fn only_static_metrics(){meter("test_counter",1);meter("test_counter",2);assert_eq!(usage()["test_counter"],3);assert!(!valid_uid("../outside"));}}
