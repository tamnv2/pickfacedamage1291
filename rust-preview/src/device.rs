//! Hardware-derived pseudonym, separately protected random credential.
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{path::PathBuf,sync::OnceLock,io::Write,time::Duration};
type R<T>=Result<T,String>;
const PREFIX:&str="pfd210:";
const MAX_OFFLINE:i64=8*3600;
#[derive(Clone)]pub struct Identity{pub id:String,secret:String}
static ID:OnceLock<R<Identity>>=OnceLock::new();
static EVER_OWNER:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
pub fn ever_owner()->bool{EVER_OWNER.load(std::sync::atomic::Ordering::Acquire)}
pub fn set_ever_owner(value:bool){EVER_OWNER.store(value,std::sync::atomic::Ordering::Release);}
pub fn nonce()->String{uuid::Uuid::new_v4().simple().to_string()+&uuid::Uuid::new_v4().simple().to_string()}
fn hex(s:&str,n:usize)->bool{s.len()==n&&s.bytes().all(|x|x.is_ascii_digit()||(b'a'..=b'f').contains(&x))}
fn valid_id(s:&str)->bool{s.strip_prefix("pc-").is_some_and(|v|hex(v,32))}
#[cfg(windows)]fn hardware_id()->R<String>{
 use winreg::{RegKey,enums::{HKEY_LOCAL_MACHINE,KEY_READ,KEY_WOW64_64KEY}};
 let key=RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SOFTWARE\Microsoft\Cryptography",KEY_READ|KEY_WOW64_64KEY).map_err(|_|"Không đọc được định danh Windows")?;
 let guid:String=key.get_value("MachineGuid").map_err(|_|"Không đọc được MachineGuid")?;
 let parsed=uuid::Uuid::parse_str(guid.trim().trim_matches(['{','}'])).map_err(|_|"MachineGuid không hợp lệ")?;
 let hash=format!("{:x}",Sha256::digest(format!("pickface-damage-1291:machine:{}",parsed.simple()).as_bytes()));
 Ok(format!("pc-{}",&hash[..32]))
}
#[cfg(not(windows))]fn hardware_id()->R<String>{Err("Thiết bị chỉ hỗ trợ Windows".into())}
fn path(name:&str)->R<PathBuf>{
 let p=std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or("Thiếu LOCALAPPDATA")?.join("PickfaceDamage1291-Device");
 std::fs::create_dir_all(&p).map_err(|_|"Không tạo được thư mục thiết bị")?;Ok(p.join(name))
}
fn read_protected(p:&PathBuf)->R<Option<Value>>{
 let enc=match std::fs::read(p){Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(None),Err(_)=>return Err("Không đọc được định danh đã lưu".into())};
 if enc.len()>16384{return Err("Định danh đã lưu không hợp lệ".into())}
 let mut plain=crate::secure::crypt(&enc,false)?;
 let result=serde_json::from_slice(&plain).map_err(|_|"Định danh đã lưu không hợp lệ".into());plain.fill(0);result.map(Some)
}
fn save_protected(p:&PathBuf,v:&Value)->R<()>{
 let mut plain=serde_json::to_vec(v).map_err(|_|"Không tạo được dữ liệu thiết bị")?;
 let result=crate::secure::crypt(&plain,true);plain.fill(0);let enc=result?;
 let tmp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));
 let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp).map_err(|_|"Không lưu được thiết bị")?;
 f.write_all(&enc).map_err(|_|"Không ghi được thiết bị")?;f.sync_all().map_err(|_|"Không đồng bộ được định danh")?;drop(f);
 crate::secure::replace(&tmp,p)
}
fn load()->R<Identity>{
 let binding=hardware_id()?;let p=path("identity.dpapi")?;
 if let Some(v)=read_protected(&p)?{
  let secret=v["secret"].as_str().filter(|s|hex(s,64)).ok_or("Credential thiết bị không hợp lệ")?;
  let id=v["id"].as_str().filter(|s|valid_id(s)).ok_or("ID máy không hợp lệ")?;
  if v["binding"]!=binding{return Err("Định danh Windows đã thay đổi; không tự ghi đè credential cũ".into())}
  return Ok(Identity{id:id.into(),secret:secret.into()})
 }
 let id=format!("pc-{}",uuid::Uuid::new_v4().simple());let secret=nonce();save_protected(&p,&json!({"id":id,"binding":binding,"secret":secret}))?;Ok(Identity{id,secret})
}
pub fn save_owner_lease(lease:&str)->R<()>{let id=identity()?;if !hex(lease,64){return Err("Mã xác minh không hợp lệ".into())}save_protected(&path("owner-verification.dpapi")?,&json!({"id":id.id,"lease":lease}))}
pub fn load_owner_lease()->R<Option<String>>{let Some(v)=read_protected(&path("owner-verification.dpapi")?)? else{return Ok(None)};let id=identity()?;Ok(Some(v).filter(|v|v["id"]==id.id).and_then(|v|v["lease"].as_str().filter(|s|hex(s,64)).map(str::to_owned)))}
pub fn clear_owner_lease(){if let Ok(p)=path("owner-verification.dpapi"){let _=std::fs::remove_file(p);}}
pub fn machine_name()->String{std::env::var("COMPUTERNAME").ok().filter(|s|!s.is_empty()&&s.len()<=63&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'||b==b'.')).unwrap_or_else(||"Windows PC".into())}
pub fn identity()->R<Identity>{ID.get_or_init(load).clone()}
impl Identity{
 pub fn token(&self)->String{format!("{PREFIX}{}:{}",self.id,self.secret)}
 pub fn envelope(&self,op:&str,payload:Value)->Value{json!({"action":"device_v210","operation":op,"device":{"device_id":self.id,"secret":self.secret,"machine_name":machine_name()},"payload":payload})}
 pub fn remember_approved(&self)->R<()>{save_protected(&path("approved.dpapi")?,&json!({"id":self.id,"verified":chrono::Utc::now().timestamp()}))}
 pub fn forget_approval(&self){if let Ok(p)=path("approved.dpapi"){let _=std::fs::remove_file(p);}}
 pub fn cached_age(&self)->R<u64>{
  let v=read_protected(&path("approved.dpapi")?)?.ok_or("Máy chưa được duyệt online")?;
  if v["id"]!=self.id{return Err("Định danh xác minh không khớp".into())}
  let age=chrono::Utc::now().timestamp().checked_sub(v["verified"].as_i64().ok_or("Thiếu thời gian xác minh")?).filter(|a|*a>=0&&*a<MAX_OFFLINE).ok_or("Quá thời hạn offline 8 giờ")?;
  Ok(age as u64)
 }
}
pub fn wrap(mut body:Value)->R<Value>{
 let Some(token)=body["id_token"].as_str().filter(|s|s.starts_with(PREFIX))else{return Ok(body)};
 let (id,secret)=token.strip_prefix(PREFIX).and_then(|s|s.split_once(':')).ok_or("Credential thiết bị sai")?;
 if !valid_id(id)||!hex(secret,64){return Err("Credential thiết bị sai".into())}
 let op=body["action"].as_str().ok_or("Thiếu nghiệp vụ")?.to_owned();
 let device=json!({"device_id":id,"secret":secret});
 let payload=body.get_mut("payload").map(Value::take).unwrap_or_else(||json!({}));
 Ok(json!({"action":"device_v210","operation":op,"device":device,"payload":payload}))
}
pub fn is_token(s:&str)->bool{s.starts_with(PREFIX)}
pub fn status(c:&reqwest::blocking::Client,id:&Identity,op:&str)->R<Value>{let r=crate::live::post(c,id.envelope(op,json!({})));match &r{Ok(v)=>{set_ever_owner(v["ever_owner"]==true);if v["ever_owner"]==false{clear_owner_lease();}},Err(e) if e.starts_with("AUTH_REVOKED:")=>{set_ever_owner(false);clear_owner_lease();},_=>{}}r}
pub fn request(op:&str,payload:Value)->R<Value>{let id=identity()?;let route=crate::network::route_now()?;let c=crate::live::client(true,&route)?;crate::live::post(&c,id.envelope(op,payload))}
pub fn report_operation_id(uid:&str,action:&str,report:&Value,version:&Value)->String{
 let hash=format!("{:x}",Sha256::digest(serde_json::to_vec(&json!([uid,action,report,version])).unwrap_or_default()));
 hash[..32].to_owned()
}
pub fn retry_interval()->Duration{Duration::from_secs(30)}
#[cfg(test)]mod tests{use super::*;#[test]fn device_token_is_separate_from_firebase(){let i=Identity{id:format!("pc-{}","a".repeat(32)),secret:"b".repeat(64)};let x=wrap(json!({"action":"pull_products","id_token":i.token(),"payload":{"after_seq":7}})).unwrap();assert_eq!(x["action"],"device_v210");assert_eq!(x["operation"],"pull_products");assert_eq!(x["device"]["device_id"],i.id);assert!(x.get("id_token").is_none());}}
