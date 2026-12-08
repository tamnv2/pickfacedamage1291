use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{io::{Cursor,Read,Write},path::{Path,PathBuf},time::Duration};
type R<T>=Result<T,String>;
const REPO:&str="tamnv2/pickfacedamage1291";
const MAX:u64=300*1024*1024;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
#[derive(Clone,Debug)]
pub struct Release{pub tag:String,pub notes:String,pub url:String,pub digest:String,pub size:u64}
fn version(s:&str)->Option<(u64,u64,u64)>{
 let p:Vec<_>=s.trim_start_matches('v').split('.').collect();
 if p.len()!=3||p.iter().any(|x|x.is_empty()||!x.bytes().all(|b|b.is_ascii_digit())){return None}
 Some((p[0].parse().ok()?,p[1].parse().ok()?,p[2].parse().ok()?))
}
fn parse(v:&Value,current:&str)->R<Option<Release>>{
 if v["draft"]!=false||v["prerelease"]!=false{return Err("GitHub không trả bản phát hành chính thức".into())}
 let tag=v["tag_name"].as_str().ok_or("Thiếu tag")?;
 let remote=version(tag).ok_or("Tag không hợp lệ")?;
 let local=version(current.split('-').next().unwrap_or("")).ok_or("Phiên bản local sai")?;
 if remote<local||remote==local&&!current.contains('-'){return Ok(None)}
 let name=format!("PickfaceDamage1291-win-x64-{tag}.zip");
 let a=v["assets"].as_array().and_then(|a|a.iter().find(|x|x["name"]==name)).ok_or("Không tìm thấy gói Windows chính thức")?;
 let url=format!("https://github.com/{REPO}/releases/download/{tag}/{name}");
 if a["browser_download_url"]!=url{return Err("URL cập nhật ngoài repository".into())}
 let digest=a["digest"].as_str().and_then(|x|x.strip_prefix("sha256:")).ok_or("Thiếu SHA-256; không tải cập nhật")?.to_lowercase();
 if digest.len()!=64||!digest.bytes().all(|b|b.is_ascii_hexdigit()){return Err("SHA-256 không hợp lệ".into())}
 let size=a["size"].as_u64().filter(|n|*n>0&&*n<=MAX).ok_or("Kích thước gói không hợp lệ")?;
 Ok(Some(Release{tag:tag.into(),notes:v["body"].as_str().unwrap_or("").chars().take(20000).collect(),url,digest,size}))
}
fn client()->R<crate::network::Managed>{
 let route=crate::network::route_now()?;
 let builder=reqwest::blocking::Client::builder().user_agent("PickfaceDamage1291-Rust").connect_timeout(Duration::from_secs(8)).timeout(Duration::from_secs(120))
 .redirect(reqwest::redirect::Policy::custom(|a|{if a.previous().len()<5&&a.url().scheme()=="https"&&a.url().port().is_none()&&a.url().username().is_empty()&&a.url().password().is_none()&&matches!(a.url().host_str(),Some("github.com"|"api.github.com"|"release-assets.githubusercontent.com"|"objects.githubusercontent.com")){a.follow()}else{a.stop()}}));
 crate::network::build(builder,&route)
}
pub fn check()->R<Option<Release>>{
 crate::diagnostics::meter("github_api_requests",1);
 let c=client()?;
 let net_started=std::time::Instant::now();let r=c.get(format!("https://api.github.com/repos/{REPO}/releases?per_page=30")).header("Accept","application/vnd.github+json").send().map_err(|e|{crate::network::http_error("GITHUB_API",&e);"Không kết nối được GitHub trực tiếp"})?;crate::network::http_status("GITHUB_API",r.status(),net_started);
 if !r.status().is_success(){return Err(format!("GitHub HTTP {}",r.status().as_u16()))}
 let mut bytes=vec![];r.take(1024*1024+1).read_to_end(&mut bytes).map_err(err)?;
 crate::diagnostics::meter("github_download_bytes",bytes.len() as u64);
 if bytes.len()>1024*1024{return Err("Metadata vượt giới hạn".into())}
 let releases:Vec<Value>=serde_json::from_slice(&bytes).map_err(err)?;let mut candidates:Vec<_>=releases.iter().filter(|v|v["draft"]==false&&v["prerelease"]==false&&v["tag_name"].as_str().and_then(version).is_some_and(|v|v.0==2)).collect();candidates.sort_by_key(|v|std::cmp::Reverse(v["tag_name"].as_str().and_then(version)));match candidates.first(){Some(v)=>parse(v,env!("CARGO_PKG_VERSION")),None=>Ok(None)}
}
fn extract_exe(bytes:&[u8])->R<Vec<u8>>{
 let mut z=zip::ZipArchive::new(Cursor::new(bytes)).map_err(err)?;
 let matches:Vec<_>=(0..z.len()).filter(|i|z.by_index(*i).ok().is_some_and(|f|f.name()=="PickfaceDamage1291.exe"&&!f.is_dir())).collect();
 if matches.len()!=1{return Err("ZIP phải có đúng một EXE tại thư mục gốc".into())}
 let f=z.by_index(matches[0]).map_err(err)?;if f.size()==0||f.size()>MAX{return Err("Kích thước EXE không hợp lệ".into())}
 let mut out=vec![];f.take(MAX+1).read_to_end(&mut out).map_err(err)?;
 if out.len() as u64>MAX||out.get(..2)!=Some(b"MZ"){return Err("EXE không hợp lệ".into())}Ok(out)
}
pub(crate) fn check_counts(p:u64,e:u64,a:u64)->R<()>{if p==0&&e==0&&a==0{Ok(())}else{Err(format!("Rust còn chờ đồng bộ: {p} phiếu, {e} chỉnh sửa/xung đột, {a} nhật ký. Dữ liệu được giữ nguyên."))}}
pub fn check_rust_queue()->R<()>{let q=crate::queue::Queue::open().map_err(|_|"Không đọc được CSDL hàng đợi Rust; giữ nguyên dữ liệu và chưa cập nhật".to_owned())?;let (p,e,a)=q.update_queue_counts().map_err(|_|"Không kiểm tra được hàng đợi Rust; chưa cập nhật".to_owned())?;check_counts(p,e,a)}
pub fn stage(r:&Release)->R<()>{
 check_rust_queue()?;
 let expected=format!("https://github.com/{REPO}/releases/download/{}/PickfaceDamage1291-win-x64-{}.zip",r.tag,r.tag);
 if r.url!=expected{return Err("URL cập nhật không hợp lệ".into())}
 crate::diagnostics::meter("github_download_requests",1);
 let c=client()?;
 let net_started=std::time::Instant::now();let res=c.get(&r.url).send().map_err(|e|{crate::network::http_error("GITHUB_DOWNLOAD",&e);"Không tải được gói GitHub"})?;crate::network::http_status("GITHUB_DOWNLOAD",res.status(),net_started);
 if !res.status().is_success(){return Err(format!("GitHub HTTP {}",res.status().as_u16()))}
 let mut bytes=vec![];res.take(r.size+1).read_to_end(&mut bytes).map_err(err)?;
 crate::diagnostics::meter("github_download_bytes",bytes.len() as u64);
 if bytes.len() as u64!=r.size||format!("{:x}",Sha256::digest(&bytes))!=r.digest{return Err("Kích thước hoặc SHA-256 ZIP không khớp; không cập nhật".into())}
 let exe=extract_exe(&bytes)?;
 let target=std::env::current_exe().map_err(err)?;
 let dir=target.parent().ok_or("Thiếu thư mục EXE")?;
 let id=uuid::Uuid::new_v4().simple().to_string();
 let staged=dir.join(format!(".pfd-{id}.staged.exe"));
 let helper=dir.join(format!(".pfd-{id}.helper.exe"));
 let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(&staged).map_err(err)?;
 f.write_all(&exe).map_err(err)?;f.sync_all().map_err(err)?;drop(f);
 std::fs::copy(&target,&helper).map_err(err)?;
 let sha=format!("{:x}",Sha256::digest(&exe));
 std::process::Command::new(&helper).arg("--apply-update").arg(std::process::id().to_string()).arg(&target).arg(&staged).arg(&id).arg(sha).spawn().map_err(err)?;
 Ok(())
}
#[cfg(windows)]
fn wait_parent(pid:u32)->R<()>{
 use std::ffi::c_void;
 #[link(name="kernel32")]extern "system"{fn OpenProcess(access:u32,inherit:i32,pid:u32)->*mut c_void;fn WaitForSingleObject(handle:*mut c_void,ms:u32)->u32;fn CloseHandle(handle:*mut c_void)->i32;}
 unsafe{let h=OpenProcess(0x00100000,0,pid);if h.is_null(){return Err("Không mở được tiến trình cũ để xác minh đã đóng".into())}let result=WaitForSingleObject(h,90000);CloseHandle(h);if result!=0{return Err("Phiên bản cũ chưa đóng".into())}}
 Ok(())
}
#[cfg(not(windows))]fn wait_parent(_:u32)->R<()>{Err("Chỉ cập nhật Windows".into())}
pub fn apply(args:&[std::ffi::OsString])->R<()>{
 if args.len()!=7{return Err("Tham số updater sai".into())}
 let pid=args[2].to_str().ok_or("PID sai")?.parse::<u32>().map_err(err)?;
 let target=PathBuf::from(&args[3]);let staged=PathBuf::from(&args[4]);let id=args[5].to_str().ok_or("ID sai")?;let digest=args[6].to_str().ok_or("Hash sai")?;
 if id.len()!=32||!id.bytes().all(|b|b.is_ascii_hexdigit())||digest.len()!=64||!digest.bytes().all(|b|b.is_ascii_hexdigit()){return Err("Thông tin update sai".into())}
 let helper=std::env::current_exe().map_err(err)?;
 let dir=helper.parent().ok_or("Thiếu thư mục helper")?;
 if target.parent()!=Some(dir)||staged.parent()!=Some(dir)||staged.file_name().and_then(|x|x.to_str())!=Some(&format!(".pfd-{id}.staged.exe"))||helper.file_name().and_then(|x|x.to_str())!=Some(&format!(".pfd-{id}.helper.exe"))||target==helper||target==staged||target.extension().and_then(|x|x.to_str())!=Some("exe"){return Err("Đường dẫn cập nhật sai".into())}
 wait_parent(pid)?;
 let instance=crate::storage::instance_lock()?;
 check_rust_queue()?;
 let f=std::fs::File::open(&staged).map_err(err)?;let mut bytes=vec![];f.take(MAX+1).read_to_end(&mut bytes).map_err(err)?;
 if bytes.len() as u64>MAX||format!("{:x}",Sha256::digest(&bytes))!=digest{return Err("EXE stage không khớp SHA-256".into())}
 let backup=dir.join(format!(".pfd-{id}.backup.exe"));if backup.exists(){return Err("Backup đã tồn tại".into())}
 std::fs::rename(&target,&backup).map_err(err)?;
 if let Err(e)=std::fs::rename(&staged,&target){std::fs::rename(&backup,&target).map_err(err)?;return Err(err(e))}
 drop(instance);
 if let Err(e)=std::process::Command::new(&target).spawn(){let _=std::fs::rename(&target,&staged);std::fs::rename(&backup,&target).map_err(err)?;return Err(err(e))}
 // Keep backup for manual rollback; do not delete it automatically.
 Ok(())
}
#[cfg(test)]mod tests{use super::*;use serde_json::json;
 #[test]fn stable_only_pinned_hash(){let name="PickfaceDamage1291-win-x64-v2.0.0.zip";let v=json!({"tag_name":"v2.0.0","draft":false,"prerelease":false,"assets":[{"name":name,"size":100,"browser_download_url":format!("https://github.com/{REPO}/releases/download/v2.0.0/{name}"),"digest":format!("sha256:{}","a".repeat(64))}]});assert!(parse(&v,"2.0.0-alpha.4").unwrap().is_some());assert!(parse(&v,"2.0.0").unwrap().is_none());let mut bad=v.clone();bad["assets"][0]["browser_download_url"]=json!("https://other.invalid/x.zip");assert!(parse(&bad,"1.0.0").is_err());let mut bad=v.clone();bad["prerelease"]=json!(true);assert!(parse(&bad,"1.0.0").is_err());}
}
