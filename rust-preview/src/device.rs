//! Hardware-derived pseudonym, separately protected random credential.
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{path::PathBuf,sync::OnceLock,io::Write,time::Duration};
type R<T>=Result<T,String>;
const PREFIX:&str="pfd210:";
const MAX_OWNER_OFFLINE:i64=8*3600;
static APPROVAL_LOCK:std::sync::Mutex<()>=std::sync::Mutex::new(());
static APPROVAL_REVOKED:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
fn approval_age(v:&Value,id:&str,now:i64,owner:bool)->R<u64>{
 if v["id"]!=id{return Err("Định danh xác minh không khớp".into())}
 let verified=v["verified"].as_i64().filter(|t|*t>0).ok_or("Thiếu thời gian xác minh")?;
 let age=now.checked_sub(verified).filter(|a|*a>=0).ok_or("Đồng hồ máy không hợp lệ; cần xác minh online")?;
 if owner&&age>=MAX_OWNER_OFFLINE{return Err("Cần xác minh online để xem dữ liệu OWNER".into())}
 Ok(age as u64)
}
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
 pub fn remember_approved(&self)->R<()>{let _g=APPROVAL_LOCK.lock().map_err(|_|"Khóa xác minh lỗi")?;save_protected(&path("approved.dpapi")?,&json!({"id":self.id,"verified":chrono::Utc::now().timestamp()}))?;APPROVAL_REVOKED.store(false,std::sync::atomic::Ordering::Release);Ok(())}
 pub fn forget_approval(&self){if let Ok(_g)=APPROVAL_LOCK.lock(){APPROVAL_REVOKED.store(true,std::sync::atomic::Ordering::Release);if let Ok(p)=path("approved.dpapi"){if std::fs::remove_file(&p).is_err()&&p.exists(){let _=save_protected(&p,&json!({"id":self.id,"revoked":true}));}}}set_ever_owner(false);clear_owner_lease();}
 fn approval_unlocked(&self,owner:bool)->R<u64>{if APPROVAL_REVOKED.load(std::sync::atomic::Ordering::Acquire){return Err("Máy không còn được duyệt".into())}let v=read_protected(&path("approved.dpapi")?)?.ok_or("Máy chưa được duyệt online")?;approval_age(&v,&self.id,chrono::Utc::now().timestamp(),owner)}
 pub fn business_approval_age(&self)->R<u64>{let _g=APPROVAL_LOCK.lock().map_err(|_|"Khóa xác minh lỗi")?;self.approval_unlocked(false)}
 pub fn cached_age(&self)->R<u64>{let _g=APPROVAL_LOCK.lock().map_err(|_|"Khóa xác minh lỗi")?;self.approval_unlocked(true)}
 pub fn refresh_approved(&self)->R<()>{let _g=APPROVAL_LOCK.lock().map_err(|_|"Khóa xác minh lỗi")?;self.approval_unlocked(false)?;save_protected(&path("approved.dpapi")?,&json!({"id":self.id,"verified":chrono::Utc::now().timestamp()}))}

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
pub fn status(c:&crate::pac_transport::Client,id:&Identity,op:&str)->R<Value>{let r=crate::live::post(c,id.envelope(op,json!({})));match &r{Ok(v)=>{set_ever_owner(v["ever_owner"]==true);if v["ever_owner"]==false{clear_owner_lease();}},Err(e) if e.starts_with("AUTH_REVOKED:")=>{set_ever_owner(false);clear_owner_lease();},_=>{}}r}
// One bounded owner-operation client; per-URL PAC still revalidates generation on every send.
static ADMIN_CLIENT:OnceLock<std::sync::Mutex<Option<crate::pac_transport::Client>>>=OnceLock::new();
fn owner_stage(op:&str)->Option<&'static str>{match op{"owner_prepare"=>Some("OWNER_VERIFY"),"owner_start_code"=>Some("OWNER_ACTIVATE"),_=>None}}
fn owner_result(op:&str,r:&R<Value>)->&'static str{match r{
 Ok(v) if (op=="owner_prepare"&&v["verified"]==true)||(op=="owner_start_code"&&v["expires_at"].as_i64().is_some()&&v["ttl_ms"].as_u64().unwrap_or(0)>0)=>"OWNER_SERVER_CONFIRMED",
 Ok(_)=>"OWNER_RESPONSE_INVALID",
 Err(e) if e.starts_with("NETWORK_UNAVAILABLE:")||e.starts_with("QUOTA_BACKOFF:")=>"OWNER_TRANSPORT_FAILED",
 Err(e) if e.starts_with("AUTH_REVOKED:")=>"OWNER_DEVICE_REVOKED",
 Err(e) if matches!(e.as_str(),"OWNER_EXPIRED"|"OWNER_REQUIRED")=>"OWNER_SESSION_EXPIRED",
 Err(e) if matches!(e.as_str(),"OWNER_DENIED"|"OWNER_INVALID"|"OWNER_CLOCK_INVALID")=>"OWNER_CREDENTIAL_DENIED",
 Err(_)=>"OWNER_REQUEST_FAILED"
}}
pub fn request(op:&str,payload:Value)->R<Value>{
 let stage=owner_stage(op);let started=std::time::Instant::now();
 if let Some(stage)=stage{crate::network::event(stage,"OWNER_REQUEST_STARTED",None,None);}
 let r=(||->R<Value>{let id=identity()?;let mut c=ADMIN_CLIENT.get_or_init(||std::sync::Mutex::new(None)).lock().map_err(|_|"NETWORK_UNAVAILABLE: Không tạo được phiên kết nối OWNER")?;if c.is_none(){let route=crate::network::route_now()?;*c=Some(crate::live::client(true,&route)?);}crate::live::post(c.as_ref().ok_or("NETWORK_UNAVAILABLE: Chưa có kết nối OWNER")?,id.envelope(op,payload))})();
 if let Some(stage)=stage{crate::network::event(stage,owner_result(op,&r),None,Some(started.elapsed().as_millis() as u64));}r
}
#[cfg(test)]#[test]fn owner_receipt_distinguishes_transport_from_credentials(){assert_eq!(owner_result("owner_prepare",&Err("NETWORK_UNAVAILABLE: Gateway".into())),"OWNER_TRANSPORT_FAILED");assert_eq!(owner_result("owner_prepare",&Err("OWNER_INVALID".into())),"OWNER_CREDENTIAL_DENIED");assert_eq!(owner_result("owner_prepare",&Ok(json!({"ok":true}))),"OWNER_RESPONSE_INVALID");assert_eq!(owner_result("owner_prepare",&Ok(json!({"verified":true}))),"OWNER_SERVER_CONFIRMED");assert_eq!(owner_result("owner_start_code",&Ok(json!({"expires_at":1,"ttl_ms":0}))),"OWNER_RESPONSE_INVALID");}
pub fn report_operation_id(uid:&str,action:&str,report:&Value,version:&Value)->String{
 let hash=format!("{:x}",Sha256::digest(serde_json::to_vec(&json!([uid,action,report,version])).unwrap_or_default()));
 hash[..32].to_owned()
}
pub fn retry_interval()->Duration{Duration::from_secs(30)}
#[cfg(test)]mod tests{use super::*;#[test]fn device_token_is_separate_from_firebase(){let i=Identity{id:format!("pc-{}","a".repeat(32)),secret:"b".repeat(64)};let x=wrap(json!({"action":"pull_products","id_token":i.token(),"payload":{"after_seq":7}})).unwrap();assert_eq!(x["action"],"device_v210");assert_eq!(x["operation"],"pull_products");assert_eq!(x["device"]["device_id"],i.id);assert!(x.get("id_token").is_none());}}

#[cfg(test)]mod offline_approval_tests{use super::*;#[test]fn ordinary_approval_has_no_elapsed_time_limit_but_owner_does(){let a=json!({"id":"pc-test","verified":1000});for n in [1000,1000+8*3600,1000+365*86400,1000+10*365*86400]{assert_eq!(approval_age(&a,"pc-test",n,false).unwrap(),(n-1000) as u64);}assert!(approval_age(&a,"pc-test",1000+8*3600-1,true).is_ok());assert!(approval_age(&a,"pc-test",1000+8*3600,true).is_err());}#[test]fn absent_revoked_mismatched_or_future_approval_never_grants_access(){for a in [Value::Null,json!({"id":"pc-test","revoked":true}),json!({"id":"other","verified":1000}),json!({"id":"pc-test","verified":1001}),json!({"id":"pc-test","verified":0})]{assert!(approval_age(&a,"pc-test",1000,false).is_err());assert!(approval_age(&a,"pc-test",1000,true).is_err());}}#[cfg(windows)]#[test]fn old_dpapi_approval_is_readable_after_upgrade(){let dir=tempfile::tempdir().unwrap();let p=dir.path().join("approved.dpapi");let v=json!({"id":"pc-test","verified":1000});save_protected(&p,&v).unwrap();let old=read_protected(&p).unwrap().unwrap();assert!(approval_age(&old,"pc-test",1000+90*86400,false).is_ok());assert!(approval_age(&old,"pc-test",1000+90*86400,true).is_err());}}
