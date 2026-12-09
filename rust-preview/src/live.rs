use eframe::egui;
use crate::queue::{self,Input,Pending,Queue};
use reqwest::blocking::Client;
use serde_json::{json,Value};
use std::{collections::BTreeMap,sync::mpsc,time::{Duration,Instant}};

const RTDB:&str="https://pickface-damage-1291-default-rtdb.asia-southeast1.firebasedatabase.app";
type R<T>=Result<T,String>;
static CACHE_WRITE_LOCK:std::sync::Mutex<()>=std::sync::Mutex::new(());
fn string(v:&Value,k:&str)->String{v[k].as_str().unwrap_or("").to_owned()}
fn enabled(v:&Value,k:&str)->bool{v[k].as_bool()==Some(true)}
fn gateway()->R<reqwest::Url>{
 let cfg:Value=serde_json::from_str(include_str!("../../runtime-config.json")).map_err(|_|"Cấu hình sai")?;
 let u=reqwest::Url::parse(cfg["google_gateway_url"].as_str().ok_or("Thiếu URL Gateway")?).map_err(|_|"URL Gateway sai")?;
 if u.scheme()!="https"||u.host_str()!=Some("script.google.com")||!u.path().starts_with("/macros/s/")||!u.path().ends_with("/exec")||u.port().is_some()||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some(){return Err("Gateway ngoài phạm vi".into());} Ok(u)
}
// Share the compatible HTTPS pool across device and business/read workers.
pub(crate) fn client()->R<Client>{
 static CLIENT:std::sync::OnceLock<Mutex<Option<Client>>>=std::sync::OnceLock::new();
 let mut cached=CLIENT.get_or_init(||Mutex::new(None)).lock().map_err(|_|"Khóa HTTP client lỗi")?;
 if let Some(c)=cached.as_ref(){return Ok(c.clone())}
 let c=Client::builder().connect_timeout(Duration::from_secs(8)).timeout(Duration::from_secs(35))
  .pool_idle_timeout(Duration::from_secs(90)).pool_max_idle_per_host(2)
  .redirect(reqwest::redirect::Policy::custom(|a|{
   if a.previous().len()<4&&a.url().scheme()=="https"&&matches!(a.url().host_str(),Some("script.google.com"|"script.googleusercontent.com"))&&a.url().port().is_none()&&a.url().username().is_empty()&&a.url().password().is_none(){a.follow()}else{a.stop()}
  })).build().map_err(|_|"Không tạo được HTTP client")?;
 *cached=Some(c.clone());Ok(c)
}

use std::sync::{Mutex,OnceLock,atomic::{AtomicBool,Ordering}};
static AUTO_DOWNLOAD:AtomicBool=AtomicBool::new(true);
#[derive(Clone,Copy,PartialEq,Eq)]enum RequestClass{Manual,Regular,Bootstrap,Upload}
thread_local!{static REQUEST_CLASS:std::cell::Cell<RequestClass>=const{std::cell::Cell::new(RequestClass::Manual)};}
fn auto_enabled()->bool{AUTO_DOWNLOAD.load(Ordering::Acquire)}
fn automatic_context(on:bool){set_request_class(if on{RequestClass::Regular}else{RequestClass::Manual})}
fn set_request_class(c:RequestClass){REQUEST_CLASS.with(|v|v.set(c));}
fn request_class()->RequestClass{REQUEST_CLASS.with(|v|v.get())}
fn automatic_job()->bool{request_class()!=RequestClass::Manual}
fn auto_pref_load()->bool{crate::storage::path("auto-sync-v224.json").ok().and_then(|p|std::fs::read(p).ok()).and_then(|v|serde_json::from_slice::<bool>(&v).ok()).unwrap_or(true)}
fn auto_pref_save(on:bool)->R<()>{use std::io::Write;let p=crate::storage::path("auto-sync-v224.json")?;let tmp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));let result=(||->R<()>{let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp).map_err(|e|e.to_string())?;f.write_all(if on{b"true"}else{b"false"}).map_err(|e|e.to_string())?;f.sync_all().map_err(|e|e.to_string())?;drop(f);crate::secure::replace(&tmp,&p)})();if result.is_err(){let _=std::fs::remove_file(&tmp);}result}
#[derive(Default)]struct QuotaBackoff{until:Option<Instant>,strikes:u32}
impl QuotaBackoff{fn remaining(&self,now:Instant)->u64{self.until.map(|t|t.saturating_duration_since(now).as_secs().saturating_add(1)).filter(|_|self.until.is_some_and(|t|t>now)).unwrap_or(0)}fn hit(&mut self,now:Instant,retry:u64){if self.remaining(now)>0{return}self.strikes=self.strikes.saturating_add(1).min(8);let base=60u64.saturating_mul(1u64<<self.strikes.saturating_sub(1)).min(3600);self.until=Some(now+Duration::from_secs(base.max(retry.min(86400))));}fn success(&mut self,now:Instant){if self.until.is_some_and(|t|now.saturating_duration_since(t)>=Duration::from_secs(600)){self.strikes=0;self.until=None;}}}
static QUOTA:OnceLock<Mutex<QuotaBackoff>>=OnceLock::new();
fn quota()->&'static Mutex<QuotaBackoff>{QUOTA.get_or_init(||Mutex::new(QuotaBackoff::default()))}
fn quota_wait()->u64{quota().lock().map(|q|q.remaining(Instant::now())).unwrap_or(60)}
fn quota_text(s:&str)->bool{let s=s.to_ascii_lowercase();["quota","rate limit","rate_limit","ratelimit","too many requests","too_many_requests","resource_exhausted","service invoked too many","limit exceeded","daily limit","too many times","429"].iter().any(|v|s.contains(v))}
// Per-device candidate safety limits; retain the regular background allowance,
// reserve an independent bootstrap and upload allowance, and cap total
// automatic requests. Manual requests still share pacing/in-flight limits.
#[derive(Default)]struct AutoBudget{calls:std::collections::VecDeque<Instant>}
impl AutoBudget{
 fn wait_limit(&mut self,now:Instant,limit:usize)->u64{while self.calls.front().is_some_and(|t|now.saturating_duration_since(*t)>=Duration::from_secs(3600)){self.calls.pop_front();}if self.calls.len()>=limit{3600u64.saturating_sub(now.saturating_duration_since(*self.calls.front().unwrap()).as_secs()).max(1)}else{0}}
 #[cfg(test)]fn wait(&mut self,now:Instant)->u64{self.wait_limit(now,120)}
 #[cfg(test)]fn reserve(&mut self,now:Instant)->bool{if self.wait(now)>0{return false}self.calls.push_back(now);true}
}
#[derive(Default)]struct Scheduler{regular:AutoBudget,bootstrap:AutoBudget,upload:AutoBudget,total:AutoBudget,inflight:u8,last:Option<Instant>,pace_ms:u64}
impl Scheduler{
 fn lane(&mut self,c:RequestClass)->Option<(&mut AutoBudget,usize)>{match c{RequestClass::Manual=>None,RequestClass::Regular=>Some((&mut self.regular,120)),RequestClass::Bootstrap=>Some((&mut self.bootstrap,360)),RequestClass::Upload=>Some((&mut self.upload,240))}}
 fn wait(&mut self,c:RequestClass,t:Instant)->u64{let Some((b,cap))=self.lane(c)else{return 0};let lane=b.wait_limit(t,cap);lane.max(self.total.wait_limit(t,600))}
 fn spacing(&self,c:RequestClass)->Duration{Duration::from_millis(if c==RequestClass::Manual{250}else{self.pace_ms.clamp(1000,5000)})}
 fn observe(&mut self,elapsed:Duration,wire_bytes:u64,ok:bool){let current=self.pace_ms.clamp(1000,5000);let target=if ok{1000+(elapsed.as_millis().saturating_sub(1000)/4).min(3000)as u64+(wire_bytes/4_000_000).min(2)*500}else{current.saturating_add(1000).min(5000)};self.pace_ms=((current*3+target.clamp(1000,5000))/4).clamp(1000,5000);}
 fn reserve(&mut self,c:RequestClass,t:Instant){if let Some((b,_))=self.lane(c){b.calls.push_back(t);self.total.calls.push_back(t)}self.inflight+=1;self.last=Some(t);}
}
static SCHEDULER:OnceLock<Mutex<Scheduler>>=OnceLock::new();
static PRIORITY_WAIT:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
fn scheduler()->&'static Mutex<Scheduler>{SCHEDULER.get_or_init(||Mutex::new(Scheduler::default()))}
fn lane_wait(c:RequestClass)->u64{scheduler().lock().map(|mut b|b.wait(c,Instant::now())).unwrap_or(60)}
fn auto_wait()->u64{lane_wait(if automatic_job(){request_class()}else{RequestClass::Regular})}
fn network_gate()->R<()>{if automatic_job()&&!auto_enabled(){return Err("SYNC_PAUSED: Tự đồng bộ đã tắt".into())}let sec=quota_wait();if sec>0{return Err(format!("QUOTA_BACKOFF: Thử lại sau {sec} giây"))}if automatic_job(){let wait=auto_wait();if wait>0{return Err(format!("AUTO_COOLDOWN: Thử lại sau {wait} giây"))}}Ok(())}
struct RequestPermit{started:Option<Instant>,wire_bytes:u64,ok:bool}
impl RequestPermit{fn start(&mut self,bytes:u64){self.started=Some(Instant::now());self.wire_bytes=bytes;}fn received(&mut self,n:u64){self.wire_bytes=self.wire_bytes.saturating_add(n);}fn success(&mut self){self.ok=true;}}
impl Drop for RequestPermit{fn drop(&mut self){if let Ok(mut s)=scheduler().lock(){s.inflight=s.inflight.saturating_sub(1);if let Some(start)=self.started{s.observe(start.elapsed(),self.wire_bytes,self.ok);}}}}
struct PriorityWait(bool);
impl Drop for PriorityWait{fn drop(&mut self){if self.0{PRIORITY_WAIT.fetch_sub(1,Ordering::AcqRel);}}}
fn request_gate()->R<RequestPermit>{
 let c=request_class();let priority=matches!(c,RequestClass::Manual|RequestClass::Upload);
 if priority{PRIORITY_WAIT.fetch_add(1,Ordering::AcqRel);}let _waiting=PriorityWait(priority);let started=Instant::now();
 loop{network_gate()?;let now=Instant::now();{
  let mut s=scheduler().lock().map_err(|_|"Khóa hạn mức lỗi")?;
  if s.wait(c,now)>0{return Err("AUTO_COOLDOWN: Đã đạt hạn mức đồng bộ".into())}
  let spacing=s.spacing(c);
  if s.inflight<2&&(priority||PRIORITY_WAIT.load(Ordering::Acquire)==0)&&s.last.is_none_or(|t|now.saturating_duration_since(t)>=spacing){s.reserve(c,now);return Ok(RequestPermit{started:None,wire_bytes:0,ok:false})}
 }
 if started.elapsed()>=Duration::from_secs(90){return Err("Gateway đang bận; giữ dữ liệu và thử lại".into())}
 std::thread::sleep(Duration::from_millis(100));
 }
}
fn quota_hit(retry:u64)->String{if let Ok(mut q)=quota().lock(){let now=Instant::now();let fresh=q.remaining(now)==0;q.hit(now,retry);if fresh{if let Some(t)=q.until{let jitter=u64::from(uuid::Uuid::new_v4().as_bytes()[0]%16);q.until=Some(t+Duration::from_secs(jitter));}}}format!("QUOTA_BACKOFF: Tạm dừng yêu cầu {} giây",quota_wait())}
fn quota_success(){if let Ok(mut q)=quota().lock(){q.success(Instant::now());}}
fn response_retry(r:&reqwest::blocking::Response)->u64{r.headers().get("retry-after").and_then(|x|x.to_str().ok()).and_then(|s|s.parse::<u64>().ok().or_else(||chrono::DateTime::parse_from_rfc2822(s).ok().map(|d|(d.timestamp()-chrono::Utc::now().timestamp()).max(0) as u64))).unwrap_or(0)}
#[cfg(test)]mod pfd224_tests{use super::*;#[test]fn quota_exponential_and_retry_after(){let n=Instant::now();let mut b=QuotaBackoff::default();b.hit(n,120);assert_eq!(b.remaining(n),121);b.hit(n,0);assert_eq!(b.strikes,1);let n=n+Duration::from_secs(121);b.hit(n,0);assert_eq!(b.remaining(n),121);let n=n+Duration::from_secs(121);b.hit(n,0);assert_eq!(b.remaining(n),241);b.success(n+Duration::from_secs(841));assert_eq!(b.strikes,0);assert!(quota_text("Service invoked too many times for one day"));assert!(quota_text("RESOURCE_EXHAUSTED"));assert!(!quota_text("DEVICE_INVALID"));}#[test]fn budget_is_rolling_and_never_reserves_past_limit(){let n=Instant::now();let mut b=AutoBudget::default();for _ in 0..120{assert!(b.reserve(n))}assert!(!b.reserve(n));assert_eq!(b.wait(n),3600);assert!(b.reserve(n+Duration::from_secs(3600)));assert_eq!(b.calls.len(),1);}}

pub(crate) fn post(c:&Client,body:Value)->R<Value>{
 let mut permit=request_gate()?;
 let body=crate::device::wrap(body)?;
 let limit=if body["action"]=="get_image"||body["operation"]=="get_image"||body["operation"]=="get_images_batch_v227"{80*1024*1024u64}else{16*1024*1024u64};
 let raw=serde_json::to_vec(&body).map_err(|_|"Không tạo được request")?;
 crate::diagnostics::meter("apps_script_requests",1);crate::diagnostics::meter("apps_script_upload_bytes",raw.len() as u64);
 let transfer=crate::diagnostics::TransferGuard::new(body["operation"].as_str().or_else(||body["action"].as_str()).unwrap_or("gateway"),raw.len() as u64);let len=raw.len() as u64;
 let op=body["operation"].as_str().or_else(||body["action"].as_str()).unwrap_or("");
 let timeout=if matches!(op,"get_image"|"get_images_batch_v227"|"rust_create_report_v2"|"rust_edit_report_v2"|"sync_report"){180}else if matches!(op,"full_sync_preflight_v222"|"report_snapshot_v227"|"log_page_v218"|"upload_log"){90}else{35};
 permit.start(len);
 let r=c.post(gateway()?).timeout(Duration::from_secs(timeout)).header("Content-Type","application/json").body(reqwest::blocking::Body::sized(transfer.reader(raw),len)).send().map_err(|e|{
  // Never suggest changing Wi-Fi for a certificate, redirect or request error.
  let kind=e.to_string().to_ascii_lowercase();
  if e.is_redirect()||["certificate","tls","ssl","invalid peer"].iter().any(|x|kind.contains(x)){"Gateway từ chối kết nối bảo mật"}else if e.is_timeout()||e.is_connect()||e.is_body(){"NETWORK_UNAVAILABLE: Gateway chưa phản hồi"}else{"Gateway không thể gửi yêu cầu"}
 })?;
 if !r.status().is_success(){let status=r.status().as_u16();let retry=response_retry(&r);if status==429||status==503||retry>0{return Err(quota_hit(retry))}if status==403{let body=r.text().unwrap_or_default();if quota_text(&body){return Err(quota_hit(0))}}return Err(format!("Gateway HTTP {status}"));}
 transfer.response(r.content_length());let mut bytes=Vec::new();use std::io::Read;let mut reader=r.take(limit+1);let mut buf=[0u8;65536];loop{let n=reader.read(&mut buf).map_err(|_|"NETWORK_UNAVAILABLE: Không đọc được phản hồi Gateway")?;if n==0{break}transfer.received(n as u64);permit.received(n as u64);bytes.extend_from_slice(&buf[..n]);}crate::diagnostics::meter("apps_script_download_bytes",bytes.len() as u64);if bytes.len() as u64>limit{return Err("Phản hồi Gateway vượt giới hạn".into())}let j:Value=match serde_json::from_slice(&bytes){Ok(v)=>v,Err(_)=>{if quota_text(&String::from_utf8_lossy(&bytes)){return Err(quota_hit(0))}return Err("Gateway không trả JSON hợp lệ".into())}};
 if !enabled(&j,"ok"){let e=j["error"].as_str().unwrap_or("");if quota_text(e){return Err(quota_hit(j["retry_after"].as_u64().unwrap_or(0)))}for code in ["DEVICE_REVOKED","DEVICE_INVALID","DEVICE_PENDING"]{if e.contains(code){if body["action"]=="device_v210"{if let Ok(id)=crate::device::identity(){if body["device"]["device_id"]==id.id{id.forget_approval();}}}return Err(format!("AUTH_REVOKED: {code}"))}}for code in ["OWNER_REQUIRED","OWNER_EXPIRED","OWNER_DENIED","OWNER_INVALID","OWNER_CLOCK_INVALID","OWNER_HISTORY_REQUIRED","DEVICE_REGISTRY_FULL","DEVICE_OPERATION_DENIED"]{if e.contains(code){return Err(code.into())}}return Err("Gateway từ chối yêu cầu hoặc phiên đã hết hạn.".into());}
 permit.success();quota_success();Ok(j)
}
#[derive(Clone,Debug,PartialEq,Eq)]
struct Profile{username:String,role:String,read:bool,entry:bool,import:bool,sync:bool,display:String,email:String}
fn profile(v:&Value,uid:&str,requested:&str)->R<Profile>{
 let name=string(v,"username");
 if !enabled(v,"active")||!name.eq_ignore_ascii_case(requested)||name.is_empty()||v["uid"].as_str().is_some_and(|u|u!=uid){return Err("Tài khoản không hoạt động hoặc hồ sơ không khớp".into());}
 let role=string(v,"role");let admin=role.eq_ignore_ascii_case("admin");
 if !admin&&!role.eq_ignore_ascii_case("user"){return Err("Vai trò không hợp lệ".into());}
 let p=&v["permissions"];
 Ok(Profile{username:name,role,read:admin||enabled(p,"view_reports"),entry:admin||enabled(p,"damage_entry"),import:admin||enabled(p,"import_sku"),sync:admin||enabled(p,"sync_google"),display:string(v,"display_name"),email:string(v,"email")})
}
struct Session{uid:String,token:String,refresh:String,profile:Profile,expires:Instant,last_verified:Instant,capability:Option<(Instant,bool)>,offline:bool,remember:bool}
fn device_profile(id:&str)->Profile{Profile{username:id.into(),role:"device".into(),read:true,entry:true,import:true,sync:true,display:id.into(),email:String::new()}}
fn business(p:&Profile)->bool{p.role.eq_ignore_ascii_case("admin")||p.role=="device"}
fn visible(s:&Session)->Profile{let mut p=s.profile.clone();if s.offline{p.import=false;}p}
fn direct_profile(c:&Client,uid:&str,token:&str,user:&str)->R<Profile>{
 let _permit=request_gate()?;
 if uid.is_empty()||!uid.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'||c==b'_'){return Err("UID không hợp lệ".into());}
 crate::diagnostics::meter("firebase_rtdb_reads",1);
 let r=c.get(format!("{RTDB}/users/{uid}.json")).query(&[("auth",token)]).send().map_err(|_|"Không đọc được Firebase trực tiếp")?;
 if !r.status().is_success(){if r.status().as_u16()==429||r.status().as_u16()==503||response_retry(&r)>0{return Err(quota_hit(response_retry(&r)))}return Err(if matches!(r.status().as_u16(),401|403){"AUTH_REVOKED: Tài khoản không còn quyền truy cập"}else{"Firebase chưa phản hồi hồ sơ"}.into());}
 let body=r.bytes().map_err(|_|"Hồ sơ Firebase không hợp lệ")?;crate::diagnostics::meter("firebase_rtdb_download_bytes",body.len() as u64);
 profile(&serde_json::from_slice::<Value>(&body).map_err(|_|"Hồ sơ Firebase không hợp lệ")?,uid,user).map_err(|e|format!("AUTH_REVOKED: {e}"))
}
fn firebase_key()->R<&'static str>{
 // Reuse the existing public Firebase client configuration, not any server credential.
 let source=include_str!("../../src/PickfaceDamage1291/CloudConfig.cs");
 let key=source.split("FirebaseApiKey = \"").nth(1).and_then(|s|s.split('"').next()).ok_or("Thiếu cấu hình Firebase")?;
 if !key.starts_with("AIza")||!key.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){return Err("Cấu hình Firebase không hợp lệ".into());}Ok(key)
}
fn fresh(c:&Client,s:&mut Session,check_profile:bool)->R<()>{
 let now=Instant::now();
 if crate::device::is_token(&s.token){
  if s.offline||s.last_verified.elapsed()>=Duration::from_secs(300){
   let id=crate::device::identity()?;let r=crate::device::status(c,&id,"status")?;
   if r["status"]!="approved"||r["device_id"]!=id.id{id.forget_approval();return Err("AUTH_REVOKED: Máy chưa được duyệt".into())}
   id.refresh_approved()?;s.last_verified=now;s.offline=false;
  }
  return Ok(())
 }
 if s.offline||s.expires.saturating_duration_since(now)<=Duration::from_secs(90){
  let _permit=request_gate()?;crate::diagnostics::meter("firebase_auth_requests",1);
  let response=c.post("https://securetoken.googleapis.com/v1/token").query(&[("key",firebase_key()?)])
   .form(&[("grant_type","refresh_token"),("refresh_token",s.refresh.as_str())]).send().map_err(|_|"Không làm mới được phiên Firebase")?;
  if !response.status().is_success(){if response.status().as_u16()==429||response.status().as_u16()==503||response_retry(&response)>0{return Err(quota_hit(response_retry(&response)))}return Err(if matches!(response.status().as_u16(),400|401|403){"AUTH_REVOKED: Phiên đã hết hạn hoặc bị thu hồi"}else{"Firebase chưa làm mới được phiên"}.into());}
  let bytes=response.bytes().map_err(|_|"Phản hồi phiên không hợp lệ")?;crate::diagnostics::meter("firebase_auth_download_bytes",bytes.len() as u64);let j:Value=serde_json::from_slice(&bytes).map_err(|_|"Phản hồi phiên không hợp lệ")?;
  if string(&j,"user_id")!=s.uid{return Err("UID phiên mới không khớp".into());}
  let token=string(&j,"id_token");let refresh=string(&j,"refresh_token");
  if token.is_empty()||refresh.is_empty(){return Err("Thiếu thông tin phiên mới".into());}
  drop(_permit);let p=direct_profile(c,&s.uid,&token,&s.profile.username)?;
  let expires=j["expires_in"].as_u64().or_else(||j["expires_in"].as_str().and_then(|x|x.parse().ok())).unwrap_or(3600).clamp(60,3600);
  s.token=token;s.refresh=refresh;s.profile=p;s.expires=Instant::now()+Duration::from_secs(expires.saturating_sub(30));s.last_verified=Instant::now();s.offline=false;if s.remember{let _=save_session(s);}
 }else if check_profile&&s.last_verified.elapsed()>=Duration::from_secs(30*60){
  s.profile=direct_profile(c,&s.uid,&s.token,&s.profile.username)?;s.last_verified=Instant::now();if s.remember{let _=save_session(s);}
 }
 Ok(())
}
const OFFLINE_LIMIT:u64=8*3600;
fn save_session(s:&Session)->R<()>{
 let now=chrono::Utc::now().timestamp();let verified=now.saturating_sub(s.last_verified.elapsed().as_secs() as i64);
 crate::secure::save(&json!({"uid":s.uid,"refresh":s.refresh,"verified":verified,"profile":{"uid":s.uid,"username":s.profile.username,"role":s.profile.role,"display_name":s.profile.display,"email":s.profile.email,"active":true,"permissions":{"view_reports":s.profile.read,"damage_entry":s.profile.entry,"import_sku":s.profile.import,"sync_google":s.profile.sync}}}))
}
fn cached_age(v:&Value,now:i64)->R<u64>{
 let verified=v["verified"].as_i64().ok_or("Thiếu thời gian xác minh")?;
 let age=now.checked_sub(verified).filter(|x|*x>=0&&*x<OFFLINE_LIMIT as i64).ok_or("Phiên offline quá 8 giờ hoặc đồng hồ sai; cần đăng nhập online")?;
 Ok(age as u64)
}
fn load_session()->R<Session>{
 let v=crate::secure::load()?;let age=cached_age(&v,chrono::Utc::now().timestamp())?;
 let uid=string(&v,"uid");let refresh=string(&v,"refresh");if uid.is_empty()||refresh.is_empty(){return Err("Phiên offline không hợp lệ".into())}
 let p=profile(&v["profile"],&uid,&string(&v["profile"],"username"))?;
 Ok(Session{uid,refresh,token:String::new(),profile:p,expires:Instant::now(),last_verified:Instant::now().checked_sub(Duration::from_secs(age)).ok_or("Không xác định được tuổi phiên")?,capability:None,offline:true,remember:true})
}
fn audit(s:&Session,action:&str,details:Value)->R<()>{Queue::open()?.audit_add(&s.uid,action,details)}
fn flush_audit(c:&Client,s:&Session)->R<()>{
 if s.offline{return Ok(())}
 let q=Queue::open()?;
 for event in q.audit_pending(&s.uid)?{
  let r=post(c,json!({"action":"append_audit","id_token":s.token,"payload":event}))?;
  let id=string(&event,"event_id");if r["event_id"]!=id||!(r["stored"]==true||r["duplicate"]==true){return Err("Nhật ký chưa được xác nhận".into())}
  q.audit_ack(&s.uid,&id)?;
 }
 Ok(())
}
fn reauth(c:&Client,s:&Session,password:&str)->R<Value>{
 if password.is_empty(){return Err("Chưa nhập mật khẩu hiện tại".into())}
 let r=post(c,json!({"action":"login_by_username","username":s.profile.username,"password":password}))?;
 if string(&r,"local_id")!=s.uid||string(&r,"id_token").is_empty(){return Err("Không xác minh được tài khoản".into())}
 Ok(r)
}
fn apply_session(s:&mut Session,c:&Client,token:String,refresh:String,expires:u64)->R<()>{
 if token.is_empty()||refresh.is_empty(){return Err("Phiên mới không đầy đủ; cần đăng nhập lại".into())}
 let p=direct_profile(c,&s.uid,&token,&s.profile.username)?;
 s.token=token;s.refresh=refresh;s.profile=p;s.offline=false;s.last_verified=Instant::now();s.expires=Instant::now()+Duration::from_secs(expires.clamp(60,3600).saturating_sub(30));
 if s.remember{save_session(s)?;}Ok(())
}
#[derive(Clone,Default)]
struct UserDraft{old:Option<Value>,username:String,display:String,email:String,active:bool,permissions:[bool;4]}
const PERMS:[(&str,&str);4]=[("damage_entry","Nhập hư hỏng"),("view_reports","Xem danh sách"),("import_sku","Cập nhật SKU"),("sync_google","Đồng bộ Google")];
impl UserDraft{
 fn new()->Self{Self{active:true,..Default::default()}}
 fn edit(v:&Value)->Self{let mut d=Self{old:Some(v.clone()),username:string(v,"username"),display:string(v,"display_name"),email:string(v,"email"),active:enabled(v,"active"),..Default::default()};for (i,(key,_)) in PERMS.iter().enumerate(){d.permissions[i]=enabled(&v["permissions"],key);}d}
 fn validate(&self)->R<Value>{
  let user=self.username.trim();let display=self.display.trim();let email=self.email.trim();
  if user.is_empty()||user.len()>80||user.chars().any(char::is_whitespace)||display.is_empty()||display.chars().count()>120||email.len()>200||email.split_once('@').is_none_or(|(a,b)|a.is_empty()||!b.contains('.')||b.ends_with('.')||b.starts_with('.')){return Err("Tên tài khoản, họ tên hoặc email không hợp lệ".into())}
  let mut perms=serde_json::Map::new();for (i,(key,_)) in PERMS.iter().enumerate(){perms.insert((*key).into(),json!(self.permissions[i]));}
  Ok(json!({"username":user,"display_name":display,"email":email,"role":"user","active":self.active,"permissions":perms}))
 }
}
fn supports_create(c:&Client,s:&mut Session)->R<bool>{
 if let Some((at,yes))=s.capability{if at.elapsed()<Duration::from_secs(if yes{3600}else{120}){return Ok(yes);}}
 let info=post(c,json!({"action":"gateway_info","payload":{}}))?;
 let yes=info["capabilities"].as_array().is_some_and(|a|["rust_create_report_v2","rust_created_at_v2","rust_image_fallback_v2","rust_edit_retry_v2","rust_consistent_pull_v2","rust_base_override_v2","rust_sync_pages_v2"].iter().all(|cap|a.iter().any(|x|x==*cap)));
 s.capability=Some((Instant::now(),yes));Ok(yes)
}
#[derive(Clone)]
struct EditDraft{original:Value,input:Input,operation_id:String,retained:Vec<u64>}
impl EditDraft{
 fn from_report(r:&Value)->Self{let mut input=Input::default();input.sku=string(r,"sku");input.date=string(r,"occurred_date");input.hour=r["hour"].to_string();input.minute=r["minute"].to_string();input.shift=string(r,"shift");input.location=string(r,"location");input.base_override=Some(string(r,"base_unit")).filter(|s|!s.is_empty());input.qty=r["quantity"].as_f64().map(|n|n.to_string()).unwrap_or_default();Self{original:r.clone(),input,operation_id:uuid::Uuid::new_v4().simple().to_string(),retained:r["_images"].as_array().into_iter().flatten().filter_map(|x|x["sequence"].as_u64()).collect()}}
 fn payload(&self)->R<Value>{let mut payload=queue::prepare(self.input.clone())?;let mut plan:Vec<Value>=self.retained.iter().map(|s|{let sha=self.original["_images"].as_array().into_iter().flatten().find(|x|x["sequence"].as_u64()==Some(*s)).map(|x|string(x,"sha256")).unwrap_or_default();json!({"retain_sequence":s,"retain_sha256":sha})}).collect();plan.extend(payload["images"].as_array().ok_or("Thiếu ảnh")?.iter().cloned());if plan.len()>5{return Err("Tối đa 5 ảnh".into())}let r=&mut payload["report"];r["report_id"]=self.original["report_id"].clone();Ok(json!({"report":r,"image_plan":plan,"expected_version":self.original["version"],"operation_id":self.operation_id}))}
}
fn may_edit(p:&Profile,r:&Value)->bool{p.read&&(business(p)||!string(r,"created_by").is_empty()&&string(r,"created_by").eq_ignore_ascii_case(&p.username))}
struct Page{changes:Vec<Value>,cursor:u64,more:bool,sku_source:Value}
struct ExportPlan{id:String,word:bool,rows:Vec<Value>,local:bool,warning:String,choices:Vec<Value>}
impl ExportPlan{fn meta(&self)->Value{json!({"id":self.id,"word":self.word,"local":self.local,"warning":self.warning,"dates":self.choices})}}
// Fetch report deltas on explicit export request, commit all pages together.
// No SKU download, no local outbox write, no photo download at this stage.
fn pull_export_reports(cache:&mut crate::cache::Cache,uid:&str,mut fetch:impl FnMut(u64)->R<Page>)->R<(u64,Vec<Value>)>{
 let (initial,_,_)=cache.report_snapshot(uid)?;let mut cursor=initial;let mut changes=Vec::new();let started=Instant::now();
 for _ in 0..200{if started.elapsed()>Duration::from_secs(90){return Err("NETWORK_UNAVAILABLE: Tải dữ liệu xuất quá thời gian".into())}let page=fetch(cursor)?;cursor=page.cursor;changes.extend(page.changes);if changes.len()>100000{return Err("Dữ liệu xuất vượt giới hạn".into())}if !page.more{cache.apply(uid,false,initial,cursor,false,&changes)?;let (stored,complete,rows)=cache.report_snapshot(uid)?;if !complete||stored!=cursor{return Err("Chưa xác nhận đủ dữ liệu xuất".into())}return Ok((stored,rows.into_values().collect()));}}
 Err("Chưa tải hết dữ liệu xuất; thử lại".into())
}
fn pull_export_uncached(mut fetch:impl FnMut(u64)->R<Page>)->R<(u64,Vec<Value>)>{let mut cursor=0;let mut rows=BTreeMap::<String,Value>::new();let started=Instant::now();for _ in 0..200{if started.elapsed()>Duration::from_secs(90){return Err("NETWORK_UNAVAILABLE: Tải dữ liệu xuất quá thời gian".into())}let page=fetch(cursor)?;cursor=page.cursor;for c in page.changes{let id=c["report"]["report_id"].as_str().ok_or("Thiếu ID phiếu")?.to_owned();if c["deleted"]==true{rows.remove(&id);}else{let mut r=c["report"].clone();r["_images"]=c["images"].clone();rows.insert(id,r);}}if rows.len()>100000{return Err("Dữ liệu xuất vượt giới hạn".into())}if !page.more{return Ok((cursor,rows.into_values().collect()))}}Err("Chưa tải hết dữ liệu xuất".into())}
fn parse_page(v:&Value,after:u64)->R<Page>{
 let rows=v["changes"].as_array().ok_or("Thiếu danh sách thay đổi")?;
 let more=enabled(v,"has_more");
 let mut cursor=after;
 for r in rows{
  let seq=r["change_seq"].as_u64().ok_or("Thiếu change_seq")?;
  if seq<=cursor{return Err("change_seq không tăng; dừng để tránh bỏ sót".into());}
  cursor=seq;
 }
 if more&&cursor==after{return Err("Trang rỗng nhưng vẫn còn dữ liệu".into());}
 // Never advance to latest_seq on an empty/short page: server may have concurrently appended a record.
 Ok(Page{changes:rows.clone(),cursor,more,sku_source:Value::Null})
}
// Read-only online work is separate from the serial mutation worker. All
// network results are committed to SQLite before being offered to the UI.
enum ReadKind{Local,Data{products:bool,reports:bool,trash:bool,audit:bool},Logs,FullPlan,FullExecute(crate::full_sync::Plan,std::sync::Arc<std::sync::atomic::AtomicBool>,std::sync::Arc<std::sync::atomic::AtomicU64>),FullAuto}
struct ReadRequest{uid:String,kind:ReadKind,owner:bool,automatic:bool}
#[derive(Default)]
struct ReadUpdate{products:Option<(u64,Page)>,reports:Option<(u64,Page)>,snapshot:Option<crate::cache::Snapshot>,trash:Option<Value>,audit_changed:bool,audit_more:bool,log_changed:bool,log_more:bool,owner:Option<bool>,full_plan:Option<crate::full_sync::Plan>,full_finished:Option<Value>,image_more:bool,reconciled:bool}
fn read_one(c:Option<&Client>,request:&ReadRequest)->R<ReadUpdate>{
 let uid=&request.uid;let mut archive=crate::local_store::Archive::open()?;let mut out=ReadUpdate::default();
 if matches!(&request.kind,ReadKind::Local){
  out.snapshot=Some(crate::cache::Cache::open()?.snapshot(uid,true)?);
  out.trash=archive.trash(uid)?.or(crate::cache::Cache::open()?.view_page(uid,"trash",1)?);
  out.audit_changed=request.owner;out.log_changed=request.owner;return Ok(out)
 }
 let c=c.ok_or("NETWORK_UNAVAILABLE: Không có kết nối đồng bộ")?;
 let id=crate::device::identity()?;if id.id!=*uid{return Err("AUTH_REVOKED: ID máy đã thay đổi".into())}
 match &request.kind{
  ReadKind::Local=>unreachable!(),
  ReadKind::Data{products,reports,trash,audit}=>{
   let mut cache=crate::cache::Cache::open()?;
   let days=cache.report_days(uid)?;
   let pc=if *products{Some(cache.position(uid,0)?.0)}else{None};
   let rc=if *reports{Some(cache.position(uid,1)?.0)}else{None};
   let old_audit=if *audit&&request.owner{Some(archive.audit_cursor(uid)?)}else{None};
   let old_trash=if *trash{archive.trash(uid)?}else{None};let usage=if old_audit.is_some(){archive.usage(uid)?}else{None};
   let v=post(c,id.envelope("local_sync_v218",json!({"products_after":pc,"reports_after":rc,"delta_v224":true,"report_days":days,"report_known":if let Some(after)=rc{cache.report_known(uid,after)?}else{Value::Null},"trash":if *trash{Some(json!({"if_version":old_trash.as_ref().and_then(|x|x["version"].as_str())}))}else{None},"audit":old_audit,"usage":{"if_version":usage.as_ref().and_then(|x|x["version"].as_str())}})))?;
   if days!=0&&v["report_days"].as_u64()!=Some(u64::from(days)){return Err("Gateway chưa hỗ trợ phạm vi đồng bộ".into())}
   let owner=v["ever_owner"].as_bool().ok_or("Gateway chưa hỗ trợ local-first")?;out.owner=Some(owner);
   if id.business_approval_age().map_or(true,|n|n>=300){id.refresh_approved()?;}
   if let Some(after)=pc{let mut page=parse_page(&v["products"],after)?;page.sku_source=v["sku_source"].clone();out.products=Some((after,page));}
   if let Some(after)=rc{out.reports=Some((after,parse_page(&v["reports"],after)?));}
   let mut pages=Vec::new();
   if let Some((after,p))=&out.products{pages.push((true,*after,p.cursor,p.more,p.changes.as_slice()));}
   if let Some((after,p))=&out.reports{pages.push((false,*after,p.cursor,p.more,p.changes.as_slice()));}
   if !pages.is_empty(){
    let _guard=CACHE_WRITE_LOCK.lock().map_err(|_|"Khóa cache lỗi")?;
    if let Err(e)=cache.apply_pages(uid,&pages){
     // A foreground export or explicit source refresh may have advanced the
     // durable cursor while this HTTP request was in flight. Never overwrite it.
     if !e.contains("Cache đã đổi"){return Err(e)}
     out.snapshot=Some(cache.snapshot(uid,true)?);
     out.products=None;out.reports=None;
    }
   }
   if *trash&&!v["trash"].is_null()&&archive.apply_trash(uid,&v["trash"])?{out.trash=Some(v["trash"].clone());}
   if let Some(prior)=old_audit.as_ref(){if owner&&!v["audit"].is_null(){out.audit_changed=archive.apply_audit(uid,prior,&v["audit"])?;out.audit_more=v["audit"]["has_more"]==true;if !v["usage"].is_null(){archive.apply_usage(uid,&v["usage"])?;}}}
  }
  ReadKind::Logs=>{
   if !request.owner{return Err("OWNER_HISTORY_REQUIRED".into())}
   let prior=archive.log_cursor(uid)?;
   let v=post(c,id.envelope("log_page_v218",json!({"since":prior["since"],"cursor":prior["cursor"],"known":archive.log_versions(uid)?})))?;
   out.log_changed=archive.apply_logs(uid,&prior,&v)?;out.log_more=v["has_more"]==true||v["restart"]==true;
  }
  ReadKind::FullPlan=>{crate::full_sync::bootstrap_phase(uid,"planning",None)?;let plan=crate::full_sync::preflight(c,&id,uid)?;crate::full_sync::bootstrap_phase(uid,"metadata",Some(&plan))?;out.full_plan=Some(plan);}
  ReadKind::FullAuto=>{out.image_more=crate::full_sync::auto_batch(c,&id,uid)?;}
  ReadKind::FullExecute(approved,cancel,progress)=>{
   use std::sync::atomic::Ordering;
   let check=||if cancel.load(Ordering::Relaxed){Err("Đã dừng đồng bộ; các dữ liệu đã tải được giữ lại".to_owned())}else{Ok(())};
   check()?;let plan=if request.automatic{approved.clone()}else{crate::full_sync::preflight(c,&id,uid)?};
   if plan.total>approved.total||plan.meta["missing_remote"].as_u64().unwrap_or(0)>approved.meta["missing_remote"].as_u64().unwrap_or(0)||plan.meta["owner"]!=approved.meta["owner"]{out.full_plan=Some(plan);return Ok(out)}
   plan.check_disk()?;crate::full_sync::pin(uid)?;crate::full_sync::incomplete(uid)?;crate::full_sync::bootstrap_phase(uid,"data",Some(&plan))?;
   let owner=plan.meta["owner"]==true;
   let(mut products,mut reports,mut trash,mut audit)=(true,true,true,owner);
   for _ in 0..1000{
    check()?;if !(products||reports||trash||audit){break}
    let req=ReadRequest{uid:uid.clone(),owner,automatic:request.automatic,kind:ReadKind::Data{products,reports,trash,audit}};
    let u=read_one(Some(c),&req)?;
    if owner&&u.owner!=Some(true){return Err("OWNER_HISTORY_REQUIRED".into())}
    if products{products=u.products.as_ref().is_some_and(|(_,p)|p.more)||!crate::cache::Cache::open()?.position(uid,0)?.1;}
    if reports{reports=u.reports.as_ref().is_some_and(|(_,p)|p.more)||!crate::cache::Cache::open()?.position(uid,1)?.1;}
    trash=false;audit=owner&&u.audit_more;out.audit_changed|=u.audit_changed;out.owner=u.owner;
   }
   if products||reports||trash||audit{return Err("Chưa tải hết dữ liệu; thử lại để tiếp tục".into())}
   if owner{
    crate::full_sync::bootstrap_phase(uid,"logs",None)?;let mut more=true;
    for _ in 0..1000{check()?;if !more{break}let req=ReadRequest{uid:uid.clone(),owner:true,automatic:request.automatic,kind:ReadKind::Logs};let u=read_one(Some(c),&req)?;more=u.log_more;out.log_changed|=u.log_changed;}
    if more{return Err("Chưa tải hết nhật ký; thử lại để tiếp tục".into())}
   }
   crate::full_sync::bootstrap_phase(uid,"images",None)?;let mut downloaded=0u64;
   if plan.meta["image_batch_v227"]==true{
    for batch in crate::full_sync::batches(&plan.missing)?{check()?;
     let count=crate::full_sync::download_batch(c,&id,uid,&batch)?;
     downloaded+=count;progress.fetch_add(batch.len() as u64,Ordering::Relaxed);
    }
   }else{for im in &plan.missing{check()?;if crate::full_sync::download(c,&id,uid,im)?{downloaded+=1}progress.fetch_add(1,Ordering::Relaxed);}}
   check()?;
   // Verify source again after committing pages and image bodies; no success marker for a missing/changed source or a new delta.
   crate::full_sync::bootstrap_phase(uid,"reconcile",None)?;let final_plan=crate::full_sync::preflight(c,&id,uid)?;check()?;
   let remote_missing=final_plan.meta["missing_remote"].as_u64().unwrap_or(1);
   if remote_missing>0||!final_plan.missing.is_empty()||final_plan.meta["data_count"].as_u64().unwrap_or(1)>0||final_plan.meta["log_count"].as_u64().unwrap_or(1)>0||final_plan.meta["owner"]!=plan.meta["owner"]{return Err(format!("Đồng bộ chưa hoàn tất: {remote_missing} ảnh nguồn thiếu hoặc có dữ liệu thay đổi; đã giữ dữ liệu local"))}
   out.reconciled=crate::full_sync::reconcile_source(c,&id,uid,&final_plan.meta["report_state"],cancel)?;
   crate::full_sync::enable(uid,final_plan.meta["image_batch_v227"]==true)?;crate::full_sync::bootstrap_phase(uid,"complete",Some(&final_plan))?;
   out.snapshot=Some(crate::cache::Cache::open()?.snapshot(uid,true)?);
   out.trash=crate::local_store::Archive::open()?.trash(uid)?;
   out.audit_changed|=owner;out.log_changed|=owner;out.full_finished=Some(json!({"downloaded":downloaded,"missing_remote":remote_missing,"total":plan.meta["images_total"]}));
  }
 }
 Ok(out)
}
fn read_worker(rx:mpsc::Receiver<ReadRequest>,tx:mpsc::Sender<(ReadRequest,R<ReadUpdate>)>,ctx:egui::Context){
 let mut client_result:Option<R<Client>>=None;
 while let Ok(req)=rx.recv(){
  automatic_context(req.automatic);if req.automatic&&matches!(&req.kind,ReadKind::FullPlan|ReadKind::FullExecute(..)){set_request_class(RequestClass::Bootstrap);}
  let result=if matches!(&req.kind,ReadKind::Local){read_one(None,&req)}else{
   if client_result.as_ref().is_none_or(|v|v.is_err()){client_result=Some(client());}
   match client_result.as_ref(){Some(Ok(c))=>read_one(Some(c),&req),_=>Err("NETWORK_UNAVAILABLE: Không thể tạo kết nối nền".into())}
  };
  if result.is_err()&&matches!(&req.kind,ReadKind::FullPlan|ReadKind::FullExecute(..)){let paused=matches!(&req.kind,ReadKind::FullExecute(_,cancel,_) if cancel.load(Ordering::Relaxed));let _=crate::full_sync::bootstrap_phase(&req.uid,if paused{"paused"}else{"error"},None);}
  if tx.send((req,result)).is_err(){break}ctx.request_repaint();
 }
}
fn save_local_report(uid:&str,username:&str,input:Input)->R<(Vec<Pending>,String)>{
 if input.paths.is_empty(){return Err("Cần tối thiểu 1 ảnh hiện trạng".into())}
 let q=Queue::open()?;let paths=input.paths.clone();let mut p=queue::prepare(input)?;
 let product=crate::cache::Cache::open()?.product(uid,p["report"]["sku"].as_str().unwrap_or(""))?;
 p["report"]["product_name"]=product["product_name"].clone();
 p["report"]["base_unit"]=p["report"]["base_override"].as_str().map(|s|json!(s)).unwrap_or_else(||product["base_unit"].clone());
 p["report"]["created_by"]=json!(username);
 queue::preserve_originals(uid,p["report"]["report_id"].as_str().ok_or("Thiếu ID")?,&paths,p["images"].as_array().ok_or("Thiếu ảnh")?)?;
 let id=q.save(uid,&p)?;Ok((q.list(uid)?,format!("Đã lưu local: {id}. Chưa gửi Google.")))
}
enum Job{Automatic(Box<Job>),DeviceConnect,DeviceOpenLocal,Trash(u64),Restore(Value),Login(String,String,bool),LoginCached,ResumeOnline(bool),Reconnect,Pull(bool,u64),PullBoth(u64,u64),RefreshSource(u64),Logout,QueueList,Save(Input),Send(String),SyncPending,PrepareExport(bool),Export(bool,std::path::PathBuf,Vec<Value>,String,String,String,bool),Import(std::path::PathBuf,BTreeMap<String,Value>),CommitCatalog(crate::import::Preview,Vec<Value>,String),Edit(EditDraft),ResetPassword(String),AdminRead(bool,Option<u64>),Delete(Value,String),DeleteMany(Vec<Value>,String),Account(u8,String,String),SaveUser(UserDraft,String),FlushAudit,EditList,RetryEdit(String),ArchiveEdit(String),ViewImage(Value),MigrateLegacy,DeleteAudit(String,String,String),SaveLocalSku(crate::import::Preview,Vec<Value>),ReadLocalSku,ApproveSku(Value),RebaseEdit(String,Value),SaveImage(Value,std::path::PathBuf),SyncEdits,Logs(bool),OpenLogs,Usage(bool)}
enum Event{Progress(String),CachedTrash(Vec<Value>,Option<u64>,u64),DevicePending(String),ConnectionLost(String),Trash(Vec<Value>,Option<u64>,u64),Permissions(Profile),Login(Profile,crate::cache::Snapshot,bool),Reconnected(Profile,crate::cache::Snapshot),SessionInvalid(String),Page(bool,Page),Pages(Page,Page),Logout,Error(String),Queue(Vec<Pending>,String),ExportPrepared(ExportPlan,Option<u64>),Exported(String),ImportPreview(crate::import::Preview),CatalogCommitted(String),Edited(String),AdminData(bool,Vec<Value>,Option<u64>),ResetSent,Deleted(String),AccountChanged(String),UserSaved(String),AuditFlushed,EditQueue(Vec<(String,Value,String,String)>,String,bool),ImageReady(egui::ColorImage,String),AuditDeleted(String),LocalSkuSaved(Vec<Value>,String),LogStatus(String),UsageReady(Value,String)}
fn sync_one(c:&Client,s:&mut Session,q:&Queue,id:&str)->R<String>{
 let payload=q.payload(&s.uid,id)?;if !supports_create(c,s)?{return Err("Gateway chưa hỗ trợ ghi Rust v2; phiếu vẫn ở local.".into());}
 match post(c,json!({"action":"rust_create_report_v2","id_token":s.token,"payload":payload})){
 Ok(r)=>match queue::validate_receipt(&payload,&r){Ok(status)=>{q.mark(&s.uid,id,status,"",&r)?;Ok(format!("Kết quả: {status}"))}Err(e)=>{q.mark(&s.uid,id,"ERROR",&e,&Value::Null)?;Err(e)}},
 Err(e)=>{q.mark(&s.uid,id,"ERROR",&e,&Value::Null)?;Err(e)}}
}
fn sync_edit(c:&Client,s:&mut Session,q:&Queue,op:&str)->R<String>{
 if !supports_create(c,s)?{return Err("Gateway chưa đủ capability Rust v2; chỉnh sửa được giữ local.".into())}
 let payload=q.edit_payload(&s.uid,op)?;
 let result=post(c,json!({"action":"rust_edit_report_v2","id_token":s.token,"payload":payload}));
 let r=match result{Ok(r)=>r,Err(e)=>{q.edit_mark(&s.uid,op,"ERROR",&e)?;return Err(e)}};
 if r["conflict"]==true||r["duplicate"]==true{let msg="Phiếu đã thay đổi, bị xóa hoặc trùng. Không tự ghi đè.";q.edit_mark(&s.uid,op,"CONFLICT",msg)?;return Ok(msg.into())}
 if r["report_id"]!=payload["report"]["report_id"]||r["version"].as_u64().unwrap_or(0)==0||r["audit_pending"]==true{let msg="Chưa xác nhận đủ dữ liệu và nhật ký; giữ thao tác để thử lại.";q.edit_mark(&s.uid,op,"ERROR",msg)?;return Ok(msg.into())}
 q.edit_mark(&s.uid,op,"SYNCED","")?;Ok("Đã lưu chỉnh sửa và xác nhận nhật ký. Tải lại lịch sử.".into())
}
fn cached_image(c:Option<&Client>,s:&Session,im:&Value,local_only:bool)->R<Vec<u8>>{
 use base64::Engine;use sha2::{Digest,Sha256};
 let id=string(im,"file_id");if id.is_empty()||!id.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){return Err("ID ảnh không hợp lệ".into())}
 if let Some(bytes)=crate::full_sync::cached(&s.uid,im)?{return Ok(bytes)}
 if s.offline||local_only{return Err("Ảnh chưa có trong cache local; cần kết nối mạng".into())}
 let c=c.ok_or("Không có kết nối tải ảnh")?;let r=post(c,json!({"action":"get_image","id_token":s.token,"payload":{"file_id":id}}))?;
 if r["file_id"]!=id{return Err("ID ảnh phản hồi sai".into())}
 let text=r["data_base64"].as_str().ok_or("Thiếu dữ liệu ảnh")?;if text.len()>50*1024*1024{return Err("Ảnh vượt giới hạn".into())}
 let bytes=base64::engine::general_purpose::STANDARD.decode(text).map_err(|_|"Dữ liệu ảnh sai")?;
 let hash=string(im,"sha256").to_lowercase();let good_hash=hash.len()==64&&hash.bytes().all(|b|b.is_ascii_hexdigit());
 if good_hash&&format!("{:x}",Sha256::digest(&bytes))!=hash{return Err("SHA-256 ảnh không khớp".into())}
 if crate::full_sync::save(&s.uid,im,&bytes,r["modified"].as_u64()).is_ok(){let dir=crate::storage::path("image-cache")?.join(&s.uid);let p=dir.join(format!("{:x}.img",Sha256::digest(&bytes)));trim_image_cache(&dir,&p);}
 Ok(bytes)
}
fn trim_image_cache(dir:&std::path::Path,keep:&std::path::Path){
 if crate::full_sync::pinned_dir(dir){return}
 const CAP:u64=256*1024*1024;
 let Ok(entries)=std::fs::read_dir(dir)else{return};let mut files=Vec::new();let mut total=0u64;
 for entry in entries.flatten(){let p=entry.path();let name=p.file_stem().and_then(|x|x.to_str()).unwrap_or("");if p.extension().and_then(|x|x.to_str())!=Some("img")||name.len()!=64||!name.bytes().all(|x|x.is_ascii_hexdigit()){continue}if let Ok(m)=entry.metadata(){if m.is_file(){total=total.saturating_add(m.len());if p.as_path()!=keep{files.push((m.modified().unwrap_or(std::time::UNIX_EPOCH),p,m.len()));}}}}
 files.sort_by_key(|x|x.0);for (_,p,n) in files{if total<=CAP{break}if std::fs::remove_file(p).is_ok(){total=total.saturating_sub(n);}}
}
fn view_trash(v:&Value)->R<(Vec<Value>,Option<u64>,u64)>{
 let rows=v["rows"].as_array().ok_or("Thiếu danh sách phiếu đã xóa")?.clone();
 let next=if v["has_more"]==true{Some(v["next_after_row"].as_u64().ok_or("Cursor sai")?)}else{None};
 Ok((rows,next,v["retention_days"].as_u64().unwrap_or(30)))
}
fn view_history(v:&Value)->R<(Vec<Value>,Option<u64>)>{
 let rows=v["entries"].as_array().ok_or("Thiếu lịch sử")?.clone();
 let next=if v["has_more"]==true{Some(v["next_before_server_time"].as_u64().ok_or("Thiếu cursor nhật ký")?)}else{None};Ok((rows,next))
}
fn combine_audit_delta(old:&Value,new:&Value)->R<Value>{
 if new["delta"]!=true{return Ok(new.clone())}
 let mut rows=new["entries"].as_array().ok_or("Thiếu lịch sử mới")?.clone();
 rows.extend(old["entries"].as_array().ok_or("Thiếu lịch sử local")?.iter().cloned());
 let mut seen=std::collections::BTreeSet::new();rows.retain(|r|seen.insert(string(r,"event_id")));rows.truncate(100);
 let total=new["total_rows"].as_u64().ok_or("Thiếu số dòng lịch sử")?;let more=total>rows.len() as u64;
 let next=if more{rows.last().and_then(|r|r["server_time"].as_u64()).map(|n|json!(n)).unwrap_or(Value::Null)}else{Value::Null};
 Ok(json!({"entries":rows,"has_more":more,"next_before_server_time":next,"version":new["version"],"generation":new["generation"],"last_row":new["last_row"],"total_rows":total}))
}
fn run_worker(rx:mpsc::Receiver<Job>,tx:mpsc::Sender<Event>,ctx:egui::Context){
 let mut session:Option<Session>=None;
 let mut gas:R<Client>=Err("Chưa tạo HTTP client".into());
 let mut direct:R<Client>=Err("Chưa tạo HTTP client".into());
 while let Ok(job)=rx.recv(){
  let (job,is_auto)=match job{Job::Automatic(j)=>(*j,true),j=>(j,false)};automatic_context(is_auto);if is_auto&&matches!(&job,Job::SyncPending|Job::SyncEdits){set_request_class(RequestClass::Upload);}
  let local_only=matches!(&job,Job::DeviceOpenLocal|Job::LoginCached|Job::QueueList|Job::Save(..)|Job::EditList|Job::ArchiveEdit(..)|Job::ReadLocalSku|Job::MigrateLegacy|Job::OpenLogs|Job::Logs(false))||session.as_ref().is_some_and(|s|s.profile.role=="device"&&(matches!(&job,Job::Edit(..))||s.offline&&matches!(&job,Job::ViewImage(..)|Job::SaveImage(..)|Job::PrepareExport(..)|Job::Export(..))));
  if !local_only&&(gas.is_err()||direct.is_err()){gas=client();direct=gas.clone();}
  let started=Instant::now();let operation=match &job{Job::Login(..)=>"LOGIN",Job::LoginCached=>"OFFLINE_LOGIN",Job::Logout=>"LOGOUT",Job::Save(..)=>"SAVE_LOCAL",Job::SyncPending|Job::Send(..)=>"SYNC_REPORT",Job::Pull(..)=>"PULL_CHANGES",Job::Edit(..)|Job::SyncEdits|Job::RetryEdit(..)=>"EDIT_REPORT",Job::PrepareExport(..)|Job::Export(..)=>"EXPORT",Job::Import(..)|Job::CommitCatalog(..)=>"SKU_IMPORT",_=>"OPERATION"};let prior_uid=session.as_ref().map(|s|s.uid.clone());
  let result: R<Event>=(|| {if !matches!(&job,Job::Login(..)|Job::LoginCached|Job::ResumeOnline(..)|Job::Logout|Job::Reconnect|Job::ResetPassword(..)){if let Some(s)=session.as_ref(){if s.offline&&s.profile.role!="device"&&s.last_verified.elapsed()>=Duration::from_secs(OFFLINE_LIMIT){return Err("AUTH_REVOKED: Phiên offline đã hết hạn; dữ liệu đã lưu vẫn được giữ".into());}}}match job{
   Job::Automatic(_)=>unreachable!(),
   kind @ (Job::DeviceConnect|Job::DeviceOpenLocal)=>{
    let id=crate::device::identity()?;
    let (offline,age)=if matches!(kind,Job::DeviceOpenLocal){(true,id.business_approval_age()?)}else{let outcome=gas.as_ref().map_err(|_|"NETWORK_UNAVAILABLE: Không có tuyến kết nối Gateway".to_owned()).and_then(|c|crate::device::status(c,&id,"enroll"));match outcome{
     Ok(r) if r["device_id"]==id.id&&r["status"]=="approved"=>{id.remember_approved()?;(false,0)},
     Ok(r) if r["device_id"]==id.id&&r["status"]=="pending"=>{id.forget_approval();session=None;return Ok(Event::DevicePending(format!("{} — chờ OWNER duyệt một lần",id.id)))},
     Ok(_)=>{id.forget_approval();return Err("AUTH_REVOKED: Máy không được duyệt".into())},
     Err(e) if e.starts_with("NETWORK_UNAVAILABLE:")||e.starts_with("QUOTA_BACKOFF:")=>{let age=id.business_approval_age().map_err(|_|e)?;(true,age)},
     Err(e)=>{if e.starts_with("AUTH_REVOKED:"){id.forget_approval();}return Err(e)}
    }};
    if offline{crate::device::set_ever_owner(age<OFFLINE_LIMIT&&crate::device::load_owner_lease().ok().flatten().is_some());}
    let p=device_profile(&id.id);let snapshot=crate::cache::Cache::open()?.snapshot(&id.id,true)?;
    let s=Session{uid:id.id.clone(),token:id.token(),refresh:String::new(),profile:p.clone(),expires:Instant::now(),last_verified:Instant::now().checked_sub(Duration::from_secs(age.min(300))).unwrap_or_else(Instant::now),capability:None,offline,remember:false};
    audit(&s,"DEVICE_SESSION_OPEN",json!({"offline":offline}))?;
    let p=visible(&s);session=Some(s);Ok(Event::Login(p,snapshot,offline))
   }
   Job::Trash(after)=>{
    let s=session.as_mut().ok_or("Máy chưa được duyệt")?;
    let cache=crate::cache::Cache::open()?;let old=cache.view_page(&s.uid,"trash",after).ok().flatten();
    if let Some(old)=old.as_ref(){if let Ok((rows,next,days))=view_trash(old){let _=tx.send(Event::CachedTrash(rows,next,days));ctx.request_repaint();}}
    if s.offline{return Err("Đang offline; thùng rác hiển thị dữ liệu local nếu đã tải".into())}
    fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    let c=gas.as_ref().map_err(Clone::clone)?;
    let r=post(c,json!({"action":"trash_view_v217","id_token":s.token,"payload":{"after_row":after,"if_version":old.as_ref().and_then(|x|x["version"].as_str())}}))?;
    let unchanged=r["not_modified"]==true;let r=if unchanged{old.ok_or("Thiếu cache thùng rác")?}else{r};
    let (rows,next,days)=view_trash(&r)?;if !unchanged{let _=cache.put_view_page(&s.uid,"trash",after,&r);}Ok(Event::Trash(rows,next,days))
   }
   Job::Restore(r)=>{
    let s=session.as_mut().ok_or("Máy chưa được duyệt")?;if s.offline{return Err("Cần Internet để khôi phục".into())}
    let result=post(gas.as_ref().map_err(Clone::clone)?,json!({"action":"restore","id_token":s.token,"payload":{"report_id":r["report_id"],"expected_version":r["version"],"operation_id":crate::device::report_operation_id(&s.uid,"restore",&r["report_id"],&r["version"]),"confirmed":true}}))?;
    if result["restored"]!=true||result["conflict"]==true{return Err("Phiếu đã thay đổi hoặc trùng dữ liệu; tải lại thùng rác".into())}
    Ok(Event::Deleted("Đã khôi phục phiếu, giữ lịch sử thao tác".into()))
   }
   Job::Logout=>{if let Some(s)=session.as_ref(){let _=audit(s,"LOGOUT",json!({}));if let Ok(c)=gas.as_ref(){let _=flush_audit(c,s);}}session=None;crate::secure::clear()?;Ok(Event::Logout)}
   Job::Login(user,password,remember)=>{
    session=None;
    let c=gas.as_ref().map_err(Clone::clone)?;
    let j=post(c,json!({"action":"login_by_username","username":user,"password":password}))?;
    let uid=string(&j,"local_id");let token=string(&j,"id_token");let refresh=string(&j,"refresh_token");
    if uid.is_empty()||token.is_empty()||refresh.is_empty(){return Err("Gateway không trả phiên hợp lệ".into());}
    let p=direct_profile(direct.as_ref().map_err(Clone::clone)?,&uid,&token,&user)?;
    let expires=j["expires_in"].as_u64().or_else(||j["expires_in"].as_str().and_then(|x|x.parse().ok())).unwrap_or(3600).clamp(60,3600);
    session=Some(Session{uid,token,refresh,profile:p.clone(),expires:Instant::now()+Duration::from_secs(expires.saturating_sub(30)),last_verified:Instant::now(),capability:None,offline:false,remember});
    let snapshot=crate::cache::Cache::open()?.snapshot(&session.as_ref().unwrap().uid,p.read)?;
    if remember{save_session(session.as_ref().unwrap())?;}else{crate::secure::clear()?;}
    audit(session.as_ref().unwrap(),"LOGIN_SUCCESS",json!({}))?;
    Ok(Event::Login(p,snapshot,false))
   }
   Job::ResumeOnline(allow_offline)=>{
    let mut s=load_session()?;
    match fresh(direct.as_ref().map_err(Clone::clone)?,&mut s,true){
     Ok(())=>{},
     Err(e) if e.starts_with("AUTH_REVOKED:")=>return Err(e),
     Err(e) if !allow_offline=>return Err(e),
     Err(_)=>{s.offline=true;}
    }
    let offline=s.offline;let p=visible(&s);let snapshot=crate::cache::Cache::open()?.snapshot(&s.uid,p.read)?;
    audit(&s,if offline{"LOGIN_OFFLINE"}else{"LOGIN_RESUME"},json!({}))?;session=Some(s);Ok(Event::Login(p,snapshot,offline))
   }
   Job::LoginCached=>{
    let s=load_session()?;let p=visible(&s);let snapshot=crate::cache::Cache::open()?.snapshot(&s.uid,p.read)?;audit(&s,"LOGIN_OFFLINE",json!({}))?;session=Some(s);Ok(Event::Login(p,snapshot,true))
   }
   Job::Reconnect=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;
    if crate::device::is_token(&s.token){s.offline=true;}
    fresh(direct.as_ref().map_err(|_|"NETWORK_UNAVAILABLE: Không có tuyến kết nối Gateway".to_owned())?,s,true)?;
    let snapshot=crate::cache::Cache::open()?.snapshot(&s.uid,s.profile.read)?;
    Ok(Event::Reconnected(s.profile.clone(),snapshot))
   }
   Job::QueueList=>{let s=session.as_ref().ok_or("Chưa đăng nhập")?;Ok(Event::Queue(Queue::open()?.list(&s.uid)?,"Đã tải hàng đợi local".into()))}
   Job::Save(input)=>{
    if input.paths.is_empty(){return Err("Cần tối thiểu 1 ảnh hiện trạng".into())}
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;
    if !s.profile.entry{return Err("Không có quyền nhập".into())}
    if s.profile.role=="device"{crate::device::identity()?.business_approval_age()?;}else if s.last_verified.elapsed()>=Duration::from_secs(OFFLINE_LIMIT){return Err("Phiên local quá 8 giờ; xác minh lại online. Nội dung form được giữ.".into())}
    let (rows,msg)=save_local_report(&s.uid,&s.profile.username,input)?;Ok(Event::Queue(rows,msg))
   }
   Job::Send(id)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Kết nối lại trước khi gửi Google".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;if !s.profile.entry{return Err("Không có quyền nhập".into());}
    let q=Queue::open()?;let msg=match sync_one(gas.as_ref().map_err(Clone::clone)?,s,&q,&id){Ok(m)=>m,Err(e) if e.starts_with("NETWORK_UNAVAILABLE:")||e.starts_with("AUTH_REVOKED:")||e.starts_with("QUOTA_BACKOFF:")||e.starts_with("SYNC_PAUSED:")||e.starts_with("AUTO_COOLDOWN:")=>return Err(e),Err(e)=>e};Ok(Event::Queue(q.list(&s.uid)?,msg))
   }
   Job::SyncPending=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Kết nối lại trước khi đồng bộ".into())}if !s.profile.entry{return Err("Không có quyền nhập".into());}let q=Queue::open()?;let ids=q.pending_ids(&s.uid)?;
    if ids.is_empty(){return Ok(Event::Queue(q.list(&s.uid)?,"Không còn phiếu chờ".into()));}
    fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;if !s.profile.entry{return Err("Quyền nhập đã thay đổi".into());}
    let c=gas.as_ref().map_err(Clone::clone)?;let mut done=0;
    for id in ids.into_iter().take(if automatic_job(){8}else{usize::MAX}){network_gate()?;match sync_one(c,s,&q,&id){Ok(_)=>done+=1,Err(e) if e.starts_with("NETWORK_UNAVAILABLE:")||e.starts_with("AUTH_REVOKED:")||e.starts_with("QUOTA_BACKOFF:")||e.starts_with("SYNC_PAUSED:")||e.starts_with("AUTO_COOLDOWN:")=>return Err(e),Err(e)=>return Ok(Event::Queue(q.list(&s.uid)?,format!("Đã xử lý {done} phiếu. Dừng retry: {e}")))}}
    Ok(Event::Queue(q.list(&s.uid)?,format!("Đã xử lý {done} phiếu chờ")))
   }
   Job::ResetPassword(user)=>{
    if user.trim().is_empty(){return Err("Nhập tên tài khoản".into())}
    post(gas.as_ref().map_err(Clone::clone)?,json!({"action":"password_reset_by_username","username":user}))?;
    Ok(Event::ResetSent)
   }
   Job::AdminRead(audit,before)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !business(&s.profile)||!audit{return Err("Không có quyền quản lý tài khoản".into())}
    if audit{
     if !crate::device::ever_owner()||s.offline{return Err("Máy chưa xác minh quyền lịch sử online".into())}
     let cache=crate::cache::Cache::open()?;let key=before.unwrap_or(0);let old=cache.view_page(&s.uid,"audit",key).ok().flatten();
     let reply=post(gas.as_ref().map_err(Clone::clone)?,json!({"action":"audit_view_v217","id_token":s.token,"payload":{"limit":100,"before_server_time_exclusive":before,"if_version":old.as_ref().and_then(|x|x["version"].as_str()),"generation":old.as_ref().and_then(|x|x["generation"].as_str()),"last_row":old.as_ref().and_then(|x|x["last_row"].as_u64())}}));
     let r=match reply{Ok(r)=>r,Err(e)=>{if e.contains("OWNER_HISTORY_REQUIRED"){crate::device::set_ever_owner(false);}return Err(e)}};
     let unchanged=r["not_modified"]==true;let r=if unchanged{old.ok_or("Thiếu cache lịch sử")?}else if r["delta"]==true{combine_audit_delta(old.as_ref().ok_or("Thiếu cache lịch sử")?,&r)?}else{r};
     let (entries,next)=view_history(&r)?;if !unchanged{let _=cache.put_view_page(&s.uid,"audit",key,&r);}Ok(Event::AdminData(true,entries,next))
    }else{
     let response=direct.as_ref().map_err(Clone::clone)?.get(format!("{RTDB}/users.json")).query(&[("auth",s.token.as_str())]).send().map_err(|_|"Không đọc được tài khoản")?;
     if !response.status().is_success(){return Err("Firebase từ chối danh sách tài khoản".into())}
     let j:Value=response.json().map_err(|_|"Danh sách tài khoản không hợp lệ")?;
     let rows=j.as_object().ok_or("Thiếu dữ liệu tài khoản")?.values().cloned().collect();
     Ok(Event::AdminData(false,rows,None))
    }
   }
   Job::SaveLocalSku(preview,changes)=>{
    let s=session.as_ref().ok_or("Chưa đăng nhập")?;if !s.profile.import||s.offline{return Err("Cần quyền import SKU online".into())}
    let mut q=Queue::open()?;q.save_local_skus(&s.uid,&changes,&preview.file,&preview.hash)?;
    audit(s,"SKU_IMPORT_LOCAL",json!({"source_file":preview.file,"file_hash":preview.hash,"count":changes.len()}))?;
    Ok(Event::LocalSkuSaved(q.local_skus(&s.uid,s.profile.role.eq_ignore_ascii_case("admin"))?,format!("Đã lưu {} thay đổi SKU local, chờ ADMIN đưa lên danh mục dùng chung",changes.len())))
   }
   Job::ApproveSku(v)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần online".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !s.profile.role.eq_ignore_ascii_case("admin"){return Err("Chỉ ADMIN".into())}
    let c=gas.as_ref().map_err(Clone::clone)?;let q=Queue::open()?;
    if !q.local_skus(&s.uid,true)?.contains(&v){return Err("Đề xuất đã đổi, tải lại".into())}
    let mut candidate=v.clone();for k in ["_owner","_source","_hash"]{candidate.as_object_mut().unwrap().remove(k);}
    let batch=uuid::Uuid::new_v4().simple().to_string();
    let r=post(c,json!({"action":"rust_commit_catalog_v2","id_token":s.token,"payload":{"products":[candidate],"source_file":v["_source"],"file_hash":v["_hash"],"batch_id":batch}}))?;
    if r["conflict"]==true{return Err("Danh mục Google đã thay đổi; cần phân tích lại file để quyết định".into())}
    if r["changed"].as_u64().is_none(){return Err("Thiếu xác nhận SKU".into())}
    q.approve_local_sku(&v)?;
    Ok(Event::LocalSkuSaved(q.local_skus(&s.uid,true)?,"Đã xác nhận đề xuất SKU lên Google".into()))
   }
   Job::ReadLocalSku=>{
    let s=session.as_ref().ok_or("Chưa đăng nhập")?;if !s.profile.import{return Err("Không có quyền import SKU".into())}
    Ok(Event::LocalSkuSaved(Queue::open()?.local_skus(&s.uid,s.profile.role.eq_ignore_ascii_case("admin"))?,"Đã tải đề xuất SKU local".into()))
   }
   Job::MigrateLegacy=>{
    let s=session.as_ref().ok_or("Chưa đăng nhập")?;if !s.profile.entry{return Err("Không có quyền nhập".into())}
    let q=Queue::open()?;let (added,existing,blocked)=crate::migration::copy_pending_creates(&s.uid,&s.profile.username,&q)?;
    Ok(Event::Queue(q.list(&s.uid)?,format!("Chuyển phiếu mới từ v1: {added} phiếu đã sao chép, {existing} đã có, {blocked} cần xử lý bằng v1. Không sửa CSDL cũ.")))
   }
   Job::DeleteAudit(from,to,password)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần online".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !s.profile.role.eq_ignore_ascii_case("admin"){return Err("Chỉ ADMIN".into())}
    let zone=chrono::FixedOffset::east_opt(7*3600).unwrap();use chrono::TimeZone;
    let a=chrono::NaiveDate::parse_from_str(&from,"%Y-%m-%d").map_err(|_|"Ngày bắt đầu sai")?;
    let b=chrono::NaiveDate::parse_from_str(&to,"%Y-%m-%d").map_err(|_|"Ngày kết thúc sai")?;
    if a>b{return Err("Khoảng ngày sai".into())}
    let start=zone.from_local_datetime(&a.and_hms_opt(0,0,0).unwrap()).single().ok_or("Ngày sai")?.timestamp_millis();
    let end=zone.from_local_datetime(&b.and_hms_milli_opt(23,59,59,999).unwrap()).single().ok_or("Ngày sai")?.timestamp_millis();
    let c=gas.as_ref().map_err(Clone::clone)?;let signed=reauth(c,s,&password)?;
    let r=post(c,json!({"action":"delete_audit_range","id_token":signed["id_token"],"payload":{"from_server_time":start,"to_server_time":end}}))?;
    let n=r["deleted_count"].as_u64().ok_or("Thiếu xác nhận xóa nhật ký")?;
    Ok(Event::AuditDeleted(format!("Đã xác nhận xóa {n} nhật ký trong phạm vi đã chọn; audit xóa phiếu được giữ theo quy tắc Gateway.")))
   }
   Job::Usage(aggregate)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;
    if aggregate&&crate::device::is_token(&s.token){if !crate::device::ever_owner(){return Err("Không có quyền usage".into())}return Ok(Event::UsageReady(crate::local_store::Archive::open()?.usage_aggregate(&s.uid)?,"Đã tổng hợp usage từ kho local".into()))}
    if s.offline{return Err("Cần online để đồng bộ usage".into())}
    fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if aggregate&&!business(&s.profile){return Err("Chỉ ADMIN được tổng hợp usage".into())}
    let c=gas.as_ref().map_err(Clone::clone)?;let (id,snapshot)=crate::diagnostics::snapshot()?;
    if crate::device::is_token(&s.token){let r=post(c,json!({"action":"usage_snapshot_v218","id_token":s.token,"payload":{"snapshot":snapshot}}))?;if r["stored"]!=true{return Err("Usage chưa được xác nhận".into())}return Ok(Event::UsageReady(Value::Null,"Đã cập nhật usage kỹ thuật".into()))}
    Queue::open()?.audit_add_device(&s.uid,&id,"USAGE_SNAPSHOT_V146",snapshot)?;flush_audit(c,s)?;
    if !aggregate{return Ok(Event::UsageReady(Value::Null,"Đã đồng bộ snapshot usage".into()))}
    let mut entries=vec![];let mut before=None;let mut truncated=false;
    for _ in 0..10{let r=post(c,json!({"action":"list_audit","id_token":s.token,"payload":{"limit":100,"before_server_time_exclusive":before}}))?;
     entries.extend(r["entries"].as_array().ok_or("Thiếu lịch sử usage")?.iter().cloned());
     let next=r["next_before_server_time"].as_u64();truncated=r["has_more"]==true;
     if !truncated||next.is_none()||next==before{break}before=next;
    }
    Ok(Event::UsageReady(crate::diagnostics::aggregate(&entries,truncated),"Đã tổng hợp snapshot usage".into()))
   }
   Job::OpenLogs=>{let s=session.as_ref().ok_or("Chưa đăng nhập")?;crate::diagnostics::open_dir(&crate::diagnostics::log_dir(&s.uid)?)?;Ok(Event::LogStatus("Đã mở thư mục logs local".into()))}
   Job::Logs(upload)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;
    if upload{
     if s.offline{return Err("Cần kết nối mạng để gửi logs".into())}
     fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
     let c=gas.as_ref().map_err(Clone::clone)?;
     use base64::Engine;use sha2::{Digest,Sha256};
     let mut sent=0;
     for path in crate::diagnostics::files(&s.uid,true)?{
      if path.with_extension("uploaded-v218").is_file(){continue}
      let bytes=std::fs::read(&path).map_err(|_|"Không đọc được log")?;
      if bytes.is_empty()||bytes.len()>8*1024*1024{continue}
      let hash=format!("{:x}",Sha256::digest(&bytes));let marker=path.with_extension(format!("{hash}.sent"));
      if marker.exists(){let _=std::fs::write(path.with_extension("uploaded-v218"),b"sent");continue}
      let name=path.file_name().and_then(|p|p.to_str()).ok_or("Tên log không hợp lệ")?;
      let r=post(c,json!({"action":"upload_log","id_token":s.token,"payload":{"file_name":format!("rust_{}_{name}",&hash[..16]),"data_base64":base64::engine::general_purpose::STANDARD.encode(&bytes)}}))?;
      if string(&r,"file_id").is_empty(){return Err("Chưa xác nhận log trên Drive".into())}
      std::fs::write(marker,b"sent").map_err(|_|"Không lưu được trạng thái gửi log")?;let _=std::fs::write(path.with_extension("uploaded-v218"),b"sent");sent+=1;
     }
     let (n,b)=crate::diagnostics::log_stats(&s.uid)?;
     Ok(Event::LogStatus(format!("Đã gửi {sent} file logs hoàn tất. Local: {n} file / {}",crate::diagnostics::human(b))))
    }else{let (n,b)=crate::diagnostics::log_stats(&s.uid)?;Ok(Event::LogStatus(format!("Local: {n} file / {}",crate::diagnostics::human(b))))}
   }
   Job::ViewImage(im)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if !s.offline{fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;}
    if !s.profile.read{return Err("Không có quyền xem ảnh".into())}
    let bytes=cached_image(gas.as_ref().ok(),s,&im,false)?;
    let format=image::guess_format(&bytes).map_err(|_|"Định dạng ảnh chưa hỗ trợ xem; dùng tải ảnh gốc")?;
    let mut reader=image::ImageReader::with_format(std::io::Cursor::new(bytes),format);let mut lim=image::Limits::default();lim.max_alloc=Some(256*1024*1024);lim.max_image_width=Some(12000);lim.max_image_height=Some(12000);reader.limits(lim);
    let img=reader.decode().map_err(|_|"Không giải mã được ảnh; dùng tải ảnh gốc")?.resize(2560,2560,image::imageops::FilterType::Triangle).to_rgba8();
    let size=[img.width() as usize,img.height() as usize];
    Ok(Event::ImageReady(egui::ColorImage::from_rgba_unmultiplied(size,img.as_raw()),format!("Ảnh {}",im["sequence"])))
   }
   Job::SaveImage(im,path)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if !s.offline{fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;}
    if !s.profile.read{return Err("Không có quyền tải ảnh".into())}
    let bytes=cached_image(gas.as_ref().ok(),s,&im,false)?;
    std::fs::write(path,bytes).map_err(|e|e.to_string())?;Ok(Event::Exported("Đã lưu ảnh gốc từ Google/cache".into()))
   }
   Job::FlushAudit=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần online để đồng bộ nhật ký".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;flush_audit(gas.as_ref().map_err(Clone::clone)?,s)?;Ok(Event::AuditFlushed)
   }
   Job::Account(kind,value,password)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần online để chỉnh tài khoản".into())}
    let direct=direct.as_ref().map_err(Clone::clone)?;let c=gas.as_ref().map_err(Clone::clone)?;fresh(direct,s,true)?;
    let signed=reauth(c,s,&password)?;let token=string(&signed,"id_token");
    let action=match kind{0=>return Err("Họ tên hiển thị do ADMIN quản lý".into()),1=>"ACCOUNT_PASSWORD_CHANGED",2=>"ACCOUNT_EMAIL_CHANGED",_=>return Err("Thao tác không hợp lệ".into())};
    audit(s,&format!("{action}_REQUESTED"),json!({}))?;
    match kind{
     0=>{let name=value.trim();if name.is_empty()||name.chars().count()>120{return Err("Họ tên từ 1 đến 120 ký tự".into())}
      let r=direct.put(format!("{RTDB}/users/{}/display_name.json",s.uid)).query(&[("auth",token.as_str())]).json(name).send().map_err(|_|"Không cập nhật được họ tên")?;if !r.status().is_success(){return Err("Firebase từ chối họ tên".into())}
      apply_session(s,direct,token,string(&signed,"refresh_token"),3600)?;
     }
     1=>{if value.chars().count()<6||value==password{return Err("Mật khẩu mới phải khác mật khẩu cũ và ít nhất 6 ký tự".into())}
      let r=direct.post("https://identitytoolkit.googleapis.com/v1/accounts:update").query(&[("key",firebase_key()?)]).json(&json!({"idToken":token,"password":value,"returnSecureToken":true})).send().map_err(|_|"Không nhận xác nhận đổi mật khẩu")?;
      if !r.status().is_success(){return Err("Firebase từ chối đổi mật khẩu".into())}let j:Value=r.json().map_err(|_|"Phản hồi đổi mật khẩu không hợp lệ")?;
      if string(&j,"localId")!=s.uid{return Err("UID phản hồi sai".into())}apply_session(s,direct,string(&j,"idToken"),string(&j,"refreshToken"),j["expiresIn"].as_str().and_then(|x|x.parse().ok()).unwrap_or(3600))?;
     }
     2=>{let email=value.trim();if email.eq_ignore_ascii_case(&s.profile.email)||email.len()>200||email.split_once('@').is_none_or(|(a,b)|a.is_empty()||!b.contains('.')){return Err("Email mới không hợp lệ hoặc trùng email cũ".into())}
      let r=post(c,json!({"action":"change_own_email","id_token":token,"payload":{"current_password":password,"new_email":email}}))?;
      if string(&r,"local_id")!=s.uid{return Err("UID phản hồi sai".into())}apply_session(s,direct,string(&r,"id_token"),string(&r,"refresh_token"),r["expires_in"].as_str().and_then(|x|x.parse().ok()).unwrap_or(3600))?;
     }
     _=>unreachable!()
    }
    audit(s,action,json!({}))?;let pending=flush_audit(c,s).is_err();
    Ok(Event::AccountChanged(if pending{"Đã cập nhật tài khoản; nhật ký còn chờ đồng bộ".into()}else{"Đã cập nhật tài khoản".into()}))
   }
   Job::SaveUser(d,password)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần online".into())}
    let direct=direct.as_ref().map_err(Clone::clone)?;let c=gas.as_ref().map_err(Clone::clone)?;fresh(direct,s,true)?;
    if !s.profile.role.eq_ignore_ascii_case("admin"){return Err("Chỉ ADMIN".into())}
    let signed=reauth(c,s,&password)?;let token=string(&signed,"id_token");let mut v=d.validate()?;
    if let Some(old)=d.old{
     let uid=string(&old,"uid");if uid.is_empty()||uid==s.uid||!uid.bytes().all(|x|x.is_ascii_alphanumeric()||x==b'-'||x==b'_')||!string(&old,"role").eq_ignore_ascii_case("user"){return Err("Không thay đổi tài khoản ADMIN hoặc UID không hợp lệ".into())}
     let url=format!("{RTDB}/users/{uid}.json");
     let r=direct.get(&url).query(&[("auth",token.as_str())]).header("X-Firebase-ETag","true").send().map_err(|_|"Không xác minh được USER")?;
     if !r.status().is_success(){return Err("Không đọc được USER".into())}
     let etag=r.headers().get("etag").and_then(|x|x.to_str().ok()).ok_or("Thiếu ETag")?.to_owned();
     let current:Value=r.json().map_err(|_|"Hồ sơ USER sai")?;if current!=old{return Err("USER đã thay đổi; tải lại danh sách trước khi sửa".into())}
     if v["username"]!=old["username"]||v["email"]!=old["email"]{return Err("Không đổi username/email của USER tại quản trị".into())}
     // Preserve unknown fields and permissions outside this UI.
     let mut merged=current.clone();for k in ["display_name","active"]{merged[k]=v[k].clone();}for (k,_) in PERMS{merged["permissions"][k]=v["permissions"][k].clone();}
     audit(s,"USER_PROFILE_UPDATE_REQUESTED",json!({"target_uid":uid}))?;
     let r=direct.put(&url).query(&[("auth",token.as_str())]).header("if-match",etag).json(&merged).send().map_err(|_|"Chưa nhận xác nhận cập nhật USER")?;
     if !r.status().is_success(){return Err("USER đã thay đổi hoặc Firebase từ chối cập nhật".into())}
     audit(s,"USER_PROFILE_UPDATED",json!({"target_uid":uid,"active":merged["active"],"permissions":merged["permissions"]}))?;
    }else{
     v["active"]=true.into();audit(s,"USER_CREATE_REQUESTED",json!({"username":v["username"]}))?;
     let r=post(c,json!({"action":"firebase_admin_create_user","id_token":token,"payload":v}))?;
     let uid=string(&r["profile"],"uid");if uid.is_empty()||string(&r["profile"],"role")!="user"{return Err("Thiếu xác nhận tạo USER".into())}
     audit(s,"USER_CREATED",json!({"target_uid":uid}))?;
    }
    let pending=flush_audit(c,s).is_err();Ok(Event::UserSaved(if pending{"Đã cập nhật USER; nhật ký còn chờ đồng bộ".into()}else{"Đã cập nhật USER".into()}))
   }
   Job::DeleteMany(rows,_password)=>{
    let s=session.as_mut().ok_or("Máy chưa được duyệt")?;if s.offline||!business(&s.profile){return Err("Cần online và quyền nghiệp vụ".into())}
    let c=gas.as_ref().map_err(Clone::clone)?;let mut done=0;
    for report in &rows{
     let r=post(c,json!({"action":"soft_delete","id_token":s.token,"payload":{"report_id":report["report_id"],"expected_version":report["version"],"operation_id":crate::device::report_operation_id(&s.uid,"soft_delete",&report["report_id"],&report["version"]),"confirmed":true}}));
     match r{Ok(r) if r["report_id"]==report["report_id"]&&r["conflict"]!=true&&r["deleted"]==true=>done+=1,_=>return Ok(Event::Deleted(format!("Đã xóa mềm {done}/{} phiếu; tải lại để xác minh phiếu còn lại.",rows.len())))}
    }
    Ok(Event::Deleted(format!("Đã xóa mềm {done} phiếu; có thể khôi phục.")))
   }
   Job::Delete(report,_password)=>{
    let s=session.as_mut().ok_or("Máy chưa được duyệt")?;if s.offline||!business(&s.profile){return Err("Cần online và quyền nghiệp vụ".into())}
    let r=post(gas.as_ref().map_err(Clone::clone)?,json!({"action":"soft_delete","id_token":s.token,"payload":{"report_id":report["report_id"],"expected_version":report["version"],"operation_id":crate::device::report_operation_id(&s.uid,"soft_delete",&report["report_id"],&report["version"]),"confirmed":true}}))?;
    if r["report_id"]!=report["report_id"]||r["conflict"]==true||r["deleted"]!=true{return Err("Chưa xác nhận xóa; tải lại dữ liệu trước khi thử lại".into())}
    Ok(Event::Deleted("Đã xóa mềm phiếu; có thể khôi phục.".into()))
   }
   Job::Edit(draft)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if !may_edit(&s.profile,&draft.original){return Err("Không có quyền sửa phiếu".into())}if s.profile.role=="device"{crate::device::identity()?.business_approval_age()?;}
    let q=Queue::open()?;let payload=draft.payload()?;let originals:Vec<Value>=payload["image_plan"].as_array().ok_or("Thiếu ảnh")?.iter().filter(|im|im["retain_sequence"].is_null()).cloned().collect();queue::preserve_originals(&s.uid,&draft.operation_id,&draft.input.paths,&originals)?;let op=q.save_edit(&s.uid,&payload)?;
    let msg=if s.profile.role=="device"||s.offline||!auto_enabled(){"Đã lưu chỉnh sửa local".into()}else{match fresh(direct.as_ref().map_err(Clone::clone)?,s,true){Ok(())=>match sync_edit(gas.as_ref().map_err(Clone::clone)?,s,&q,&op){Ok(m)=>m,Err(e) if e.starts_with("NETWORK_UNAVAILABLE:")=>{s.offline=true;format!("Đã lưu local, chưa đồng bộ: {e}")},Err(e) if e.starts_with("AUTH_REVOKED:")=>return Err(e),Err(e)=>e},Err(e) if e.starts_with("AUTH_REVOKED:")=>return Err(e),Err(e)=>{if e.starts_with("NETWORK_UNAVAILABLE:"){s.offline=true;}format!("Đã lưu local, chưa đồng bộ: {e}")}}};
    Ok(Event::EditQueue(q.edits(&s.uid)?,msg,true))
   }
   Job::SyncEdits=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần online".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !s.profile.read{return Err("Không có quyền sửa lịch sử".into())}
    let q=Queue::open()?;let c=gas.as_ref().map_err(Clone::clone)?;let mut done=0;
    for op in q.pending_edit_ids(&s.uid)?.into_iter().take(if automatic_job(){8}else{usize::MAX}){network_gate()?;match sync_edit(c,s,&q,&op){Ok(_)=>done+=1,Err(e) if e.starts_with("NETWORK_UNAVAILABLE:")||e.starts_with("AUTH_REVOKED:")||e.starts_with("QUOTA_BACKOFF:")||e.starts_with("SYNC_PAUSED:")||e.starts_with("AUTO_COOLDOWN:")=>return Err(e),Err(e)=>return Ok(Event::EditQueue(q.edits(&s.uid)?,format!("Đã xử lý {done} chỉnh sửa; còn chờ: {e}"),false))}}
    Ok(Event::EditQueue(q.edits(&s.uid)?,format!("Đã xử lý {done} chỉnh sửa"),false))
   }
   Job::EditList=>{let s=session.as_ref().ok_or("Chưa đăng nhập")?;Ok(Event::EditQueue(Queue::open()?.edits(&s.uid)?,"Đã tải chỉnh sửa chờ".into(),false))}
   Job::RetryEdit(op)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần kết nối lại".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    let q=Queue::open()?;let msg=sync_edit(gas.as_ref().map_err(Clone::clone)?,s,&q,&op).unwrap_or_else(|e|e);Ok(Event::EditQueue(q.edits(&s.uid)?,msg,false))
   }
   Job::RebaseEdit(op,remote)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần online".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !may_edit(&s.profile,&remote){return Err("Không có quyền quyết định phiếu".into())}
    let mut q=Queue::open()?;let old=q.edit_payload(&s.uid,&op)?;
    if old["report"]["report_id"]!=remote["report_id"]{return Err("ID phiếu không khớp".into())}
    let version=remote["version"].as_u64().filter(|n|*n>=1).ok_or("Thiếu phiên bản Google")?;
    let mut payload=old.clone();let plan=payload["image_plan"].as_array_mut().ok_or("Thiếu ảnh local")?;
    let images=remote["_images"].as_array().ok_or("Thiếu ảnh Google")?;
    for im in plan.iter_mut(){if im["retain_sequence"].as_u64().is_some(){let sha=string(im,"retain_sha256");if sha.is_empty(){return Err("Ảnh cũ thiếu hash; phải chọn lại ảnh thủ công".into())}
     let found=images.iter().find(|i|string(i,"sha256")==sha).ok_or("Ảnh local muốn giữ không còn trong bản Google. Mở phiếu Google và chọn lại ảnh.")?;
     im["retain_sequence"]=found["sequence"].clone();
    }}
    payload["expected_version"]=version.into();payload["operation_id"]=uuid::Uuid::new_v4().simple().to_string().into();
    let id=q.rebase_edit(&s.uid,&op,&payload)?;
    let msg=sync_edit(gas.as_ref().map_err(Clone::clone)?,s,&q,&id).unwrap_or_else(|e|e);
    Ok(Event::EditQueue(q.edits(&s.uid)?,msg,false))
   }
   Job::ArchiveEdit(op)=>{
    let s=session.as_ref().ok_or("Chưa đăng nhập")?;let q=Queue::open()?;q.edit_mark(&s.uid,&op,"ARCHIVED","Người dùng xác nhận giữ bản Google; dữ liệu local vẫn lưu")?;Ok(Event::EditQueue(q.edits(&s.uid)?,"Đã giữ bản Google; lưu bản local trong lịch sử hàng đợi".into(),false))
   }
   Job::CommitCatalog(preview,changes,batch_id)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !business(&s.profile){return Err("Máy không có quyền cập nhật danh mục Google".into())}
    if changes.is_empty()||changes.len()>100000{return Err("Không có SKU hoặc vượt 100.000 thay đổi".into())}
    let c=gas.as_ref().map_err(Clone::clone)?;
    let info=post(c,json!({"action":"gateway_info","payload":{}}))?;
    if !info["capabilities"].as_array().is_some_and(|a|a.iter().any(|x|x=="rust_commit_catalog_v2")){return Err("Gateway chưa hỗ trợ cập nhật danh mục Rust v2. Chưa ghi dữ liệu.".into())}
    let mut changed=0u64;let mut processed=0usize;use sha2::{Digest,Sha256};
    for (index,chunk) in changes.chunks(1000).enumerate(){
     let batch=format!("{:x}",Sha256::digest(format!("{batch_id}:{index}").as_bytes()));
     let r=post(c,json!({"action":"rust_commit_catalog_v2","id_token":s.token,"payload":{"products":chunk,"file_hash":preview.hash,"source_file":preview.file,"batch_id":&batch[..32]}}));
     let r=match r{Ok(r)=>r,Err(e)=>return Err(format!("Đã xử lý {processed} SKU ({changed} thay đổi); dừng ở lô tiếp theo: {e}. Không tự ghi đè hoặc báo thành công toàn bộ."))};
     if r["conflict"]==true{return Err(format!("Đã xử lý {processed} SKU ({changed} thay đổi); danh mục thay đổi trên Google: {}. Tải lại và phân tích lại.",r["conflict_skus"]))}
     changed+=r["changed"].as_u64().ok_or("Thiếu xác nhận cập nhật")?;processed+=chunk.len();
    }
    Ok(Event::CatalogCommitted(format!("Đã xử lý {processed} SKU, cập nhật {changed}; tải thay đổi để làm mới danh mục.")))
   }
   Job::Import(path,current)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !s.profile.import{return Err("Không có quyền nhập danh mục SKU".into())}
    Ok(Event::ImportPreview(crate::import::analyze(&path,&current)?))
   }
   Job::PrepareExport(word)=>{
    let _guard=CACHE_WRITE_LOCK.lock().map_err(|_|"Khóa cache lỗi")?;
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if !s.profile.read{return Err("Không có quyền xuất lịch sử".into())}
    let mut cache=crate::cache::Cache::open()?;
    let days=cache.report_days(&s.uid)?;
    let fresh_data=(||->R<(u64,Vec<Value>)>{if s.offline{return Err("NETWORK_UNAVAILABLE: Ứng dụng đang offline".into())}let c=gas.as_ref().map_err(|_|"NETWORK_UNAVAILABLE: Không kết nối Google".to_owned())?;fresh(direct.as_ref().map_err(|_|"NETWORK_UNAVAILABLE: Không kết nối Google".to_owned())?,s,true)?;if !s.profile.read{return Err("Không có quyền xuất lịch sử".into())}let fetch=|after|{let data=post(c,json!({"action":"rust_sync_pages_v2","id_token":s.token,"payload":{"reports_after":after}}))?;parse_page(&data["reports"],after)};if days==0{pull_export_reports(&mut cache,&s.uid,fetch)}else{pull_export_uncached(fetch)}})();
    let (cursor,rows,local,warning)=match fresh_data{Ok((c,r))=>(if days==0{Some(c)}else{None},r,false,String::new()),Err(e) if e.starts_with("NETWORK_UNAVAILABLE:")=>{let (_,complete,rows)=cache.report_snapshot(&s.uid)?;(None,rows.into_values().collect(),true,if days!=0{format!("Offline: chỉ có dữ liệu local trong phạm vi {days} ngày. Xác nhận để xuất.")}else if complete{"Không nhận được dữ liệu mới nhất. Chỉ dùng dữ liệu local nếu xác nhận.".into()}else{"Dữ liệu local chưa tải đầy đủ; có thể thiếu phiếu. Chỉ dùng khi xác nhận.".into()})},Err(e)=>return Err(e)};
    if rows.is_empty(){return Err("Chưa có dữ liệu để xuất".into())}let choices=crate::export::choices(&rows)?;
    Ok(Event::ExportPrepared(ExportPlan{id:uuid::Uuid::new_v4().simple().to_string(),word,rows,local,warning,choices},cursor))
   }
   Job::Export(word,path,rows,from,to,shift,local)=>{
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if !local{if s.offline{return Err("Kết nối đã mất; mở lại xuất để xác nhận dùng dữ liệu local".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;}
    if !s.profile.read{return Err("Không có quyền xuất lịch sử".into());}
    if word{
     if from!=to{return Err("BBBG Inventory chỉ xuất một ngày nhập thực tế.".into())}
     let mut count=0;let mut files=0;let mut plans=vec![];
     for sh in ["Ca 1","Ca 2"]{if shift!="Tất cả"&&shift!=sh{continue}let group:Vec<_>=rows.iter().filter(|v|string(v,"shift").trim().eq_ignore_ascii_case(sh)).cloned().collect();if group.is_empty(){continue}let target=crate::export::unique_path(&path.join(crate::export::default_filename(true,&from,&to,sh)?))?;plans.push((target,group));}
     if plans.is_empty(){return Err("Không có dữ liệu hư hỏng trong phạm vi đã chọn.".into())}for (target,group) in plans{let _=tx.send(Event::Progress(format!("Đang tạo BBBG Inventory {}",group.first().map(|v|string(v,"shift")).unwrap_or_default())));ctx.request_repaint();crate::export::word_for_day(&target,&group,&from)?;count+=group.len();files+=1;}
     return Ok(Event::Exported(format!("Đã xuất {files} file BBBG Inventory, {count} phiếu theo ca.")))
    }else{
     let c=gas.as_ref().ok();
     let total:usize=rows.iter().map(|r|r["_images"].as_array().map_or(0,|a|a.len())).sum();let mut n=0;crate::export::excel(&path,&rows,&from,&to,&shift,|im|{n+=1;let _=tx.send(Event::Progress(format!("Đang tải ảnh xuất Excel {n}/{total}")));ctx.request_repaint();cached_image(c,s,im,local)})?;    }
    Ok(Event::Exported(format!("Đã xuất {} phiếu",rows.len())))
   }
   Job::PullBoth(product_cursor,report_cursor)=>{
    let _guard=CACHE_WRITE_LOCK.lock().map_err(|_|"Khóa cache lỗi")?;
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần online".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !s.profile.read{return Err("Không có quyền xem phiếu".into())}
    let c=gas.as_ref().map_err(Clone::clone)?;
    let v=post(c,json!({"action":"rust_sync_pages_v2","id_token":s.token,"payload":{"products_after":product_cursor,"reports_after":report_cursor}}))?;
    let mut products=parse_page(&v["products"],product_cursor)?;products.sku_source=v["sku_source"].clone();let reports=parse_page(&v["reports"],report_cursor)?;
    crate::cache::Cache::open()?.apply_pages(&s.uid,&[(true,product_cursor,products.cursor,products.more,&products.changes),(false,report_cursor,reports.cursor,reports.more,&reports.changes)])?;
    Ok(Event::Pages(products,reports))
   }
   Job::RefreshSource(after)=>{let _guard=CACHE_WRITE_LOCK.lock().map_err(|_|"Khóa cache lỗi")?;let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Cần kết nối Internet".into())}fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;let v=post(gas.as_ref().map_err(Clone::clone)?,json!({"action":"sku_source_refresh","id_token":s.token,"payload":{"products_after":after}}))?;let mut page=parse_page(&v["products"],after)?;page.sku_source=v["sku_source"].clone();crate::cache::Cache::open()?.apply(&s.uid,true,after,page.cursor,page.more,&page.changes)?;Ok(Event::Page(true,page))}
   Job::Pull(products,after)=>{
    let _guard=CACHE_WRITE_LOCK.lock().map_err(|_|"Khóa cache lỗi")?;
    let s=session.as_mut().ok_or("Chưa đăng nhập")?;if s.offline{return Err("Kết nối lại trước khi tải Google".into())}
    fresh(direct.as_ref().map_err(Clone::clone)?,s,true)?;
    if !products&&!s.profile.read{return Err("Không có quyền xem phiếu".into());}
    let payload=if products{json!({"products_after":after})}else{json!({"reports_after":after})};let data=post(gas.as_ref().map_err(Clone::clone)?,json!({"action":"rust_sync_pages_v2","id_token":s.token,"payload":payload}))?;
    let mut page=parse_page(&data[if products{"products"}else{"reports"}],after)?;if products{page.sku_source=data["sku_source"].clone();}
    crate::cache::Cache::open()?.apply(&s.uid,products,after,page.cursor,page.more,&page.changes)?;
    Ok(Event::Page(products,page))
   }
  }})();
  if let Some(uid)=session.as_ref().map(|s|s.uid.as_str()).or(prior_uid.as_deref()){crate::diagnostics::log(uid,operation,result.is_ok(),started.elapsed().as_millis());}
  let event=match result{Err(e) if e.starts_with("AUTH_REVOKED:")=>{session=None;if let Ok(id)=crate::device::identity(){id.forget_approval();}Event::SessionInvalid(e.trim_start_matches("AUTH_REVOKED: ").to_owned())},Err(e) if e.starts_with("NETWORK_UNAVAILABLE:")&&session.is_some()=>{if let Some(s)=session.as_mut(){s.offline=true;}Event::ConnectionLost(e)},Err(e)=>Event::Error(e),Ok(e)=>e};
  if let Some(s)=session.as_ref(){if tx.send(Event::Permissions(visible(s))).is_err(){break;}}
  if tx.send(event).is_err(){break;}
  ctx.request_repaint();
 }
}
pub struct LiveUi{
 network_fault:bool,network_failures:u32,
 manual_read:bool,manual_edits:bool,next_archive_read:Instant,idle_cycles:u32,last_sync_at:Option<String>,report_days:u32,full_plan:Option<crate::full_sync::Plan>,full_request:Option<ReadKind>,full_running:bool,full_status:String,full_cancel:std::sync::Arc<std::sync::atomic::AtomicBool>,full_progress:std::sync::Arc<std::sync::atomic::AtomicU64>,full_seen:u64,full_auto_due:bool,full_auto_bootstrap:bool,next_image_read:Instant,
 web_save_counter:u64,web_edit_counter:u64,web_revision:u64,web_image:Option<String>,export_plan:Option<ExportPlan>,export_dates:std::collections::BTreeSet<String>,export_picker_shift:String,export_local_confirm:bool,
 next_device:Instant,trash_view:bool,trash_rows:Vec<Value>,trash_next:Option<u64>,trash_retention:u64,restore_target:Option<Value>,
 user:String,password:String,profile:Option<Profile>,status:String,entry_selected:usize,preview_path:Option<std::path::PathBuf>,entry_photo:Option<egui::TextureHandle>,preview_rx:Option<mpsc::Receiver<Result<egui::ColorImage,String>>>,preview_error:String,paste_rx:Option<mpsc::Receiver<R<std::path::PathBuf>>>,edit_paste_rx:Option<(String,mpsc::Receiver<R<std::path::PathBuf>>)>,report_all:bool,report_date:String,report_all_confirm:bool,logs_view:bool,logs_status:String,logs_confirm:bool,next_telemetry:Instant,usage_due:bool,logs_due:bool,usage_aggregate:Value,usage_status:String,selected_reports:std::collections::BTreeSet<String>,delete_many:Vec<Value>,
 worker:Option<(mpsc::Sender<Job>,mpsc::Receiver<Event>)>,busy:bool,saving:bool,worker_background:bool,queued_foreground:Option<Job>,local_save:Option<mpsc::Receiver<R<(Vec<Pending>,String)>>>,reload_queue:bool,read_worker:Option<(mpsc::Sender<ReadRequest>,mpsc::Receiver<(ReadRequest,R<ReadUpdate>)>)>,read_inflight:bool,read_local_needed:bool,read_trash_due:bool,read_audit_due:bool,audit_more:bool,log_more:bool,next_read:Instant,next_log_read:Instant,hidden_since:Instant,archive_revision:u64,log_revision:u64,sync_status:String,next_refresh:Instant,next_catalog_check:Instant,next_report_check:Instant,report_focus:bool,background:bool,next_edit:Instant,load_edits:bool,
 products:BTreeMap<String,Value>,reports:BTreeMap<String,Value>,sku_source:Value,
 product_cursor:u64,report_cursor:u64,product_more:bool,report_more:bool,
 requests:u64,filter:String,show_products:bool,entry_view:bool,input:Input,pending:Vec<Pending>,confirm:Option<String>,auto_sync:bool,next_sync:Instant,export_from:String,export_to:String,export_shift:String,report_loaded:bool,import_preview:Option<crate::import::Preview>,import_choices:std::collections::BTreeSet<String>,import_confirm:bool,import_batch:String,edit:Option<EditDraft>,edit_confirm:bool,admin_view:bool,admin_rows:Vec<Value>,audit_next:Option<u64>,audit_view:bool,reset_confirm:bool,delete_target:Option<Value>,delete_password:String,offline:bool,remember:bool,allow_offline:bool,auto_resume:bool,account_view:bool,account_kind:u8,account_value:String,account_password:String,account_confirm:bool,user_draft:Option<UserDraft>,admin_password:String,admin_confirm:bool,edit_queue:Vec<(String,Value,String,String)>,archive_confirm:Option<String>,catalog_refresh:bool,report_refresh:bool,audit_due:bool,view_image:Option<(egui::TextureHandle,String)>,image_zoom:f32,image_report:Option<Value>,migration_confirm:bool,audit_delete_confirm:bool,audit_from:String,audit_to:String,audit_password:String,local_skus:Vec<Value>,sku_approve:Option<Value>,rebase_confirm:Option<(String,Value)>,
}
impl LiveUi{
 pub fn ready_for_update(&self)->bool{self.can_exit()&&self.pending.iter().all(|p|p.status=="SYNCED")&&self.edit_queue.iter().all(|(_,_,s,_)|s=="SYNCED")}
 pub fn idle_for_exit(&self)->bool{!self.busy&&!self.read_inflight&&self.local_save.is_none()&&!self.saving&&self.paste_rx.is_none()&&self.edit_paste_rx.is_none()}
 pub fn can_exit(&self)->bool{self.idle_for_exit()&&self.input.sku.trim().is_empty()&&self.input.location.trim().is_empty()&&self.input.paths.is_empty()&&self.edit.is_none()}
 pub fn new()->Self{#[cfg(not(test))]AUTO_DOWNLOAD.store(auto_pref_load(),Ordering::Release);Self::with_preferences(true,true)}
 fn with_preferences(allow_offline:bool,remember:bool)->Self{Self{network_fault:false,network_failures:0,manual_read:false,manual_edits:false,next_archive_read:Instant::now(),idle_cycles:0,full_plan:None,full_request:None,full_running:false,full_status:"Chưa kiểm tra".into(),full_cancel:Default::default(),full_progress:Default::default(),full_seen:0,full_auto_due:true,full_auto_bootstrap:false,report_days:0,last_sync_at:None,next_image_read:Instant::now(),web_save_counter:0,web_edit_counter:0,web_revision:0,web_image:None,export_plan:None,export_dates:Default::default(),export_picker_shift:"Tất cả".into(),export_local_confirm:false,next_device:Instant::now(),trash_view:false,trash_rows:vec![],trash_next:None,trash_retention:30,restore_target:None,user:String::new(),password:String::new(),profile:None,status:"Đang tự xác minh ID máy".into(),entry_selected:0,preview_path:None,entry_photo:None,preview_rx:None,preview_error:String::new(),paste_rx:None,edit_paste_rx:None,report_all:false,report_date:chrono::Local::now().format("%Y-%m-%d").to_string(),report_all_confirm:false,logs_view:false,logs_status:"Chưa làm mới".into(),logs_confirm:false,next_telemetry:Instant::now()+Duration::from_secs(3600),usage_due:false,logs_due:false,usage_aggregate:Value::Null,usage_status:"Chưa tổng hợp".into(),selected_reports:std::collections::BTreeSet::new(),delete_many:vec![],worker:None,busy:false,saving:false,worker_background:false,queued_foreground:None,local_save:None,reload_queue:false,read_worker:None,read_inflight:false,read_local_needed:true,read_trash_due:true,read_audit_due:true,audit_more:false,log_more:false,next_read:Instant::now(),next_log_read:Instant::now(),hidden_since:Instant::now(),archive_revision:0,log_revision:0,sync_status:"Chưa đồng bộ".into(),next_refresh:Instant::now()+Duration::from_secs(300),next_catalog_check:Instant::now()+Duration::from_secs(3600),next_report_check:Instant::now(),report_focus:false,background:false,next_edit:Instant::now(),load_edits:false,products:BTreeMap::new(),reports:BTreeMap::new(),sku_source:Value::Null,product_cursor:0,report_cursor:0,product_more:false,report_more:false,requests:0,filter:String::new(),show_products:true,entry_view:false,input:Input::default(),pending:vec![],confirm:None,auto_sync:false,next_sync:Instant::now(),export_from:chrono::Local::now().format("%Y-%m-%d").to_string(),export_to:chrono::Local::now().format("%Y-%m-%d").to_string(),export_shift:"Tất cả".into(),report_loaded:false,import_preview:None,import_choices:std::collections::BTreeSet::new(),import_confirm:false,import_batch:String::new(),edit:None,edit_confirm:false,admin_view:false,admin_rows:vec![],audit_next:None,audit_view:false,reset_confirm:false,delete_target:None,delete_password:String::new(),offline:false,remember,allow_offline,auto_resume:remember,account_view:false,account_kind:1,account_value:String::new(),account_password:String::new(),account_confirm:false,user_draft:None,admin_password:String::new(),admin_confirm:false,edit_queue:vec![],archive_confirm:None,catalog_refresh:false,report_refresh:false,audit_due:false,view_image:None,image_zoom:1.0,image_report:None,migration_confirm:false,audit_delete_confirm:false,audit_from:chrono::Local::now().format("%Y-%m-%d").to_string(),audit_to:chrono::Local::now().format("%Y-%m-%d").to_string(),audit_password:String::new(),local_skus:vec![],sku_approve:None,rebase_confirm:None}}
 fn clear(&mut self){self.network_fault=false;self.network_failures=0;self.manual_read=false;self.manual_edits=false;self.idle_cycles=0;self.next_archive_read=Instant::now();self.full_cancel.store(true,std::sync::atomic::Ordering::Relaxed);self.full_plan=None;self.full_request=None;self.full_running=false;self.full_status="Chưa kiểm tra".into();self.full_auto_due=true;self.full_auto_bootstrap=false;self.report_days=0;self.last_sync_at=None;self.next_image_read=Instant::now();self.queued_foreground=None;self.worker_background=false;self.reload_queue=false;self.read_worker=None;self.read_inflight=false;self.read_local_needed=true;self.read_trash_due=true;self.read_audit_due=true;self.audit_more=false;self.log_more=false;self.next_read=Instant::now();self.next_log_read=Instant::now();self.archive_revision=self.archive_revision.wrapping_add(1);self.log_revision=self.log_revision.wrapping_add(1);self.sync_status="Chưa đồng bộ".into();self.export_plan=None;self.export_dates.clear();self.export_local_confirm=false;self.trash_view=false;self.trash_rows.clear();self.trash_next=None;self.restore_target=None;self.entry_selected=0;self.preview_path=None;self.entry_photo=None;self.preview_rx=None;self.preview_error.clear();self.paste_rx=None;self.edit_paste_rx=None;self.report_all=false;self.report_all_confirm=false;self.logs_view=false;self.logs_status="Chưa làm mới".into();self.logs_confirm=false;self.usage_due=false;self.logs_due=false;self.usage_aggregate=Value::Null;self.usage_status="Chưa tổng hợp".into();self.next_telemetry=Instant::now()+Duration::from_secs(3600);self.selected_reports.clear();self.delete_many.clear();self.report_date=chrono::Local::now().format("%Y-%m-%d").to_string();self.products.clear();self.reports.clear();self.sku_source=Value::Null;self.product_cursor=0;self.report_cursor=0;self.product_more=false;self.report_more=false;self.report_loaded=false;self.import_preview=None;self.import_choices.clear();self.import_confirm=false;self.import_batch.clear();self.edit=None;self.edit_confirm=false;self.admin_view=false;self.admin_rows.clear();self.audit_next=None;self.audit_view=false;self.reset_confirm=false;self.delete_target=None;self.delete_password.clear();self.profile=None;self.offline=false;self.saving=false;self.load_edits=false;self.next_refresh=Instant::now()+Duration::from_secs(if self.background{900}else{300});self.next_catalog_check=Instant::now()+Duration::from_secs(3600);self.next_edit=Instant::now();self.account_view=false;self.account_value.clear();self.account_password.clear();self.account_confirm=false;self.user_draft=None;self.admin_password.clear();self.admin_confirm=false;self.edit_queue.clear();self.archive_confirm=None;self.catalog_refresh=false;self.report_refresh=false;self.audit_due=false;self.view_image=None;self.image_report=None;self.migration_confirm=false;self.audit_delete_confirm=false;self.audit_password.clear();self.local_skus.clear();self.sku_approve=None;self.rebase_confirm=None;self.filter.clear();self.pending.clear();self.input=Input::default();self.confirm=None;self.entry_view=false;self.auto_sync=false;self.next_sync=Instant::now();}
 fn send(&mut self,job:Job,ctx:&egui::Context){
  if self.busy{if self.worker_background&&self.queued_foreground.is_none(){self.queued_foreground=Some(job);self.web_revision=self.web_revision.wrapping_add(1);}return;}
  self.web_revision=self.web_revision.wrapping_add(1);
  if self.worker.is_none(){
   let (a,b)=mpsc::channel();let (c,d)=mpsc::channel();let ctx=ctx.clone();
   std::thread::spawn(move||run_worker(b,c,ctx));self.worker=Some((a,d));
  }
  let count=match &job{Job::Automatic(_)|Job::DeviceOpenLocal=>0,Job::DeviceConnect|Job::Trash(..)|Job::Restore(..)=>1,Job::Login(..)=>2,Job::LoginCached=>0,Job::ResumeOnline(..)|Job::Reconnect=>2,Job::Pull(..)|Job::PullBoth(..)|Job::RefreshSource(..)=>1,Job::Logout|Job::QueueList|Job::Save(..)=>0,Job::Send(..)=>2,Job::SyncPending|Job::SyncEdits|Job::PrepareExport(..)|Job::Export(..)|Job::Import(..)=>0,Job::CommitCatalog(..)|Job::Edit(..)=>2,Job::Delete(..)|Job::DeleteMany(..)=>3,Job::Account(..)|Job::SaveUser(..)=>3,Job::FlushAudit|Job::EditList|Job::ArchiveEdit(..)=>0,Job::RetryEdit(..)|Job::ViewImage(..)=>1,Job::MigrateLegacy=>0,Job::DeleteAudit(..)=>2,Job::SaveLocalSku(..)|Job::ReadLocalSku=>0,Job::ApproveSku(..)|Job::RebaseEdit(..)|Job::SaveImage(..)=>1,Job::ResetPassword(..)|Job::AdminRead(..)=>1,Job::Logs(..)|Job::OpenLogs|Job::Usage(..)=>0};
  let label=match &job{Job::Automatic(_)=>"Đang tự đồng bộ",Job::DeviceOpenLocal=>"Đang mở dữ liệu local",Job::DeviceConnect|Job::Reconnect=>"Đang xác minh kết nối và ID máy",Job::Save(..)=>"Đang kiểm tra và lưu phiếu cùng ảnh",Job::SyncPending|Job::Send(..)=>"Đang gửi phiếu và ảnh lên Google",Job::SyncEdits|Job::Edit(..)|Job::RetryEdit(..)|Job::RebaseEdit(..)=>"Đang lưu và đồng bộ chỉnh sửa",Job::Pull(true,..)|Job::RefreshSource(..)=>"Đang đồng bộ danh mục SKU",Job::Pull(false,..)=>"Đang đồng bộ danh sách hư hỏng",Job::PullBoth(..)=>"Đang đồng bộ danh mục và hư hỏng",Job::PrepareExport(true)=>"Đang tải dữ liệu mới nhất để xuất BBBG",Job::PrepareExport(false)=>"Đang tải dữ liệu mới nhất để xuất Excel",Job::Export(true,..)=>"Đang tạo biên bản bàn giao theo ca",Job::Export(false,..)=>"Đang tải ảnh và tạo file Excel",Job::Trash(..)=>"Đang tải thùng rác",Job::Restore(..)=>"Đang khôi phục phiếu",Job::Delete(..)|Job::DeleteMany(..)=>"Đang chuyển phiếu vào thùng rác",Job::AdminRead(..)=>"Đang tải lịch sử",Job::FlushAudit=>"Đang đồng bộ lịch sử chờ",Job::Logs(true)=>"Đang gửi nhật ký hệ thống",Job::Logs(false)=>"Đang đọc nhật ký local",Job::ViewImage(..)|Job::SaveImage(..)=>"Đang tải ảnh hiện trạng",Job::Import(..)=>"Đang phân tích Excel danh mục",Job::CommitCatalog(..)=>"Đang cập nhật danh mục",Job::Usage(..)=>"Đang tổng hợp usage",Job::QueueList|Job::EditList=>"Đang đọc hàng đợi local",Job::OpenLogs=>"Đang mở thư mục nhật ký",_=>"Đang thực hiện yêu cầu quản trị"};let saving=matches!(&job,Job::Save(..));if self.worker.as_ref().unwrap().0.send(job).is_ok(){self.busy=true;self.worker_background=false;self.saving=saving;self.requests+=count;self.status=label.into();}else{self.worker=None;self.clear();self.status="Luồng kết nối đã dừng".into();}
 }
 fn send_background(&mut self,job:Job,ctx:&egui::Context){
  if self.busy{return}
  let old=self.status.clone();let job=if matches!(&job,Job::QueueList|Job::EditList|Job::Logs(false)){job}else{Job::Automatic(Box::new(job))};self.send(job,ctx);
  if self.busy{self.worker_background=true;self.status=old;}
 }
 fn launch_read(&mut self,kind:ReadKind,ctx:&egui::Context){
  if self.read_inflight{return}
  let Some(p)=self.profile.as_ref()else{return};if p.role!="device"{return}
  if self.read_worker.is_none(){let(a,b)=mpsc::channel();let(c,d)=mpsc::channel();let context=ctx.clone();std::thread::spawn(move||read_worker(b,c,context));self.read_worker=Some((a,d));}
  let automatic=!matches!(&kind,ReadKind::Local)&&!self.manual_read&&(!matches!(&kind,ReadKind::FullPlan|ReadKind::FullExecute(..))||self.full_auto_bootstrap);let req=ReadRequest{uid:p.username.clone(),owner:self.web_owner_uid().is_some(),kind,automatic};
  if self.read_worker.as_ref().unwrap().0.send(req).is_ok(){self.read_inflight=true;self.web_revision=self.web_revision.wrapping_add(1);}else{self.read_worker=None;self.next_read=Instant::now()+Duration::from_secs(30);}
 }
 fn sync_period(&self)->u64{if self.background{900}else{300}}
 fn request_read(&mut self,products:bool,reports:bool,trash:bool,audit:bool,logs:bool){
  if !auto_enabled()&&!self.manual_read{self.catalog_refresh=false;self.report_refresh=false;self.read_trash_due=false;self.read_audit_due=false;self.audit_more=false;self.log_more=false;self.next_log_read=Instant::now()+Duration::from_secs(3600);}self.manual_read=true;self.catalog_refresh|=products;self.report_refresh|=reports;self.read_trash_due|=trash;self.read_audit_due|=audit;
  if logs{self.next_log_read=Instant::now();}self.next_read=Instant::now();
 }
 fn tick_reads(&mut self,ctx:&egui::Context){
  let progress=self.full_progress.load(std::sync::atomic::Ordering::Relaxed);if self.full_running&&progress!=self.full_seen{self.full_seen=progress;}
  let answer=self.read_worker.as_ref().map(|(_,rx)|rx.try_recv());
  match answer{
   Some(Ok((req,result)))=>{
    self.read_inflight=false;self.web_revision=self.web_revision.wrapping_add(1);
    if !self.profile.as_ref().is_some_and(|p|p.username==req.uid){return}
    match result{
     Ok(mut u)=>{
      let mut dirty=false;if matches!(&req.kind,ReadKind::Data{..}){let changed=u.products.as_ref().is_some_and(|(_,p)|!p.changes.is_empty())||u.reports.as_ref().is_some_and(|(_,p)|!p.changes.is_empty())||u.trash.is_some()||u.audit_changed;self.idle_cycles=if changed{0}else{self.idle_cycles.saturating_add(1)};self.next_refresh=Instant::now()+Duration::from_secs(self.sync_period());self.next_read=Instant::now()+Duration::from_secs(3);}if matches!(&req.kind,ReadKind::Data{..}|ReadKind::FullExecute(..)|ReadKind::FullAuto){self.last_sync_at=Some(chrono::Utc::now().to_rfc3339());dirty=true;}
      if matches!(&req.kind,ReadKind::FullPlan|ReadKind::FullExecute(..)){
       self.full_running=false;dirty=true;
       if self.full_cancel.load(std::sync::atomic::Ordering::Relaxed){self.full_plan=None;self.full_auto_bootstrap=false;self.full_auto_due=false;self.next_image_read=Instant::now()+Duration::from_secs(300);self.full_status="Đã dừng đồng bộ; giữ dữ liệu đã tải".into();}
       else if let Some(p)=u.full_plan.take(){if self.full_auto_bootstrap{self.full_status="Đang tự động đồng bộ theo phạm vi".into();self.full_running=true;self.full_request=Some(ReadKind::FullExecute(p,self.full_cancel.clone(),self.full_progress.clone()));}else{self.full_auto_bootstrap=false;self.full_status=if matches!(&req.kind,ReadKind::FullExecute(..)){"Dung lượng hoặc quyền đã thay đổi; xác nhận lại".into()}else{"Đã kiểm tra dung lượng".into()};self.full_plan=Some(p);}}
       if let Some(v)=u.full_finished.take(){self.full_auto_bootstrap=false;self.full_plan=None;self.full_status=if v["missing_remote"].as_u64().unwrap_or(0)>0{format!("Đã tải dữ liệu còn khả dụng; {} ảnh nguồn thiếu, chưa hoàn tất",v["missing_remote"])}else{format!("Đã đồng bộ theo kế hoạch; tải mới {} ảnh. Tự đồng bộ thay đổi đã bật.",v["downloaded"])};self.full_auto_due=true;}
      }
      if matches!(&req.kind,ReadKind::FullAuto){self.full_auto_due=u.image_more;self.next_image_read=Instant::now()+Duration::from_secs(if u.image_more{15}else{120});}
      if matches!(&req.kind,ReadKind::Local)||u.reports.as_ref().is_some_and(|(_,p)|!p.changes.is_empty())||u.trash.is_some(){self.full_auto_due=true;}
      if req.owner&&u.owner==Some(false){crate::device::set_ever_owner(false);crate::device::clear_owner_lease();self.archive_revision=self.archive_revision.wrapping_add(1);self.log_revision=self.log_revision.wrapping_add(1);dirty=true;}
      if let Some(s)=u.snapshot.take(){
       if s.product_cursor>=self.product_cursor{dirty|=self.products!=s.products||self.product_more==s.products_complete;self.products=s.products;self.product_cursor=s.product_cursor;self.product_more=!s.products_complete;}
       if s.report_cursor>=self.report_cursor||u.reconciled{dirty|=self.reports!=s.reports||self.report_more==s.reports_complete;self.reports=s.reports;self.report_cursor=s.report_cursor;self.report_more=!s.reports_complete;self.report_loaded=s.reports_complete;}
      }
      for (is_product,part) in [(true,u.products),(false,u.reports)]{
       if let Some((after,page))=part{
        let current=if is_product{self.product_cursor}else{self.report_cursor};
        if current==after{
         dirty|=!page.changes.is_empty()||if is_product{self.product_more!=page.more||!page.sku_source.is_null()&&self.sku_source!=page.sku_source}else{self.report_more!=page.more};
         let old=self.status.clone();self.apply_page(is_product,page);self.status=old;
        }else if current<page.cursor{self.read_local_needed=true;}
       }
      }
      if let Some(v)=u.trash{if let Ok((rows,next,days))=view_trash(&v){dirty|=self.trash_rows!=rows||self.trash_next!=next||self.trash_retention!=days;self.trash_rows=rows;self.trash_next=next;self.trash_retention=days;}}
      if u.audit_changed&&crate::device::ever_owner(){self.archive_revision=self.archive_revision.wrapping_add(1);dirty=true;}
      if u.log_changed&&crate::device::ever_owner(){self.log_revision=self.log_revision.wrapping_add(1);dirty=true;}
      match req.kind{ReadKind::Local=>{},ReadKind::Data{audit,..}=>{if audit{self.audit_more=u.audit_more;}},ReadKind::Logs=>{self.log_more=u.log_more;self.next_log_read=Instant::now()+Duration::from_secs(if u.log_more{15}else{3600});},ReadKind::FullPlan|ReadKind::FullExecute(..)|ReadKind::FullAuto=>{}}
      let status=if self.audit_more||self.log_more{"Đang bổ sung kho local lần đầu"}else{"Đã kiểm tra dữ liệu mới"};
      if self.sync_status!=status{self.sync_status=status.into();dirty=true;}
      if dirty{self.web_revision=self.web_revision.wrapping_add(1);}
     }
     Err(e)=>{
      if matches!(&req.kind,ReadKind::FullPlan|ReadKind::FullExecute(..)){self.full_running=false;self.full_auto_bootstrap=false;self.full_plan=None;self.full_status=e.clone();self.next_image_read=Instant::now()+Duration::from_secs(300);self.read_local_needed=true;}
      if matches!(&req.kind,ReadKind::FullAuto){self.full_auto_due=true;self.next_image_read=Instant::now()+Duration::from_secs(300);self.full_status=format!("Ảnh mới chờ đồng bộ: {e}");}
      if e.starts_with("AUTH_REVOKED:"){crate::device::set_ever_owner(false);crate::device::clear_owner_lease();if let Ok(id)=crate::device::identity(){id.forget_approval();}let draft=std::mem::take(&mut self.input);self.clear();self.input=draft;self.status=e.clone();self.next_device=Instant::now()+crate::device::retry_interval();}
      else if e.contains("OWNER_HISTORY_REQUIRED"){crate::device::set_ever_owner(false);crate::device::clear_owner_lease();self.audit_more=false;self.log_more=false;}
      else if e.starts_with("NETWORK_UNAVAILABLE:")&&!matches!(&req.kind,ReadKind::Logs){self.note_network_failure();}
      if let ReadKind::Data{products,reports,trash,audit}=&req.kind{self.catalog_refresh|=*products;self.report_refresh|=*reports;self.read_trash_due|=*trash;self.read_audit_due|=*audit;}
      self.sync_status=format!("Giữ dữ liệu local: {e}");self.next_read=Instant::now()+Duration::from_secs(quota_wait().max(30));if !auto_enabled(){self.manual_read=false;self.catalog_refresh=false;self.report_refresh=false;self.read_trash_due=false;self.read_audit_due=false;self.audit_more=false;self.log_more=false;}self.next_log_read=Instant::now()+Duration::from_secs(60);self.web_revision=self.web_revision.wrapping_add(1);
     }
    }
   }
   Some(Err(mpsc::TryRecvError::Disconnected))=>{self.read_worker=None;self.read_inflight=false;self.next_read=Instant::now()+Duration::from_secs(30);}
   _=>{}
  }
  if self.read_inflight||self.profile.as_ref().is_none_or(|p|p.role!="device"){return}
  if self.read_local_needed{self.read_local_needed=false;self.launch_read(ReadKind::Local,ctx);return;}
  if self.offline||quota_wait()>0||Instant::now()<self.next_read{return}
  if self.full_request.is_some(){if !self.full_auto_bootstrap||lane_wait(RequestClass::Bootstrap)==0{if let Some(kind)=self.full_request.take(){self.launch_read(kind,ctx);return}}}
  if !auto_enabled()&&!self.manual_read{return}
  if self.manual_read&&(self.manual_edits||self.busy){return}
  let regular_allowed=self.manual_read||lane_wait(RequestClass::Regular)==0;
  let now=Instant::now();let due=auto_enabled()&&now>=self.next_refresh;
  if auto_enabled()&&now>=self.next_catalog_check{self.next_catalog_check=now+Duration::from_secs(3600);self.catalog_refresh=true;}
  if due{self.next_refresh=now+Duration::from_secs(self.sync_period());self.report_refresh=true;}
  if auto_enabled()&&now>=self.next_archive_read{self.next_archive_read=now+Duration::from_secs(900);self.read_trash_due=true;self.read_audit_due=true;}
  let owner=self.web_owner_uid().is_some();
  let products=self.catalog_refresh;let reports=self.report_refresh;let trash=self.read_trash_due;let audit=owner&&(self.read_audit_due||self.audit_more);
  if regular_allowed&&(products||reports||trash||audit){self.read_trash_due=false;self.read_audit_due=false;self.launch_read(ReadKind::Data{products,reports,trash,audit},ctx);return}
  if regular_allowed&&owner&&now>=self.next_log_read{self.launch_read(ReadKind::Logs,ctx);return;}
  self.manual_read=false;if !auto_enabled(){return}
  if now>=self.next_image_read&&!self.full_running&&self.full_plan.is_none(){let reconcile=self.profile.as_ref().is_some_and(|p|crate::full_sync::enabled(&p.username)&&crate::full_sync::reconciliation_due(&p.username));if !self.full_auto_due&&!reconcile{self.next_image_read=now+Duration::from_secs(300);return}let enabled=!reconcile&&self.profile.as_ref().is_some_and(|p|crate::full_sync::enabled(&p.username));if enabled{if regular_allowed{self.launch_read(ReadKind::FullAuto,ctx);}}else if lane_wait(RequestClass::Bootstrap)==0{self.full_auto_bootstrap=true;self.full_running=true;self.full_cancel=Default::default();self.full_progress=Default::default();self.full_seen=0;self.full_status="Đang kiểm tra dung lượng đồng bộ tự động".into();self.web_revision=self.web_revision.wrapping_add(1);self.launch_read(ReadKind::FullPlan,ctx);}}
 }
 fn start_local_save(&mut self,input:Input,ctx:&egui::Context)->R<()>{
  if self.local_save.is_some(){return Err("Đang lưu phiếu local".into())}
  let p=self.profile.as_ref().ok_or("Máy chưa được duyệt")?;let uid=p.username.clone();let username=p.username.clone();
  let(a,b)=mpsc::channel();let context=ctx.clone();self.local_save=Some(b);self.web_revision=self.web_revision.wrapping_add(1);
  std::thread::spawn(move||{let result=(||{let id=crate::device::identity()?;if id.id!=uid{return Err("ID máy không khớp".into())}id.business_approval_age()?;save_local_report(&uid,&username,input)})();let _=a.send(result);context.request_repaint();});
  Ok(())
 }
 fn tick_local_save(&mut self){
  let result=self.local_save.as_ref().map(|r|r.try_recv());
  match result{
   Some(Ok(r))=>{self.local_save=None;self.web_revision=self.web_revision.wrapping_add(1);match r{Ok((rows,msg))=>{if self.profile.is_some(){self.pending=rows;self.reload_queue=true;self.web_save_counter=self.web_save_counter.wrapping_add(1);self.next_sync=Instant::now()+Duration::from_secs(5);let shift=self.input.shift.clone();self.input=Input::default();self.input.shift=shift;self.status=msg;}},Err(e)=>self.status=e}},
   Some(Err(mpsc::TryRecvError::Disconnected))=>{self.local_save=None;self.status="Luồng lưu local đã dừng".into();self.web_revision=self.web_revision.wrapping_add(1);}
   _=>{}
  }
 }
 fn receive(&mut self,ctx:&egui::Context){
  let event=self.worker.as_ref().map(|(_,rx)|rx.try_recv());
  match event{
   Some(Ok(event))=>{let background=self.worker_background;let old_status=self.status.clone();let done=!matches!(&event,Event::Permissions(_)|Event::Progress(_)|Event::CachedTrash(..));let preserve=background&&!matches!(&event,Event::Error(_)|Event::ConnectionLost(_)|Event::SessionInvalid(_));self.web_revision=self.web_revision.wrapping_add(1);if done{self.busy=false;self.worker_background=false;self.saving=false;}match event{
    Event::Progress(msg)=>self.status=msg,
    Event::CachedTrash(rows,next,days)=>{self.trash_rows=rows;self.trash_next=next;self.trash_retention=days;},
    Event::DevicePending(msg)=>{self.status=msg;self.next_device=Instant::now()+crate::device::retry_interval();},
    Event::ConnectionLost(msg)=>{self.note_network_failure();self.status=msg;self.load_edits=true;},
    Event::Trash(rows,next,days)=>{self.trash_rows=rows;self.trash_next=next;self.trash_retention=days;self.status="Đã tải thùng rác".into();},
    Event::Permissions(p)=>{if self.profile.is_some(){if !p.read{self.export_plan=None;self.selected_reports.clear();self.delete_many.clear();self.reports.clear();self.report_loaded=false;self.edit=None;self.edit_confirm=false;self.image_report=None;self.view_image=None;self.edit_queue.clear();}if !business(&p){self.admin_rows.clear();self.admin_view=false;self.delete_target=None;self.delete_password.clear();}if !p.entry{self.pending.clear();self.auto_sync=false;self.confirm=None;}if !p.entry&&self.entry_view{self.entry_view=false;self.show_products=!p.read&&p.import;self.account_view=!p.read&&!p.import;}if !self.entry_view&&!self.admin_view&&!self.account_view&&((self.show_products&&!p.import)||(!self.show_products&&!p.read)){self.show_products=p.import;self.account_view=!p.read&&!p.import;}self.profile=Some(p);}ctx.request_repaint();},
    Event::Login(p,cached,offline)=>{let draft=std::mem::take(&mut self.input);self.clear();self.input=draft;self.report_days=crate::cache::Cache::open().and_then(|c|c.report_days(&p.username)).unwrap_or(0);self.offline=offline;self.auto_sync=!offline;self.catalog_refresh=!offline;self.report_refresh=!offline&&p.read;self.load_edits=p.read;self.audit_due=!offline;self.usage_due=!offline;self.logs_due=!offline;self.products=cached.products;self.reports=cached.reports;self.product_cursor=cached.product_cursor;self.report_cursor=cached.report_cursor;self.product_more=!cached.products_complete;self.report_more=!cached.reports_complete;self.report_loaded=cached.reports_complete;self.next_refresh=Instant::now();self.next_catalog_check=Instant::now();self.status=format!("Thiết bị đã duyệt: {} | dữ liệu local đã nạp",p.username);self.entry_view=p.entry;self.show_products=!p.read&&p.import;self.account_view=!p.entry&&!p.read&&!p.import;self.profile=Some(p);if offline{self.status="Offline · Nhập và sửa dữ liệu trên máy".into();self.next_device=Instant::now();}self.send(Job::QueueList,ctx);}
    Event::Reconnected(p,cached)=>{self.network_fault=false;self.network_failures=0;self.report_days=crate::cache::Cache::open().and_then(|c|c.report_days(&p.username)).unwrap_or(0);self.offline=false;self.next_sync=Instant::now();self.next_edit=Instant::now();self.auto_sync=true;self.catalog_refresh=true;self.report_refresh=p.read;self.load_edits=p.read;self.audit_due=true;self.usage_due=true;self.logs_due=true;self.products=cached.products;self.reports=cached.reports;self.product_cursor=cached.product_cursor;self.report_cursor=cached.report_cursor;self.product_more=!cached.products_complete;self.report_more=!cached.reports_complete;self.report_loaded=cached.reports_complete;self.read_local_needed=true;self.next_refresh=Instant::now();self.next_catalog_check=Instant::now();self.profile=Some(p);self.status="Đã xác minh lại ID máy online".into();self.send(Job::QueueList,ctx);},
    Event::SessionInvalid(msg)=>{crate::device::set_ever_owner(false);let draft=self.input.clone();self.clear();self.input=draft;self.status=msg;self.next_device=Instant::now()+crate::device::retry_interval();},
    Event::Logout=>{self.clear();self.status="Đã đăng xuất".into();}
    Event::Error(e)=>{self.network_fault=false;if !background{self.audit_due=false;}if e.starts_with("SYNC_PAUSED:")||e.starts_with("QUOTA_BACKOFF:")||e.starts_with("AUTO_COOLDOWN:"){self.reload_queue=true;self.load_edits=true;}self.status=e;},
    Event::LogStatus(msg)=>self.logs_status=msg,
    Event::UsageReady(v,msg)=>{if !v.is_null(){self.usage_aggregate=v;}self.usage_status=msg;},
    Event::ExportPrepared(plan,cursor)=>{if let Some(c)=cursor.filter(|c|*c>=self.report_cursor){self.reports=plan.rows.iter().map(|r|(string(r,"report_id"),r.clone())).collect();self.report_cursor=c;self.report_loaded=true;self.report_more=false;self.report_refresh=false;self.next_report_check=Instant::now()+Duration::from_secs(60);}self.export_dates.clear();let today=chrono::Local::now().format("%Y-%m-%d").to_string();let default=plan.choices.iter().find(|x|x["date"]==today).or_else(||plan.choices.first());if let Some(d)=default{self.export_dates.insert(string(d,"date"));}self.export_picker_shift="Tất cả".into();self.export_local_confirm=false;self.status=if plan.local{plan.warning.clone()}else{"Đã nhận dữ liệu mới nhất; chọn ngày và ca xuất".into()};self.export_plan=Some(plan);},
    Event::Exported(e)=>self.status=e,
    Event::AccountChanged(msg)=>{self.account_value.clear();self.account_password.clear();self.account_confirm=false;self.status=msg;},
    Event::UserSaved(msg)=>{self.user_draft=None;self.admin_password.clear();self.admin_confirm=false;self.admin_rows.clear();self.status=msg;},
    Event::ImageReady(img,label)=>{#[cfg(all(windows,feature="webview"))] {self.web_image=crate::webview::color_image(&img).ok();}let tex=ctx.load_texture("report_photo",img,egui::TextureOptions::LINEAR);self.view_image=Some((tex,label));self.image_zoom=1.;self.status="Đã tải ảnh".into();},
    Event::EditQueue(rows,msg,clear)=>{if msg.contains("NETWORK_UNAVAILABLE:"){self.note_network_failure();}self.edit_queue=rows;if clear{self.web_edit_counter=self.web_edit_counter.wrapping_add(1);self.edit=None;self.edit_confirm=false;}if !self.offline&&!msg.starts_with("Đã tải"){self.report_refresh=true;self.read_audit_due=true;self.next_refresh=Instant::now();}self.status=msg;},
    Event::LocalSkuSaved(rows,msg)=>{self.local_skus=rows;self.import_confirm=false;self.sku_approve=None;if msg.starts_with("Đã xác nhận"){self.catalog_refresh=true;}self.status=msg;},
    Event::AuditDeleted(msg)=>{self.audit_delete_confirm=false;self.audit_password.clear();self.admin_rows.clear();self.status=msg;},
    Event::AuditFlushed=>{self.audit_due=false;self.status="Đã đồng bộ nhật ký chờ".into();},
    Event::Deleted(msg)=>{self.restore_target=None;if self.profile.as_ref().is_none_or(|p|p.role!="device"){self.trash_rows.clear();self.trash_next=None;}self.selected_reports.clear();self.delete_many.clear();self.delete_target=None;self.delete_password.clear();self.report_refresh=true;self.read_trash_due=true;self.read_audit_due=true;self.next_refresh=Instant::now();self.status=msg;},
    Event::Edited(msg)=>{self.edit=None;self.edit_confirm=false;self.report_loaded=false;self.status=msg;},
    Event::ResetSent=>{self.reset_confirm=false;self.status="Nếu tài khoản hợp lệ, email đặt lại mật khẩu sẽ được gửi.".into();},
    Event::AdminData(audit,rows,next)=>{self.audit_view=audit;self.admin_rows=rows;self.audit_next=next;self.status="Đã tải dữ liệu quản trị.".into();},
    Event::ImportPreview(p)=>{self.import_preview=Some(p);self.import_choices.clear();self.import_confirm=false;self.import_batch=uuid::Uuid::new_v4().simple().to_string();self.status="Đã phân tích file SKU, chưa ghi dữ liệu".into();},
    Event::CatalogCommitted(msg)=>{self.import_preview=None;self.import_choices.clear();self.import_confirm=false;self.status=msg;self.catalog_refresh=true;self.product_more=true;self.next_catalog_check=Instant::now();},
    Event::Queue(items,msg)=>{self.pending=items;if msg.starts_with("Đã xử lý")&&!msg.contains("Dừng retry"){self.next_sync=Instant::now()+Duration::from_secs(30);self.report_refresh=self.profile.as_ref().is_some_and(|p|p.read);self.read_audit_due=true;self.next_refresh=Instant::now();self.audit_due=true;}if msg.starts_with("Đã lưu local:"){self.web_save_counter+=1;self.next_sync=Instant::now();let shift=self.input.shift.clone();self.input=Input::default();self.input.shift=shift;}self.status=msg;},
    Event::Page(products,page)=>self.apply_page(products,page),
    Event::Pages(products,reports)=>{self.apply_page(true,products);self.apply_page(false,reports);}

   }if preserve{self.status=old_status;}if done&&self.profile.is_some(){if let Some(job)=self.queued_foreground.take(){self.send(job,ctx);}}}
   Some(Err(mpsc::TryRecvError::Disconnected))=>{self.worker=None;self.busy=false;self.clear();self.status="Luồng kết nối đã dừng".into();}
   _=>{if self.busy{ctx.request_repaint_after(Duration::from_millis(200));}}
  }
 }
 fn apply_page(&mut self,products:bool,page:Page){
     if page.cursor<if products{self.product_cursor}else{self.report_cursor}{return;}
     if products{
      if !page.sku_source.is_null(){self.sku_source=page.sku_source.clone();}
      for r in page.changes{let id=string(&r,"sku");if !id.is_empty(){self.products.insert(id,r);}}
      self.product_cursor=page.cursor;self.product_more=page.more;if !page.more{self.catalog_refresh=false;}
     }else{
      for c in page.changes{let id=string(&c["report"],"report_id");if !id.is_empty(){if enabled(&c,"deleted"){self.reports.remove(&id);}else{let mut r=c["report"].clone();r["_images"]=c["images"].clone();self.reports.insert(id,r);}}}
      self.report_cursor=page.cursor;self.next_report_check=Instant::now()+Duration::from_secs(60);self.report_more=page.more;self.report_loaded=!page.more;if !page.more{self.report_refresh=false;}
     }
     self.status=if page.more{"Đã nhận một trang. Bấm tải tiếp để lấy phần còn lại.".into()}else{"Đã nhận dữ liệu thay đổi.".into()};
    
 }
 pub fn logged_in(&self)->bool{self.profile.is_some()}
 pub fn header_status(&self)->String{match &self.profile{Some(p)=>format!("ID máy: {} | Google: {}",p.username,if self.offline{"Offline"}else{"Online"}),None=>String::new()}}
 pub fn connection_header(&self,ui:&mut egui::Ui){
   if let Some(p)=&self.profile{let(r,_)=ui.allocate_exact_size(egui::vec2(17.,17.),egui::Sense::hover());crate::design::icon(ui.painter(),r,"device",crate::design::TEXT);ui.label(format!("ID máy: {}",p.username));ui.separator();crate::design::status(ui,!self.offline,if self.offline{"Google Offline"}else{"Google Online"});}else{crate::design::status(ui,false,"Chờ xác minh thiết bị");}
 }
 pub fn status_strip(&self,ui:&mut egui::Ui){
  ui.horizontal(|ui|{crate::design::status(ui,!self.busy&&!self.offline&&self.profile.is_some(),if self.busy{"Đang xử lý"}else if self.offline{"Offline"}else if self.profile.is_none(){"Chờ duyệt"}else{"Sẵn sàng"});ui.add_sized([(ui.available_width()-240.).max(80.),24.],egui::Label::new(&self.status).truncate()).on_hover_text(&self.status);ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{ui.label(format!("Dữ liệu chờ đồng bộ: {}",self.pending.iter().filter(|p|p.status!="SYNCED").count()+self.edit_queue.iter().filter(|(_,_,s,_)|s!="SYNCED").count()));});});
 }
 pub fn tabs(&mut self,ui:&mut egui::Ui,ctx:&egui::Context,settings:&mut bool,owner:&mut bool){
  let Some(p)=self.profile.clone() else{return;};let mut change=None;let active=!*settings&&!*owner;
  use crate::design::tab;
  if p.entry&&tab(ui,active&&self.entry_view,"entry","Nhập hư hỏng",true).clicked(){change=Some(0);}
  if p.read&&tab(ui,active&&!self.trash_view&&!self.entry_view&&!self.admin_view&&!self.account_view&&!self.logs_view&&!self.show_products,"list","Danh sách đã nhập",true).clicked(){change=Some(1);}
  if p.import&&tab(ui,active&&!self.trash_view&&!self.entry_view&&!self.admin_view&&!self.account_view&&!self.logs_view&&self.show_products,"box","Danh mục SKU",true).clicked(){change=Some(2);}
  if tab(ui,*settings&&!*owner,"settings","Cài đặt",true).clicked(){*settings=true;*owner=false;}
  if crate::device::ever_owner()&&business(&p)&&tab(ui,active&&self.admin_view&&self.audit_view,"history","Lịch sử",!self.offline&&!self.busy).clicked(){change=Some(4);}
  if crate::device::ever_owner()&&tab(ui,active&&self.logs_view,"logs","Nhật ký hệ thống",true).clicked(){change=Some(6);}
  if tab(ui,active&&self.trash_view,"trash","Thùng rác",!self.offline&&!self.busy).clicked(){change=Some(7);}
  if let Some(tab)=change{
   *settings=false;*owner=false;self.trash_view=tab==7;if self.trash_view{self.send(Job::Trash(1),ctx);}self.entry_view=tab==0;self.admin_view=matches!(tab,3|4);self.account_view=tab==5;self.logs_view=tab==6;if self.logs_view{self.send(Job::Logs(false),ctx);}
   if matches!(tab,1|2){self.show_products=tab==2;self.filter.clear();}
   if self.admin_view{let audit=tab==4;if self.audit_view!=audit{self.admin_rows.clear();self.user_draft=None;self.admin_confirm=false;self.admin_password.clear();self.audit_delete_confirm=false;self.audit_password.clear();}self.audit_view=audit;self.send(Job::AdminRead(audit,None),ctx);}
  }
 }
 fn preview_entry(&mut self,ctx:&egui::Context){
  if self.entry_selected>=self.input.paths.len(){self.entry_selected=self.input.paths.len().saturating_sub(1);}
  let selected=self.input.paths.get(self.entry_selected).cloned();
  if selected!=self.preview_path{
   self.preview_path=selected.clone();self.entry_photo=None;self.preview_rx=None;self.preview_error.clear();
   if let Some(path)=selected{let (tx,rx)=mpsc::channel();self.preview_rx=Some(rx);let ctx=ctx.clone();std::thread::spawn(move||{
    let result=(||->R<egui::ColorImage>{let meta=std::fs::metadata(&path).map_err(|e|e.to_string())?;if meta.len()>32*1024*1024{return Err("Ảnh vượt giới hạn xem".into())}
     let mut reader=image::ImageReader::open(&path).map_err(|e|e.to_string())?.with_guessed_format().map_err(|e|e.to_string())?;
     let mut lim=image::Limits::default();lim.max_image_width=Some(12000);lim.max_image_height=Some(12000);lim.max_alloc=Some(256*1024*1024);reader.limits(lim);
     let img=reader.decode().map_err(|_|"Không hỗ trợ xem định dạng này; ảnh gốc vẫn được giữ")?.thumbnail(1600,1600).to_rgba8();
     Ok(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize,img.height() as usize],img.as_raw()))
    })();let _=tx.send(result);ctx.request_repaint();
   });}
  }
  if let Some(rx)=&self.preview_rx{match rx.try_recv(){Ok(Ok(img))=>{self.entry_photo=Some(ctx.load_texture("entry_preview",img,egui::TextureOptions::LINEAR));self.preview_rx=None;},Ok(Err(e))=>{self.preview_error=e;self.preview_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.preview_error="Không đọc được ảnh".into();self.preview_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
 }
 fn paste_photo(&mut self,ctx:&egui::Context){
  if self.saving||self.paste_rx.is_some()||self.input.paths.len()>=5{return;}
  self.paste_rx=Some(Self::clipboard_job(ctx));
 }
 fn clipboard_job(ctx:&egui::Context)->mpsc::Receiver<R<std::path::PathBuf>>{
  let (tx,rx)=mpsc::channel();let ctx=ctx.clone();
  std::thread::spawn(move||{let r=(||->R<std::path::PathBuf>{
   let mut cb=arboard::Clipboard::new().map_err(|_|"Không mở được Clipboard")?;
   let im=cb.get_image().map_err(|_|"Clipboard không có hình ảnh")?;
   if im.width==0||im.height==0||im.width>12000||im.height>12000||im.bytes.len()>256*1024*1024{return Err("Ảnh Clipboard vượt giới hạn".into())}
   let root=crate::storage::path("drafts")?;
   std::fs::create_dir_all(&root).map_err(|e|e.to_string())?;
   let path=root.join(format!("clipboard-{}.png",uuid::Uuid::new_v4().simple()));
   let img=image::RgbaImage::from_raw(im.width as u32,im.height as u32,im.bytes.into_owned()).ok_or("Ảnh Clipboard không hợp lệ")?;
   img.save(&path).map_err(|e|e.to_string())?;Ok(path)
  })();let _=tx.send(r);ctx.request_repaint();});rx
 }
 fn entry(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  if let Some(rx)=&self.paste_rx{match rx.try_recv(){
   Ok(Ok(path))=>{if self.input.paths.len()<5{self.input.paths.push(path);self.entry_selected=self.input.paths.len()-1;self.status="Đã dán ảnh".into();}self.paste_rx=None;},
   Ok(Err(e))=>{self.status=e;self.paste_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.status="Không đọc được Clipboard".into();self.paste_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if !ctx.wants_keyboard_input()&&ctx.input(|i|i.modifiers.ctrl&&i.key_pressed(egui::Key::V)){self.paste_photo(ctx);}

  self.preview_entry(ctx);
  let available=ui.available_width();let left=(available*0.43-8.).max(300.);let right=(available-left-16.).max(300.);
  ui.horizontal_top(|ui|{
   ui.allocate_ui_with_layout(egui::vec2(left,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
    ui.set_width(left);ui.set_max_width(left);
    ui.add_enabled_ui(!self.saving,|ui|{
     let units:std::collections::BTreeSet<String>=self.products.values().map(|v|string(v,"base_unit")).filter(|x|!x.is_empty()).collect();
     let product=self.products.get(self.input.sku.trim());
     let name=product.map(|v|string(v,"product_name")).unwrap_or_default();
     let base=product.map(|v|string(v,"base_unit")).unwrap_or_default();
     crate::design::section(ui,"box","1. Thông tin sản phẩm",|ui|{ui.set_width(left-34.);
      let label_width=(left*0.35).max(145.);let field=(left-label_width-55.).max(95.);
      egui::Grid::new("product_input").num_columns(2).min_col_width(label_width).spacing([12.,10.]).show(ui,|ui|{
       ui.label("SKU *");if crate::design::field(ui,&mut self.input.sku,field,true).changed(){self.input.base_override=None;}ui.end_row();
       ui.label("Tên sản phẩm");let mut text=name.clone();crate::design::field(ui,&mut text,field,false);ui.end_row();
       ui.label("Base Units");let mut text=self.input.base_override.as_ref().filter(|x|!x.is_empty()).cloned().unwrap_or_else(||base.clone());crate::design::field(ui,&mut text,field,false);ui.end_row();
       ui.label("Điều chỉnh Base Units");let mut on=self.input.base_override.is_some();if ui.checkbox(&mut on,"Thay đổi Base Units nếu thực tế không giống hệ thống").changed(){self.input.base_override=if on{Some(String::new())}else{None};}ui.end_row();
       if let Some(v)=self.input.base_override.as_mut(){ui.label("Base Units thực tế");egui::ComboBox::from_id_salt("actual_base").selected_text(if v.is_empty(){"Chọn Base Units"}else{v.as_str()}).show_ui(ui,|ui|{for unit in &units{ui.selectable_value(v,unit.clone(),unit);}});ui.end_row();}
      });
      if !self.input.sku.is_empty()&&name.is_empty(){ui.colored_label(egui::Color32::from_rgb(160,35,35),"Sản phẩm không có trong cơ sở dữ liệu, hãy kiểm tra lại.");}
     });
     ui.add_space(4.);
     crate::design::section(ui,"tag","2. Thông tin phát hiện hư hỏng",|ui|{ui.set_width(left-34.);
      let label_width=(left*0.35).max(145.);let field=(left-label_width-55.).max(95.);
      egui::Grid::new("occurrence_input").num_columns(2).min_col_width(label_width).spacing([12.,10.]).show(ui,|ui|{
       ui.label("Vị trí phát hiện *");let loc=crate::design::field(ui,&mut self.input.location,field,true);if loc.lost_focus(){if let Ok(v)=queue::normalize_location(&self.input.location){self.input.location=v;}}ui.end_row();
       ui.label("Ngày phát hiện *");if let Ok(mut date)=chrono::NaiveDate::parse_from_str(&self.input.date,"%Y-%m-%d"){if ui.add(egui_extras::DatePickerButton::new(&mut date).format("%d/%m/%Y")).changed(){self.input.date=date.format("%Y-%m-%d").to_string();}}else{ui.text_edit_singleline(&mut self.input.date);}ui.end_row();
       ui.label("Giờ phát hiện *");ui.horizontal(|ui|{crate::design::time(ui,"entry_hour",&mut self.input.hour,24);ui.label(":");crate::design::time(ui,"entry_min",&mut self.input.minute,60);});ui.end_row();
       ui.label("Số lượng hư hỏng *");crate::design::field(ui,&mut self.input.qty,field,true);ui.end_row();
       ui.label("Ca nhập thông tin thực tế *");ui.horizontal(|ui|{ui.radio_value(&mut self.input.shift,"Ca 1".into(),"Ca 1");ui.radio_value(&mut self.input.shift,"Ca 2".into(),"Ca 2");});ui.end_row();
      });
     });
     ui.add_space(4.);
     crate::design::section(ui,"save","4. Lưu và đồng bộ",|ui|{ui.set_width(left-34.);
      let valid=self.products.get(self.input.sku.trim()).is_some_and(|p|!string(p,"base_unit").is_empty())&&self.input.base_override.as_ref().is_none_or(|x|!x.is_empty())&&queue::normalize_location(&self.input.location).is_ok()&&chrono::NaiveDate::parse_from_str(&self.input.date,"%Y-%m-%d").is_ok()&&self.input.hour.parse::<u32>().is_ok_and(|n|n<24)&&self.input.minute.parse::<u32>().is_ok_and(|n|n<60)&&self.input.qty.parse::<u32>().is_ok_and(|n|n>0&&n<=999999999)&&matches!(self.input.shift.as_str(),"Ca 1"|"Ca 2");
      if crate::design::icon_button(ui,"send","Gửi thông tin hư hỏng",valid&&!self.busy,true,egui::vec2((left-34.).max(90.),50.)).clicked(){self.send(Job::Save(self.input.clone()),ctx);}
      if !valid{ui.colored_label(egui::Color32::from_rgb(160,35,35),"Vui lòng nhập đầy đủ thông tin bắt buộc (*).");}
      egui::Frame::new().fill(crate::design::HEADER).stroke(egui::Stroke::new(1_f32,crate::design::BORDER)).corner_radius(5).inner_margin(egui::Margin::same(12)).show(ui,|ui|{ui.set_width(ui.available_width());crate::design::status(ui,!self.busy,&self.status);});
     });
    });
   });
   ui.allocate_ui_with_layout(egui::vec2(right,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
    ui.set_width(right);ui.set_max_width(right);
    crate::design::section(ui,"image","3. Hình ảnh hiện trạng — tối đa 5 ảnh",|ui|{ui.set_width(right-34.);
     ui.add_enabled_ui(!self.saving,|ui|{
      ui.horizontal_wrapped(|ui|{
       if crate::design::icon_button(ui,"plus","Thêm ảnh",true,false,egui::vec2(135.,40.)).clicked(){if let Some(paths)=rfd::FileDialog::new().add_filter("Hình ảnh",&["jpg","jpeg","png","webp","heic","heif"]).pick_files(){let mut added=0;for path in paths{if self.input.paths.len()>=5{break;}if !self.input.paths.contains(&path){self.input.paths.push(path);added+=1;}}if added>0{self.entry_selected=self.input.paths.len()-1;}self.status=format!("{} / 5 ảnh",self.input.paths.len());}}
       if crate::design::icon_button(ui,"clipboard","Dán ảnh (Ctrl+V)",self.input.paths.len()<5&&self.paste_rx.is_none(),false,egui::vec2(180.,40.)).clicked(){self.paste_photo(ctx);}
       if crate::design::icon_button(ui,"trash","Xóa ảnh đã chọn",!self.input.paths.is_empty(),false,egui::vec2(180.,40.)).clicked(){if self.entry_selected<self.input.paths.len(){self.input.paths.remove(self.entry_selected);}}
      });
     });
     let area=egui::vec2((right-36.).max(90.),(ctx.screen_rect().height()-445.).clamp(200.,680.));
     egui::Frame::default().fill(egui::Color32::WHITE).stroke(egui::Stroke::new(1_f32,crate::design::BORDER)).corner_radius(4).show(ui,|ui|{
      ui.allocate_ui_with_layout(area,egui::Layout::centered_and_justified(egui::Direction::TopDown),|ui|{
       if let Some(tex)=&self.entry_photo{let size=tex.size_vec2();let scale=(area.x*0.72/size.x).min(area.y*0.75/size.y);ui.add(egui::Image::new((tex.id(),size*scale)));}else if self.preview_rx.is_some(){ui.spinner();}else{ui.label(egui::RichText::new(if self.preview_error.is_empty(){"Chưa chọn ảnh"}else{&self.preview_error}).color(egui::Color32::DARK_GRAY));}
      });
     });
     ui.label(format!("{} / 5 ảnh",self.input.paths.len()));
     egui::ScrollArea::vertical().id_salt("entry_images").max_height(120.).show(ui,|ui|{for (i,path) in self.input.paths.iter().enumerate(){if ui.selectable_label(self.entry_selected==i,format!("Ảnh {}: {}",i+1,path.file_name().unwrap_or_default().to_string_lossy())).clicked(){self.entry_selected=i;}}});
    });
   });
  });
  ui.collapsing("Đồng bộ và dữ liệu chờ",|ui|{
   ui.horizontal_wrapped(|ui|{if ui.add_enabled(!self.busy,egui::Button::new("Tải hàng đợi local")).clicked(){self.send(Job::QueueList,ctx);}if ui.add_enabled(!self.busy,egui::Button::new("Sao chép phiếu chưa gửi từ v1")).clicked(){self.migration_confirm=true;}});
  if self.migration_confirm{ui.label("ID máy không thay thế quyền sở hữu phiếu local của tài khoản cũ. Hoàn tất đồng bộ bằng bản cũ trước khi chuyển đổi.");ui.horizontal(|ui|{if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận sao chép")).clicked(){self.migration_confirm=false;self.send(Job::MigrateLegacy,ctx);}if ui.button("Hủy").clicked(){self.migration_confirm=false;}});}
  ui.separator();ui.heading("Hàng đợi của máy này");
 if ui.add_enabled(!self.offline,egui::Checkbox::new(&mut self.auto_sync,"Tự động gửi phiếu đã lưu lên Google")).changed(){self.next_sync=Instant::now();}
 if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Đồng bộ phiếu chờ")).clicked(){self.confirm=Some("__ALL__".into());}
  let mut choose=None;
  egui::ScrollArea::vertical().max_height(240.).show(ui,|ui|{
   for item in &self.pending{ui.horizontal(|ui|{ui.label(format!("{} | {} | {} ảnh | {}",item.sku,item.status,item.images,item.message));
   if ui.add_enabled(!self.busy&&!self.offline&&matches!(item.status.as_str(),"PENDING"|"ERROR"),egui::Button::new("Gửi Google")).clicked(){choose=Some(item.id.clone());}});}
  });
  if choose.is_some(){self.confirm=choose;}
  if let Some(id)=self.confirm.clone(){ui.separator();ui.label(if id=="__ALL__"{"Xác nhận đồng bộ phiếu chờ lên Google".into()}else{format!("Xác nhận ghi phiếu thật lên Google: {id}")});ui.horizontal(|ui|{
   if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận gửi")).clicked(){self.confirm=None;self.send(if id=="__ALL__"{Job::SyncPending}else{Job::Send(id)},ctx);}
   if ui.button("Hủy").clicked(){self.confirm=None;}
  });}
  });
 }
 fn edit_panel(&mut self,_ui:&mut egui::Ui,ctx:&egui::Context){
  if let Some((id,rx))=&self.edit_paste_rx{match rx.try_recv(){Ok(Ok(path))=>{if let Some(d)=self.edit.as_mut(){if &d.operation_id==id&&d.retained.len()+d.input.paths.len()<5{d.input.paths.push(path);self.status="Đã dán ảnh".into();}}self.edit_paste_rx=None;},Ok(Err(e))=>{self.status=e;self.edit_paste_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.edit_paste_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(d)=self.edit.as_mut(){
   let mut opened=true;let mut send=false;let mut cancel=false;let mut paste=false;
   egui::Window::new("Chỉnh sửa phiếu hư hỏng").id(egui::Id::new("edit_report_dialog")).open(&mut opened).anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO).default_width(460.).max_width(520.).max_height((ctx.screen_rect().height()-70.).max(300.)).collapsible(false).resizable(false).show(ctx,|ui|{ui.set_width(430.);
   egui::ScrollArea::vertical().max_height((ctx.screen_rect().height()-210.).clamp(180.,460.)).show(ui,|ui|{
   ui.add_enabled_ui(!self.busy&&!self.edit_confirm,|ui|{
    egui::Grid::new("edit_fields").num_columns(2).min_col_width(145.).spacing([12.,9.]).show(ui,|ui|{
     ui.label("SKU *");if crate::design::field(ui,&mut d.input.sku,260.,true).changed(){d.input.base_override=None;}ui.end_row();ui.label("Tên sản phẩm");let mut name=self.products.get(d.input.sku.trim()).map(|p|string(p,"product_name")).unwrap_or_default();crate::design::field(ui,&mut name,260.,false);ui.end_row();
     ui.label("Base Units *");let master=self.products.get(d.input.sku.trim()).map(|v|string(v,"base_unit")).unwrap_or_default();let mut actual=d.input.base_override.clone().unwrap_or_else(||master.clone());let before=actual.clone();let units:std::collections::BTreeSet<_>=self.products.values().map(|x|string(x,"base_unit")).chain(std::iter::once(actual.clone())).filter(|x|!x.is_empty()).collect();egui::ComboBox::from_id_salt("edit_base").width(260.).selected_text(&actual).show_ui(ui,|ui|{for unit in units{ui.selectable_value(&mut actual,unit.clone(),unit);}});if actual!=before{d.input.base_override=if actual==master{None}else{Some(actual)};}ui.end_row();
     ui.label("Ngày phát hiện");if let Ok(mut date)=chrono::NaiveDate::parse_from_str(&d.input.date,"%Y-%m-%d"){if ui.add(egui_extras::DatePickerButton::new(&mut date).format("%d/%m/%Y")).changed(){d.input.date=date.format("%Y-%m-%d").to_string();}}else{ui.text_edit_singleline(&mut d.input.date);}ui.end_row();
     ui.label("Giờ phát hiện *");ui.horizontal(|ui|{crate::design::time(ui,"edit_hour",&mut d.input.hour,24);ui.label(":");crate::design::time(ui,"edit_min",&mut d.input.minute,60);});ui.end_row();

     ui.label("Số lượng hư hỏng *");crate::design::field(ui,&mut d.input.qty,260.,true);ui.end_row();
     ui.label("Vị trí phát hiện *");crate::design::field(ui,&mut d.input.location,260.,true);ui.end_row();
    });
    ui.collapsing("Thông tin bổ sung / hình ảnh",|ui|{ui.horizontal(|ui|{ui.label("Ca nhập thông tin thực tế");for sh in ["Ca 1","Ca 2"]{ui.radio_value(&mut d.input.shift,sh.into(),sh);}});ui.label("Ảnh bỏ khỏi phiếu không bị xóa vật lý trên Drive.");let mut remove=None;for (idx,seq) in d.retained.iter().enumerate(){ui.horizontal(|ui|{ui.label(format!("Ảnh hiện tại {seq}"));if ui.button("Bỏ khỏi phiếu").clicked(){remove=Some(idx);}});}if let Some(i)=remove{d.retained.remove(i);}
    let mut remove_new=None;for (idx,path) in d.input.paths.iter().enumerate(){ui.horizontal(|ui|{ui.label(path.file_name().unwrap_or_default().to_string_lossy());if ui.button("Bỏ").clicked(){remove_new=Some(idx);}});}if let Some(i)=remove_new{d.input.paths.remove(i);}
    if ui.button("Thêm ảnh").clicked(){if let Some(files)=rfd::FileDialog::new().add_filter("Ảnh",&["jpg","jpeg","png","webp","heic","heif"]).pick_files(){if d.retained.len()+d.input.paths.len()+files.len()<=5{d.input.paths.extend(files);}else{self.status="Tối đa 5 ảnh; giữ nguyên lựa chọn trước".into();}}}
    if ui.add_enabled(d.retained.len()+d.input.paths.len()<5&&self.edit_paste_rx.is_none(),egui::Button::new("Dán ảnh (Ctrl+V)")).clicked()||(!ctx.wants_keyboard_input()&&ctx.input(|i|i.modifiers.ctrl&&i.key_pressed(egui::Key::V))&&d.retained.len()+d.input.paths.len()<5&&self.edit_paste_rx.is_none()){paste=true;}
    });
    
   });
   });ui.separator();
   ui.horizontal_wrapped(|ui|{
    if self.edit_confirm{ui.label("Xác nhận sửa phiếu trên Google?");if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận")).clicked(){send=true;}}
    if !self.edit_confirm&&crate::design::icon_button(ui,"save","Lưu thay đổi",!self.busy,true,egui::vec2(175.,40.)).clicked(){self.edit_confirm=true;}
    if ui.add_enabled(!self.busy,egui::Button::new("Hủy").min_size(egui::vec2(105.,40.))).clicked(){cancel=true;}
   });
   });
   if paste{self.edit_paste_rx=Some((d.operation_id.clone(),Self::clipboard_job(ctx)));}
   if cancel||(!opened&&!self.busy){self.edit=None;self.edit_confirm=false;self.edit_paste_rx=None;}else if send{let draft=d.clone();self.edit_confirm=false;self.send(Job::Edit(draft),ctx);}
  }
 }
 fn edit_queue_panel(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  ui.separator();ui.horizontal(|ui|{ui.heading("Chỉnh sửa chờ đồng bộ");if ui.add_enabled(!self.busy,egui::Button::new("Tải hàng đợi")).clicked(){self.send(Job::EditList,ctx);}});
  let mut retry=None;let mut archive=None;let mut rebase=None;
  egui::ScrollArea::vertical().id_salt("edit_pending").max_height(200.).show(ui,|ui|{
   for (id,p,status,msg) in &self.edit_queue{let desired=&p["report"];let key=string(desired,"report_id");ui.label(format!("{} | {} | {}",string(desired,"sku"),status,msg));
    if let Some(remote)=self.reports.get(&key){ui.label(format!("Local: {} / {} / {} | Google: {} / {} / {}",string(desired,"sku"),string(desired,"location"),desired["quantity"],string(remote,"sku"),string(remote,"location"),remote["quantity"]));}
    ui.horizontal(|ui|{if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Thử lại đúng phiên bản")).clicked(){retry=Some(id.clone());}if ui.add_enabled(!self.busy&&status=="CONFLICT",egui::Button::new("Giữ bản Google")).clicked(){archive=Some(id.clone());}if status=="CONFLICT"&&self.report_loaded{if let Some(remote)=self.reports.get(&key){if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Giữ bản local")).clicked(){rebase=Some((id.clone(),remote.clone()));}}}});
   }
  });if let Some(id)=retry{self.send(Job::RetryEdit(id),ctx);}if archive.is_some(){self.archive_confirm=archive;}if rebase.is_some(){self.rebase_confirm=rebase;}
  if let Some((id,remote))=self.rebase_confirm.clone(){ui.label(format!("Xác nhận ghi bản local trên phiên bản Google {} sau khi so sánh? Nếu Google đổi tiếp, hệ thống dừng.",remote["version"]));ui.horizontal(|ui|{if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Xác nhận giữ local")).clicked(){self.rebase_confirm=None;self.send(Job::RebaseEdit(id,remote),ctx);}if ui.button("Hủy").clicked(){self.rebase_confirm=None;}});}
  if let Some(id)=self.archive_confirm.clone(){ui.label("Xác nhận không gửi chỉnh sửa local này? Bản local vẫn được lưu; không xóa dữ liệu Google.");ui.horizontal(|ui|{if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận")).clicked(){self.archive_confirm=None;self.send(Job::ArchiveEdit(id),ctx);}if ui.button("Hủy").clicked(){self.archive_confirm=None;}});}
 }
 fn admin_panel(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  crate::design::heading(ui,"history",if self.audit_view{"Lịch sử hoạt động"}else{"Quản lý nhân sự"});
  ui.horizontal(|ui|{
   if false&&ui.add_enabled(!self.busy,egui::Button::new("Tạo USER")).clicked(){self.user_draft=Some(UserDraft::new());self.admin_confirm=false;self.admin_password.clear();}
   if false&&ui.add_enabled(!self.busy,egui::Button::new("Danh sách tài khoản")).clicked(){self.send(Job::AdminRead(false,None),ctx);}
   if ui.add_enabled(!self.busy,egui::Button::new("Nhật ký hoạt động")).clicked(){self.send(Job::AdminRead(true,None),ctx);}
   if self.audit_view{if let Some(next)=self.audit_next{if ui.add_enabled(!self.busy,egui::Button::new("Trang cũ hơn")).clicked(){self.send(Job::AdminRead(true,Some(next)),ctx);}}}
  });
  if self.audit_view&&false{ui.horizontal(|ui|{ui.label("Xóa nhật ký từ ngày");ui.text_edit_singleline(&mut self.audit_from);ui.label("đến");ui.text_edit_singleline(&mut self.audit_to);if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Xóa nhật ký")).clicked(){self.audit_delete_confirm=true;}});if self.audit_delete_confirm{ui.colored_label(egui::Color32::RED,"Xác nhận xóa nhật ký trong khoảng ngày. Không thể hoàn tác.");ui.add(egui::TextEdit::singleline(&mut self.audit_password).password(true).hint_text("Mật khẩu ADMIN"));ui.horizontal(|ui|{if ui.add_enabled(!self.busy&&!self.audit_password.is_empty(),egui::Button::new("Xác nhận xóa")).clicked(){let pw=std::mem::take(&mut self.audit_password);self.send(Job::DeleteAudit(self.audit_from.clone(),self.audit_to.clone(),pw),ctx);}if ui.button("Hủy").clicked(){self.audit_delete_confirm=false;self.audit_password.clear();}});}}
  let keys=if self.audit_view{vec!["client_time","username","action","details"]}else{vec!["username","display_name","email","role","active","permissions"]};
  let mut chosen=None;
  egui::ScrollArea::both().id_salt("admin_list").show_rows(ui,25.0,self.admin_rows.len(),|ui,range|{
   for i in range{let r=&self.admin_rows[i];ui.horizontal(|ui|{for k in &keys{let v=&r[*k];ui.label(v.as_str().map(str::to_owned).unwrap_or_else(||v.to_string()));}if !self.audit_view&&string(r,"role").eq_ignore_ascii_case("user")&&ui.add_enabled(!self.busy,egui::Button::new("Sửa USER")).clicked(){chosen=Some(UserDraft::edit(r));}});}
  });
  if let Some(d)=chosen{self.user_draft=Some(d);self.admin_confirm=false;self.admin_password.clear();}
  if let Some(d)=self.user_draft.as_mut(){
   ui.separator();ui.heading(if d.old.is_some(){"Sửa USER"}else{"Tạo USER"});
   ui.add_enabled_ui(!self.busy&&!self.admin_confirm,|ui|{
    egui::Grid::new("user_editor").num_columns(2).show(ui,|ui|{
     ui.label("Tài khoản");ui.add_enabled(d.old.is_none(),egui::TextEdit::singleline(&mut d.username));ui.end_row();
     ui.label("Họ tên");ui.text_edit_singleline(&mut d.display);ui.end_row();
     ui.label("Email");ui.add_enabled(d.old.is_none(),egui::TextEdit::singleline(&mut d.email));ui.end_row();
    });for (i,(_,label)) in PERMS.iter().enumerate(){ui.checkbox(&mut d.permissions[i],*label);}if d.old.is_some(){ui.checkbox(&mut d.active,"Hoạt động");}
    if ui.button("Lưu").clicked(){self.admin_confirm=true;}
   });
   let mut send=false;let mut cancel=false;
   if self.admin_confirm{ui.label("Xác nhận cập nhật tài khoản/quyền USER. Không sửa ADMIN.");ui.add(egui::TextEdit::singleline(&mut self.admin_password).password(true).hint_text("Mật khẩu ADMIN"));if ui.add_enabled(!self.busy&&!self.admin_password.is_empty(),egui::Button::new("Xác nhận")).clicked(){send=true;}}
   if ui.add_enabled(!self.busy,egui::Button::new("Hủy")).clicked(){cancel=true;}
   if cancel{self.user_draft=None;self.admin_confirm=false;self.admin_password.clear();}else if send{let draft=d.clone();let pw=std::mem::take(&mut self.admin_password);self.admin_confirm=false;self.send(Job::SaveUser(draft,pw),ctx);}
  }
 }
 fn logs_panel(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  crate::design::section(ui,"logs","Nhật ký chẩn đoán ứng dụng",|ui|{
   ui.label("Nhật ký ghi thao tác, thời gian xử lý và trạng thái. Không ghi password, token, nội dung phiếu hoặc ảnh.");
   ui.label(&self.logs_status);
   ui.horizontal_wrapped(|ui|{
    if ui.add_enabled(!self.busy,egui::Button::new("Làm mới")).clicked(){self.send(Job::Logs(false),ctx);}
    if ui.add_enabled(!self.busy,egui::Button::new("Mở thư mục logs local")).clicked(){self.send(Job::OpenLogs,ctx);}
    if ui.button("Mở Logs trên Drive").clicked(){if let Err(e)=crate::diagnostics::open_url("https://drive.google.com/drive/folders/1Z19VgAAmCN1u7z_xSSztx9IVuq3kFSlK"){self.logs_status=e;}}
    if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Gửi logs lên Drive")).clicked(){self.logs_confirm=true;}
   });
   if self.logs_confirm{ui.horizontal(|ui|{ui.label("Gửi các file logs đã hoàn tất lên Drive?");if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận")).clicked(){self.logs_confirm=false;self.send(Job::Logs(true),ctx);}if ui.button("Hủy").clicked(){self.logs_confirm=false;}});}
   ui.label("Không xóa logs local sau khi gửi hoặc cập nhật phiên bản.");
  });
 }
 pub fn logout_from_settings(&mut self,ctx:&egui::Context){if self.profile.is_some()&&!self.busy{self.clear();self.send(Job::Logout,ctx);}}
 pub fn settings_session(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  crate::design::panel(ui,|ui|{ui.strong("Định danh thiết bị");ui.label(self.header_status());ui.label("Máy được duyệt một lần; tự kết nối khi mở phần mềm.");});
  if crate::device::ever_owner()&&self.profile.as_ref().is_some_and(business){
   crate::design::panel(ui,|ui|{ui.strong("Theo dõi giới hạn free / mức sử dụng toàn mô hình — ADMIN");
    if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Đồng bộ & làm mới")).clicked(){self.send(Job::Usage(true),ctx);}
    ui.label(&self.usage_status);
    let local=crate::diagnostics::usage();let remote=&self.usage_aggregate;
    ui.label(format!("Client có snapshot tháng này: {} | Đang hoạt động: {}",remote["month_clients"].as_u64().map(|v|v.to_string()).unwrap_or_else(||"-".into()),remote["active_clients"].as_u64().map(|v|v.to_string()).unwrap_or_else(||"-".into())));
    let keys=[("apps_script_requests","Gateway: lượt yêu cầu"),("apps_script_upload_bytes","Gateway: tải lên"),("apps_script_download_bytes","Gateway: tải xuống"),("firebase_rtdb_reads","Firebase: lượt đọc"),("firebase_rtdb_download_bytes","Firebase: tải xuống"),("firebase_auth_requests","Firebase: lượt xác thực"),("github_api_requests","GitHub API: lượt yêu cầu"),("github_download_bytes","GitHub: tải xuống")];
    egui::Grid::new("usage_aggregate").striped(true).show(ui,|ui|{
     for h in ["Tài nguyên","Giờ","Ngày","Tháng","Máy này / tháng"]{ui.strong(h);}ui.end_row();
     for(key,label)in keys{ui.label(label);for (data,bucket) in [(remote,"hour_metrics"),(remote,"day_metrics"),(remote,"month_metrics"),(&local,"month_metrics")]{let n=data[bucket][key].as_u64();ui.label(n.map(|n|if key.ends_with("bytes"){crate::diagnostics::human(n)}else{n.to_string()}).unwrap_or_else(||"-".into()));}ui.end_row();}
    });
    if remote["truncated"]==true{ui.label("Lịch sử giới hạn 1000 sự kiện; số tổng hợp có thể chưa đầy đủ.");}
    ui.label("Snapshot 30 phút/lần. Số đo client, không phải billing/quota nhà cung cấp. Các máy v1 và v2 có thể là hai client trên cùng thiết bị.");
   });
  }
 }
 fn account_panel(&mut self,ui:&mut egui::Ui,ctx:&egui::Context,p:&Profile){
  ui.heading("Thông tin tài khoản");egui::Grid::new("account_identity").show(ui,|ui|{for (k,v) in [("Tài khoản",p.username.as_str()),("Họ tên",p.display.as_str()),("Email",p.email.as_str()),("Vai trò",p.role.as_str())]{ui.label(k);let mut value=v.to_owned();ui.add(egui::TextEdit::singleline(&mut value).desired_width(340.).interactive(false));ui.end_row();}});
  ui.add_enabled_ui(!self.busy&&!self.offline&&!self.account_confirm,|ui|{
   for (i,label) in [(1,"Đổi mật khẩu"),(2,"Đổi email")]{if ui.selectable_label(self.account_kind==i as u8,label).clicked(){self.account_kind=i as u8;self.account_value.clear();self.account_password.clear();}}
   ui.add(egui::TextEdit::singleline(&mut self.account_value).password(self.account_kind==1).hint_text("Giá trị mới"));
   ui.add(egui::TextEdit::singleline(&mut self.account_password).password(true).hint_text("Mật khẩu hiện tại"));
   if ui.button("Xác nhận thay đổi").clicked()&&!self.account_value.is_empty()&&!self.account_password.is_empty(){self.account_confirm=true;}
  });
  if self.account_confirm{ui.horizontal(|ui|{ui.label("Cập nhật tài khoản hiện tại?");if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Xác nhận")).clicked(){let value=std::mem::take(&mut self.account_value);let pw=std::mem::take(&mut self.account_password);self.account_confirm=false;self.send(Job::Account(self.account_kind,value,pw),ctx);}if ui.button("Hủy").clicked(){self.account_confirm=false;self.account_password.clear();}});}
  if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Đồng bộ nhật ký chờ")).clicked(){self.send(Job::FlushAudit,ctx);}
 }
 pub fn refresh_after_owner_trash(&mut self){if auto_enabled(){self.read_trash_due=true;self.report_refresh=true;self.read_audit_due=true;}}
 pub fn set_report_focus(&mut self,focused:bool){self.report_focus=focused;}
 pub fn set_background(&mut self,hidden:bool){if self.background!=hidden{self.background=hidden;if hidden{self.hidden_since=Instant::now();}self.next_refresh=Instant::now()+Duration::from_secs(self.sync_period());}}
 pub fn tick(&mut self,ctx:&egui::Context){
  self.receive(ctx);self.tick_local_save();self.tick_reads(ctx);
  if self.profile.is_none()&&!self.busy{
   if self.auto_resume{self.auto_resume=false;if crate::device::identity().and_then(|id|id.business_approval_age()).is_ok(){self.next_device=Instant::now();self.send(Job::DeviceOpenLocal,ctx);return;}}
   if quota_wait()==0&&Instant::now()>=self.next_device{self.next_device=Instant::now()+crate::device::retry_interval();self.send(Job::DeviceConnect,ctx);}
   ctx.request_repaint_after(crate::device::retry_interval());return;
  }
  if self.busy||self.profile.is_none(){return;}
  if self.reload_queue{self.reload_queue=false;self.send_background(Job::QueueList,ctx);return;}
  if self.load_edits{self.load_edits=false;self.send_background(Job::EditList,ctx);return;}
  if self.offline{let now=Instant::now();if auto_enabled()&&quota_wait()==0&&auto_wait()==0&&now>=self.next_device{self.next_device=now+Duration::from_secs(self.sync_period());self.send_background(Job::Reconnect,ctx);}let wake=self.next_device.saturating_duration_since(now).max(Duration::from_secs(1)).min(Duration::from_secs(self.sync_period()));ctx.request_repaint_after(wake);return;}
  if quota_wait()>0{return}if self.manual_edits{self.manual_edits=false;if self.edit_queue.iter().any(|(_,_,s,_)|matches!(s.as_str(),"PENDING"|"ERROR")){self.send(Job::SyncEdits,ctx);return;}}
  if !auto_enabled(){return}
  let now=Instant::now();if now>=self.next_telemetry{self.next_telemetry=now+Duration::from_secs(3600);self.usage_due=true;self.logs_due=true;}
  let device=self.profile.as_ref().is_some_and(|p|p.role=="device");
  if !device&&now>=self.next_catalog_check{self.next_catalog_check=now+Duration::from_secs(3600);self.catalog_refresh=true;}if !device&&now>=self.next_refresh{self.next_refresh=now+Duration::from_secs(self.sync_period());self.report_refresh=self.profile.as_ref().is_some_and(|p|p.read);self.audit_due=true;}ctx.request_repaint_after(self.next_refresh.saturating_duration_since(now));
  if self.auto_sync&&self.edit_queue.iter().any(|(_,_,s,_)|matches!(s.as_str(),"PENDING"|"ERROR")){if now>=self.next_edit&&lane_wait(RequestClass::Upload)==0{self.next_edit=now+Duration::from_secs(120);self.send_background(Job::SyncEdits,ctx);return;}ctx.request_repaint_after(self.next_edit.saturating_duration_since(now));}
  if self.auto_sync&&self.pending.iter().any(|p|matches!(p.status.as_str(),"PENDING"|"ERROR"))&&self.confirm.is_none(){
   if Instant::now()>=self.next_sync&&lane_wait(RequestClass::Upload)==0{self.next_sync=Instant::now()+Duration::from_secs(120);self.send_background(Job::SyncPending,ctx);return;}else{ctx.request_repaint_after(self.next_sync.saturating_duration_since(Instant::now()));}
  }
  if auto_wait()>0{return}
  if !device&&self.catalog_refresh&&self.report_refresh&&self.profile.as_ref().is_some_and(|p|p.read){self.send(Job::PullBoth(self.product_cursor,self.report_cursor),ctx);return;}
  if !device&&self.catalog_refresh{self.send(Job::Pull(true,self.product_cursor),ctx);return;}
  if !device&&self.report_refresh&&self.profile.as_ref().is_some_and(|p|p.read){self.send(Job::Pull(false,self.report_cursor),ctx);return;}
  if self.audit_due{self.audit_due=false;self.send_background(Job::FlushAudit,ctx);return;}
  if self.usage_due{self.usage_due=false;self.send_background(Job::Usage(false),ctx);return;}
  if self.logs_due{self.logs_due=false;self.send_background(Job::Logs(true),ctx);}
  ctx.request_repaint_after(self.next_telemetry.saturating_duration_since(now));
 }
 pub fn show(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  if self.profile.is_none(){
   crate::design::section(ui,"device","Kích hoạt thiết bị",|ui|{#[cfg(not(test))]if let Ok(id)=crate::device::identity(){ui.label(format!("ID máy: {}",id.id));}#[cfg(test)]ui.label("ID máy: pc-minh-hoa");
   ui.label("Máy tự đăng ký. Sau khi OWNER duyệt một lần, ứng dụng tự kết nối, không cần tài khoản.");
   if ui.add_enabled(!self.busy,egui::Button::new("Kiểm tra trạng thái thiết bị")).clicked(){self.send(Job::DeviceConnect,ctx);}});
  }else{
   let p=self.profile.clone().unwrap();

   if self.profile.is_some(){
    if self.offline{ui.colored_label(egui::Color32::from_rgb(180,105,30),"OFFLINE — lưu local, chưa gửi Google");if ui.add_enabled(!self.busy,egui::Button::new("Kết nối lại và xác minh")).clicked(){self.send(Job::Reconnect,ctx);}}
    if self.trash_view{
     crate::design::heading(ui,"trash","Thùng rác — phiếu xóa mềm");
     ui.horizontal(|ui|{if ui.add_enabled(!self.busy&&!self.offline,egui::Button::new("Làm mới")).clicked(){self.send(Job::Trash(1),ctx);}if let Some(next)=self.trash_next{if ui.add_enabled(!self.busy,egui::Button::new("Trang tiếp")).clicked(){self.send(Job::Trash(next),ctx);}}});
     let mut selected=None;egui::Grid::new("trash_grid").striped(true).show(ui,|ui|{for h in ["SKU","Tên sản phẩm","Số lượng","Máy xóa","Thời gian","Thao tác"]{ui.strong(h);}ui.end_row();for row in &self.trash_rows{let r=&row["report"];for k in ["sku","product_name"]{ui.label(string(r,k));}ui.label(r["quantity"].to_string());ui.label(string(row,"deleted_by"));ui.label(string(row,"deleted_at"));if ui.add_enabled(!self.busy,egui::Button::new("Khôi phục")).clicked(){selected=Some(r.clone());}ui.end_row();}});
     if selected.is_some(){self.restore_target=selected;}
     if let Some(r)=self.restore_target.clone(){ui.horizontal(|ui|{ui.label("Xác nhận khôi phục phiếu đã chọn?");if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận")).clicked(){self.restore_target=None;self.send(Job::Restore(r),ctx);}if ui.button("Hủy").clicked(){self.restore_target=None;}});}
    }else if self.logs_view{self.logs_panel(ui,ctx);}else if self.admin_view&&!self.offline&&business(&p){self.admin_panel(ui,ctx);}else if self.entry_view&&p.entry{self.entry(ui,ctx);}else{
    let products=self.show_products;
    if (products&&!p.import)||(!products&&!p.read){ui.label("Không có quyền xem danh sách.");return;}
    // All report actions stay in the two-row toolbar. Extra legacy controls
    // live in the options popup; the main report table keeps the approved layout.
    let mut refresh_clicked=false;let mut export_request=None;let mut sync_clicked=false;let mut choose_all=false;let mut clear_all=false;let mut edit_selected=false;let mut delete_selected=false;
    crate::design::section(ui,if products{"box"}else{"list"},if products{"Cập nhật và tìm kiếm danh mục SKU"}else{"Bộ lọc & thao tác"},|ui|{
     ui.horizontal_wrapped(|ui|{
      if crate::design::icon_button(ui,"refresh","Làm mới",!self.busy&&!self.offline,false,egui::vec2(125.,38.)).clicked(){refresh_clicked=true;}
      ui.separator();
      if !products{
       ui.label("Ngày nhập từ *");crate::design::date(ui,"export_from",&mut self.export_from);ui.label("Đến *");crate::design::date(ui,"export_to",&mut self.export_to);ui.label("Ca");
       egui::ComboBox::from_id_salt("export_shift").width(85.).selected_text(&self.export_shift).show_ui(ui,|ui|{for sh in ["Tất cả","Ca 1","Ca 2"]{ui.selectable_value(&mut self.export_shift,sh.into(),sh);}});
       ui.label("Từ khóa");
      }
      ui.add_sized([ui.available_width().max(190.).min(380.),36.],egui::TextEdit::singleline(&mut self.filter).hint_text(if products{"Nhập SKU, tên sản phẩm..."}else{"Nhập SKU, tên sản phẩm, vị trí..."}));
     });
     if !products{
      ui.horizontal_wrapped(|ui|{
       if crate::design::icon_button(ui,"save","Xuất Excel",!self.busy,false,egui::vec2(140.,40.)).clicked(){export_request=Some(false);}
       if crate::design::icon_button(ui,"refresh","Đồng bộ lại",!self.busy&&!self.offline&&p.sync,false,egui::vec2(150.,40.)).clicked(){self.next_sync=Instant::now();self.report_refresh=true;self.catalog_refresh=true;self.audit_due=true;sync_clicked=p.entry;}
       ui.separator();
       if crate::design::icon_button(ui,"status","Chọn tất cả",business(&p),false,egui::vec2(145.,40.)).clicked(){choose_all=true;}
       if ui.button("Bỏ chọn").clicked(){clear_all=true;}
       if crate::design::icon_button(ui,"trash","Xóa mềm phiếu đã chọn",!self.busy&&!self.offline&&business(&p)&&!self.selected_reports.is_empty(),false,egui::vec2(245.,40.)).clicked(){delete_selected=true;}
       ui.menu_button("Thêm ▾",|ui|{
        if ui.add_enabled(!self.busy,egui::Button::new("Xuất BBBG Inventory")).clicked(){export_request=Some(true);ui.close_menu();}
        if ui.add_enabled(!self.busy&&self.selected_reports.len()==1,egui::Button::new("Chỉnh sửa phiếu")).clicked(){edit_selected=true;ui.close_menu();}
        ui.separator();ui.label("Chế độ hiển thị");
        if ui.radio(!self.report_all,"Theo ngày nhập thực tế").clicked(){self.report_all=false;self.report_all_confirm=false;}
        if ui.radio(self.report_all,"Hiển thị tất cả").clicked()&&!self.report_all{self.report_all_confirm=true;}
        if !self.report_all{crate::design::date(ui,"report_day",&mut self.report_date);}
       });
      });
      if self.report_all_confirm{ui.horizontal_wrapped(|ui|{ui.label("Hiển thị toàn bộ dữ liệu có thể mất nhiều thời gian. Vẫn tiếp tục?");if ui.button("Có").clicked(){self.report_all=true;self.report_all_confirm=false;}if ui.button("Không").clicked(){self.report_all_confirm=false;}});}

     }else{ui.label(format!("Danh mục: {} SKU",self.products.len()));}
    });
    if refresh_clicked{if !products{self.report_loaded=false;self.report_refresh=true;}if products{self.catalog_refresh=true;}self.send(Job::Pull(products,if products{self.product_cursor}else{self.report_cursor}),ctx);}
    if let Some(word)=export_request{self.export_plan=None;self.send(Job::PrepareExport(word),ctx);}
    if products&&p.import{
     if ui.add_enabled(!self.busy,egui::Button::new("Danh mục SKU đề xuất local")).clicked(){self.send(Job::ReadLocalSku,ctx);}
     if !self.local_skus.is_empty(){ui.label(format!("{} SKU local chờ ADMIN rà soát",self.local_skus.len()));let mut chosen=None;egui::ScrollArea::vertical().id_salt("local_sku").max_height(130.).show(ui,|ui|{for v in &self.local_skus{ui.horizontal(|ui|{ui.label(format!("{} | {} | {} | {}",string(v,"sku"),string(v,"product_name"),string(v,"base_unit"),string(v,"_source")));if p.role.eq_ignore_ascii_case("admin")&&ui.add_enabled(!self.busy,egui::Button::new("Duyệt")).clicked(){chosen=Some(v.clone());}});}});if chosen.is_some(){self.sku_approve=chosen;}}
     if let Some(v)=self.sku_approve.clone(){ui.label(format!("Xác nhận cập nhật SKU {}: {} / {} lên Google?",string(&v,"sku"),string(&v,"product_name"),string(&v,"base_unit")));ui.horizontal(|ui|{if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận duyệt")).clicked(){self.send(Job::ApproveSku(v),ctx);}if ui.button("Hủy").clicked(){self.sku_approve=None;}});}
     if ui.add_enabled(!self.busy&&!self.product_more&&self.product_cursor>0,egui::Button::new("Kiểm tra file Excel danh mục SKU")).clicked(){if let Some(path)=rfd::FileDialog::new().add_filter("Excel",&["xlsx"]).pick_file(){self.send(Job::Import(path,self.products.clone()),ctx);}}
     if let Some(x)=self.import_preview.clone(){
      ui.label(format!("{} | {} dòng | Mới {} | Không đổi {} | Trùng {} | Lỗi {} | Thay đổi {}",x.file,x.total,x.new.len(),x.unchanged,x.duplicates,x.invalid,x.conflicts.len()));
      ui.label(format!("SHA-256: {}",x.hash));
      egui::ScrollArea::vertical().id_salt("sku_conflicts").max_height(150.).show(ui,|ui|{
       for id in &x.source_conflicts{ui.label(format!("Mâu thuẫn trong file: {id} — loại bỏ"));}
       for (old,new) in &x.conflicts{let sku=string(old,"sku");let mut chosen=self.import_choices.contains(&sku);if ui.add_enabled(!self.busy&&!self.import_confirm,egui::Checkbox::new(&mut chosen,format!("{}: {} / {} → {} / {}",sku,string(old,"product_name"),string(old,"base_unit"),string(new,"product_name"),string(new,"base_unit")))).changed(){if chosen{self.import_choices.insert(sku);}else{self.import_choices.remove(&sku);}}}
      });
      {
       let count=x.new.len()+self.import_choices.len();
       if ui.add_enabled(!self.busy&&count>0&&count<=100000,egui::Button::new(if business(&p){format!("Cập nhật {count} SKU Google")}else{format!("Lưu {count} SKU local")})).clicked(){self.import_confirm=true;}
       if count>1000{ui.label("Tự chia lô tối đa 1000 SKU. Nếu có xung đột sẽ dừng và báo số đã xử lý.");}
       if self.import_confirm{
        ui.label(if business(&p){"Xác nhận nhập SKU mới và SKU thay đổi đã tích chọn; giữ nguyên toàn bộ SKU khác."}else{"Lưu đề xuất local, chưa thay đổi danh mục Google. ADMIN cần xác nhận cập nhật."});
        ui.horizontal(|ui|{
         if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận cập nhật")).clicked(){
          let mut changes=x.new.clone();for v in &mut changes{v["expected"]=Value::Null;}
          for (old,new) in &x.conflicts{if self.import_choices.contains(&string(old,"sku")){let mut v=new.clone();v["expected"]=json!({"change_seq":old["change_seq"],"product_name":old["product_name"],"base_unit":old["base_unit"]});changes.push(v);}}
          self.import_confirm=false;self.send(if business(&p){Job::CommitCatalog(x.clone(),changes,self.import_batch.clone())}else{Job::SaveLocalSku(x.clone(),changes)},ctx);
         }
         if ui.button("Hủy").clicked(){self.import_confirm=false;}
        });
       }
      }
     }
    }
    let filter=self.filter.to_lowercase();
    let mut local_rows=vec![];
    if !products{for item in &self.pending{if !self.reports.contains_key(&item.id){
     let mut r=item.report.clone();r["report_id"]=json!(item.id);r["_local_status"]=json!(item.status);r["_local_error"]=json!(item.message);
     if let Some(product)=self.products.get(&item.sku){if r["product_name"].is_null(){r["product_name"]=product["product_name"].clone();}if r["base_unit"].is_null(){r["base_unit"]=r["base_override"].as_str().map(|s|json!(s)).unwrap_or_else(||product["base_unit"].clone());}}local_rows.push(r);
    }}}
    let rows=if products{&self.products}else{&self.reports};
    let keys=if products{vec!["sku","product_name","base_unit"]}else{vec!["occurred_date","shift","sku","product_name","location","quantity","created_by"]};
    let mut selected:Vec<&Value>=rows.values().chain(local_rows.iter()).filter(|v|(products||self.report_all||crate::export::entry_date(v).is_ok_and(|d|d.format("%Y-%m-%d").to_string()==self.report_date))&&(filter.is_empty()||keys.iter().any(|k|v[*k].as_str().map(str::to_owned).unwrap_or_else(||v[*k].to_string()).to_lowercase().contains(&filter)))).collect();if !products{selected.sort_by(|a,b|string(b,"created_at").cmp(&string(a,"created_at")));}
    if !products{
     if choose_all{self.selected_reports.extend(selected.iter().filter(|v|v["_local_status"].is_null()).map(|v|string(v,"report_id")));}
     if clear_all{self.selected_reports.clear();}
     if edit_selected||delete_selected{
      let chosen:Vec<Value>=selected.iter().filter(|v|v["_local_status"].is_null()&&self.selected_reports.contains(&string(v,"report_id"))).map(|v|(*v).clone()).collect();
      if edit_selected&&chosen.len()==1&&may_edit(&p,&chosen[0]){self.edit=Some(EditDraft::from_report(&chosen[0]));self.edit_confirm=false;}
      if delete_selected&&!chosen.is_empty(){self.delete_many=chosen;self.delete_password.clear();}
     }
    }
    let mut edit_choice=None;let mut delete_choice=None;let mut image_choice=None;
    let title=format!("{} ({} {})",if products{"Danh mục SKU"}else{"Danh sách phiếu hư hỏng"},selected.len(),if products{"SKU"}else{"phiếu"});
    crate::design::section(ui,if products{"box"}else{"list"},&title,|ui|{
    let columns:Vec<(&str,&str,f32)>=if products{vec![("sku","SKU",100.),("product_name","Tên sản phẩm",340.),("base_unit","Base Units",100.),("last_seen_at","Lần gần nhất thấy",165.),("source_file","File nguồn",200.)]}else{vec![("occurred_date","Ngày phát hiện",126.),("_time","Giờ phát hiện",114.),("shift","Ca nhập thông tin thực tế",100.),("sku","SKU",94.),("product_name","Tên sản phẩm",216.),("location","Vị trí",94.),("quantity","SL",44.),("base_unit","Base Units",95.),("created_at","Thời gian nhập",157.),("created_by","Gửi thông tin bởi",135.),("version","Ver",60.),("_status","Trạng thái",105.),("updated_at","Cập nhật cuối",165.),("updated_by","User cập nhật cuối",145.),("_local_error","Lỗi",250.)]};
    let table_height=(ctx.screen_rect().height()-330.).max(220.);
    egui::ScrollArea::horizontal().id_salt(if products{"sku_table_scroll"}else{"report_table_scroll"}).show(ui,|ui|{
    let table=egui_extras::TableBuilder::new(ui).min_scrolled_height(table_height).max_scroll_height(table_height).striped(true).resizable(true).cell_layout(egui::Layout::left_to_right(egui::Align::Center));
    let table=if products{table}else{table.column(egui_extras::Column::exact(35.))};
    let table=columns.iter().enumerate().fold(table,|t,(i,(_,_,w))|{let t=if !products&&i==9{t.column(egui_extras::Column::initial(120.))}else{t};t.column(egui_extras::Column::initial(*w).at_least(40.))});
    table.header(34.,|mut header|{if !products{header.col(|ui|{crate::design::header_cell(ui,"✓");});}for (i,(_,title,_)) in columns.iter().enumerate(){if !products&&i==9{header.col(|ui|{crate::design::header_cell(ui,"Thao tác");});}header.col(|ui|{crate::design::header_cell(ui,title);});}}).body(|body|{
      body.rows(40.,selected.len(),|mut row|{
       let v=selected[row.index()];let local=!v["_local_status"].is_null();
       if !products{row.col(|ui|{let id=string(v,"report_id");let mut checked=self.selected_reports.contains(&id);if ui.add_enabled(!local,egui::Checkbox::without_text(&mut checked)).changed(){if checked{if !business(&p){self.selected_reports.clear();}self.selected_reports.insert(id);}else{self.selected_reports.remove(&id);}}});}
       row.set_selected(!products&&self.selected_reports.contains(&string(v,"report_id")));for (i,(key,_,_)) in columns.iter().enumerate(){if !products&&i==9{row.col(|ui|{ui.spacing_mut().item_spacing.x=3.;if !local&&may_edit(&p,v)&&crate::design::icon_button(ui,"edit","",!self.busy,false,egui::vec2(32.,32.)).on_hover_text("Sửa phiếu").clicked(){edit_choice=Some(EditDraft::from_report(v));}if !local&&!self.offline&&business(&p)&&crate::design::icon_button(ui,"trash","",!self.busy,false,egui::vec2(32.,32.)).on_hover_text("Xóa mềm").clicked(){delete_choice=Some(v.clone());}if !local&&crate::design::icon_button(ui,"image","",!self.busy,false,egui::vec2(32.,32.)).on_hover_text("Xem ảnh").clicked(){image_choice=Some(v.clone());}});}row.col(|ui|{
        let text=match *key{"_time"=>format!("{:02}:{:02}",v["hour"].as_u64().unwrap_or(0),v["minute"].as_u64().unwrap_or(0)),"_status"=>if local{match string(v,"_local_status").as_str(){"PENDING"=>"Chờ đồng bộ".into(),"ERROR"=>"Lỗi đồng bộ".into(),"DUPLICATE"=>"Trùng phiếu".into(),other=>other.to_owned()}}else{"Đã đồng bộ".into()},"occurred_date"=>chrono::NaiveDate::parse_from_str(&string(v,key),"%Y-%m-%d").map(|d|d.format("%d/%m/%Y").to_string()).unwrap_or_else(|_|string(v,key)),_=>v[*key].as_str().map(str::to_owned).unwrap_or_else(||if v[*key].is_null(){"-".into()}else{v[*key].to_string()})};
        ui.add(egui::Label::new(&text).truncate()).on_hover_text(&text);
       });}

      });
    });
    });
    });
    drop(selected);
    if sync_clicked{self.send(Job::SyncPending,ctx);}
    if let Some(d)=edit_choice{self.edit=Some(d);self.edit_confirm=false;}
    if let Some(v)=image_choice{self.image_report=Some(v);self.view_image=None;}
    if let Some(r)=delete_choice{self.delete_target=Some(r);self.delete_password.clear();}
    if !products&&p.read{self.edit_panel(ui,ctx);ui.collapsing(format!("Chỉnh sửa chờ đồng bộ / xung đột ({})",self.edit_queue.len()),|ui|self.edit_queue_panel(ui,ctx));}
    if let Some(report)=self.image_report.clone(){let mut opened=true;egui::Window::new(format!("Hình ảnh phiếu {}",string(&report,"sku"))).open(&mut opened).default_size([720.,540.]).show(ctx,|ui|{
     if let Some(images)=report["_images"].as_array(){ui.horizontal(|ui|{for im in images{if ui.add_enabled(!self.busy,egui::Button::new(format!("Ảnh {}",im["sequence"]))).clicked(){self.send(Job::ViewImage(im.clone()),ctx);}if ui.add_enabled(!self.busy,egui::Button::new("Lưu ảnh")).clicked(){if let Some(path)=rfd::FileDialog::new().set_file_name(format!("Anh-{}.img",im["sequence"])).save_file(){self.send(Job::SaveImage(im.clone(),path),ctx);}}}});}
     if let Some((tex,title))=&self.view_image{ui.label(title);ui.add(egui::Slider::new(&mut self.image_zoom,0.25..=3.0).text("Zoom"));let size=tex.size_vec2()*self.image_zoom;egui::ScrollArea::both().show(ui,|ui|{ui.add(egui::Image::new((tex.id(),size)));});}
    });if !opened{self.image_report=None;self.view_image=None;}}
     if !self.delete_many.is_empty(){ui.separator();ui.colored_label(egui::Color32::from_rgb(180,95,20),format!("Chuyển {} phiếu vào thùng rác? Ảnh và lịch sử được giữ.",self.delete_many.len()));ui.horizontal(|ui|{if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận xóa mềm")).clicked(){let rows=std::mem::take(&mut self.delete_many);self.send(Job::DeleteMany(rows,String::new()),ctx);}if ui.button("Hủy").clicked(){self.delete_many.clear();}});}
     if let Some(r)=self.delete_target.clone(){ui.separator();ui.colored_label(egui::Color32::from_rgb(180,95,20),format!("Chuyển phiếu {} vào thùng rác? Có thể khôi phục.",string(&r,"sku")));
      ui.horizontal(|ui|{if ui.add_enabled(!self.busy,egui::Button::new("Xác nhận xóa mềm")).clicked(){self.delete_target=None;self.send(Job::Delete(r,String::new()),ctx);}if ui.button("Hủy").clicked(){self.delete_target=None;}});
    }
    }
   }
  }
  if let Some(meta)=self.export_plan.as_ref().map(ExportPlan::meta){let mut opened=true;let mut submit=false;let word=meta["word"]==true;egui::Window::new(if word{"Chọn dữ liệu xuất BBBG Inventory"}else{"Chọn phạm vi xuất Excel"}).open(&mut opened).default_width(460.).show(ctx,|ui|{ui.label("Ngày nhập thực tế");egui::ScrollArea::vertical().max_height(260.).show(ui,|ui|{for d in meta["dates"].as_array().into_iter().flatten(){let day=string(d,"date");let label=format!("{} — Ca 1: {} | Ca 2: {}",day,d["ca1"],d["ca2"]);if word{if ui.radio(self.export_dates.contains(&day),label).clicked(){self.export_dates.clear();self.export_dates.insert(day);}}else{let mut checked=self.export_dates.contains(&day);if ui.checkbox(&mut checked,label).changed(){if checked{self.export_dates.insert(day);}else{self.export_dates.remove(&day);}}}}});if !word{ui.horizontal(|ui|{if ui.button("Chọn tất cả ngày").clicked(){self.export_dates=meta["dates"].as_array().into_iter().flatten().map(|d|string(d,"date")).collect();}if ui.button("Bỏ chọn ngày").clicked(){self.export_dates.clear();}});}ui.horizontal(|ui|{ui.label("Ca nhập thông tin thực tế");for sh in ["Tất cả","Ca 1","Ca 2"]{ui.radio_value(&mut self.export_picker_shift,sh.into(),sh);}});if meta["local"]==true{ui.label(string(&meta,"warning"));ui.checkbox(&mut self.export_local_confirm,"Xác nhận dùng dữ liệu local");}submit=ui.add_enabled(!self.busy&&!self.export_dates.is_empty()&&(meta["local"]!=true||self.export_local_confirm),egui::Button::new("Xuất")).clicked();});if !opened{self.export_plan=None;}else if submit{let v=json!({"id":meta["id"],"dates":self.export_dates,"shift":self.export_picker_shift,"local_confirmed":self.export_local_confirm});if let Err(e)=self.web_action(ctx,"export",&v,vec![]){self.status=e;}}}
  if self.busy{ui.spinner();}
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn user_draft_preserves_role(){let mut d=UserDraft::new();d.username="u".into();d.display="User".into();d.email="u@example.invalid".into();d.permissions[0]=true;let v=d.validate().unwrap();assert_eq!(v["role"],"user");assert_eq!(v["permissions"]["damage_entry"],true);d.username="bad user".into();assert!(d.validate().is_err());}
 #[test] fn offline_expiry_fail_closed(){assert_eq!(cached_age(&json!({"verified":100}),101).unwrap(),1);assert!(cached_age(&json!({"verified":100}),99).is_err());assert!(cached_age(&json!({"verified":100}),100+8*3600).is_err());}
 #[test] fn cursor_never_skips_to_latest(){let p=parse_page(&json!({"changes":[{"change_seq":5}],"latest_seq":99,"has_more":false}),2).unwrap();assert_eq!(p.cursor,5);}
 #[test] fn rejects_duplicate_cursor(){assert!(parse_page(&json!({"changes":[{"change_seq":5},{"change_seq":5}],"has_more":true}),2).is_err());}
 #[test] fn rejects_empty_more(){assert!(parse_page(&json!({"changes":[],"has_more":true}),2).is_err());}
 #[test] fn profile_permission(){let p=profile(&json!({"active":true,"role":"user","username":"a","uid":"u","permissions":{"damage_entry":true}}),"u","a").unwrap();assert!(p.entry&&!p.read);assert!(profile(&json!({"active":false,"role":"admin","username":"a"}),"u","a").is_err());}
 #[test] fn no_global_operator_required(){for name in ["a","b","c"]{assert!(profile(&json!({"active":true,"role":"user","username":name,"permissions":{"damage_entry":true}}),"u",name).unwrap().entry);}}
}

#[cfg(test)]
impl LiveUi{
 pub(crate) fn synthetic(ctx:&egui::Context,tab:u8)->Self{
  let mut ui=Self::with_preferences(false,false);
  if tab==0{return ui;}
  ui.profile=Some(Profile{username:"pc-minh-hoa".into(),role:"device".into(),read:true,entry:true,import:true,sync:true,display:"Tài khoản giả lập".into(),email:"demo@example.invalid".into()});
  ui.status="Sẵn sàng".into();ui.auto_sync=false;ui.report_loaded=true;
  ui.entry_view=tab==1;ui.show_products=tab==3;ui.admin_view=tab==5;ui.audit_view=tab==5;ui.trash_view=tab==4;ui.account_view=false;ui.logs_view=tab==7;
  ui.input.sku="10000001".into();ui.input.location="LTA 01.02".into();ui.input.qty="3".into();
  for i in 1..=8{let sku=format!("1000000{i}");ui.products.insert(sku.clone(),json!({"sku":sku,"product_name":format!("Sản phẩm minh họa số {i}"),"base_unit":"EA","last_seen_at":"2026-12-04 14:00","source_file":"Danh_muc.xlsx"}));}
  ui.report_date="2026-12-04".into();ui.export_from="2026-12-04".into();ui.export_to="2026-12-05".into();
  for i in 1..=8{let id=format!("synthetic-{i}");ui.reports.insert(id.clone(),json!({"report_id":id,"occurred_date":"2026-12-04","hour":14,"minute":i,"shift":"Ca 2","sku":format!("1000000{i}"),"product_name":format!("Sản phẩm minh họa số {i}"),"location":"LTA 01.02","quantity":i,"base_unit":"EA","created_at":format!("2026-12-04T07:{i:02}:00Z"),"created_by":"demo","version":1,"_images":[]}));}
  if tab==1{
   let path=std::path::PathBuf::from("Anh_minh_hoa.png");ui.input.paths.push(path.clone());ui.preview_path=Some(path);
   let mut pixels=vec![egui::Color32::from_rgb(239,240,241);320*220];
   for y in 36..184{for x in 45..275{pixels[y*320+x]=if x>118&&x<202&&y>75&&y<145{egui::Color32::from_rgb(110,147,172)}else{egui::Color32::from_rgb(179,148,100)};}}
   ui.entry_photo=Some(ctx.load_texture("synthetic_photo",egui::ColorImage{size:[320,220],pixels},egui::TextureOptions::LINEAR));
  }
  if tab==8{ui.edit=ui.reports.values().nth(3).map(EditDraft::from_report);if let Some(d)=&ui.edit{ui.selected_reports.insert(string(&d.original,"report_id"));}}
  ui
 }
}

// WebView IPC adapter. Uses the same worker, queue, validation, conflict and
// network code as the original GUI. Never exposes device credentials to JS.
impl LiveUi{
 pub fn web_revision(&self)->u64{self.web_revision}
 pub fn web_full_progress(&self)->u64{self.full_seen}
 pub fn web_offline(&self)->bool{self.offline}
 pub fn wifi_fault(&self)->bool{self.offline&&self.network_fault&&self.profile.is_some()&&auto_enabled()&&quota_wait()==0}
 pub fn wifi_reconnect(&mut self){self.network_failures=0;self.next_device=Instant::now()+Duration::from_secs(5);}
 fn note_network_failure(&mut self){self.network_fault=true;self.offline=true;self.network_failures=self.network_failures.saturating_add(1);let jitter=u64::from(uuid::Uuid::new_v4().as_bytes()[0]%16);self.next_device=Instant::now()+Duration::from_secs(reconnect_delay(self.network_failures,self.background,jitter));}
 pub fn archive_revisions(&self)->(u64,u64){(self.archive_revision,self.log_revision)}
 pub fn web_owner_uid(&self)->Option<String>{if crate::device::ever_owner()&&(!self.offline||crate::device::identity().and_then(|i|i.cached_age()).is_ok()){self.profile.as_ref().filter(|p|p.role=="device").map(|p|p.username.clone())}else{None}}
 pub fn owner_archive_activated(&mut self){if !auto_enabled(){return}self.read_audit_due=true;self.next_log_read=Instant::now();self.next_read=Instant::now();}
 pub fn web_take_image(&mut self)->Option<String>{self.web_image.take()}
 pub fn web_snapshot(&self)->Value{
  let p=self.profile.as_ref();let ever=crate::device::ever_owner()&&p.is_some()&&(!self.offline||crate::device::identity().and_then(|i|i.cached_age()).is_ok());
  let mut reports:Vec<Value>=if p.is_some(){self.reports.values().filter(|r|crate::cache::in_report_range(r,self.report_days)).cloned().collect()}else{vec![]};
  for item in &self.pending{if !self.reports.contains_key(&item.id){let mut r=item.report.clone();r["report_id"]=json!(item.id);r["_local_status"]=json!(item.status);r["_local_error"]=json!(item.message);reports.push(r);}}
  let pending=self.pending.iter().filter(|x|x.status!="SYNCED").map(|x|json!({"id":x.id,"sku":x.sku,"status":x.status,"message":x.message})).collect::<Vec<_>>();
  let edits=self.edit_queue.iter().filter(|(_,_,s,_)|s!="SYNCED").map(|(id,desired,status,msg)|json!({"id":id,"desired":desired["report"],"remote":self.reports.get(&string(&desired["report"],"report_id")),"status":status,"message":msg})).collect::<Vec<_>>();
  let import=self.import_preview.as_ref().map(|x|json!({"file":x.file,"total":x.total,"new":x.new,"unchanged":x.unchanged,"duplicates":x.duplicates,"invalid":x.invalid,"conflicts":x.conflicts,"source_conflicts":x.source_conflicts,"hash":x.hash}));
  json!({"ready":p.is_some(),"entry_allowed":p.is_some_and(|p|p.entry),"read_allowed":p.is_some_and(|p|p.read),"import_allowed":p.is_some_and(|p|p.import),"offline":self.offline,"busy":self.busy&&!self.worker_background||self.queued_foreground.is_some(),"saving":self.saving||self.local_save.is_some(),"auto_sync_enabled":auto_enabled(),"quota_wait_s":quota_wait(),"auto_wait_s":auto_wait(),"sync_status":self.sync_status,"last_sync_at":self.last_sync_at,"full_sync":{"days":self.report_days,"range_locked":self.read_inflight||self.busy||self.local_save.is_some(),"running":self.full_running,"status":self.full_status,"progress":self.full_seen,"plan":self.full_plan.as_ref().map(|p|&p.meta)},"archive_revision":self.archive_revision,"log_revision":self.log_revision,"status":self.status,"ever_owner":ever,"machine_name":crate::device::machine_name(),"device_id":p.map(|p|p.username.clone()).unwrap_or_default(),"reports":reports,"reports_loaded":self.report_loaded,"export_plan":self.export_plan.as_ref().map(ExportPlan::meta),"products":self.products.values().collect::<Vec<_>>(),"catalog_loaded":!self.product_more&&self.product_cursor>0,"sku_source":self.sku_source,"pending":pending,"edits":edits,"trash":self.trash_rows.iter().map(|row|{let mut r=row["report"].clone();r["deleted_by"]=row["deleted_by"].clone();r["deleted_at"]=row["deleted_at"].clone();r["purge_after"]=row["purge_after"].clone();r["purge_started"]=row["purge_started"].clone();r}).collect::<Vec<_>>(),"trash_next":self.trash_next,"trash_retention":self.trash_retention,"history":if ever{self.admin_rows.clone()}else{vec![]},"history_next":if ever{self.audit_next}else{None},"usage":if ever{self.usage_aggregate.clone()}else{Value::Null},"usage_status":self.usage_status,"logs_status":self.logs_status,"import":import,"save_counter":self.web_save_counter,"edit_counter":self.web_edit_counter})
 }
 fn web_input(&self,v:&Value,paths:Vec<std::path::PathBuf>)->R<Input>{
  let txt=|k:&str|->R<String>{v[k].as_str().filter(|s|s.len()<=250).map(str::to_owned).ok_or_else(||format!("Thiếu hoặc sai trường {k}"))};
  let sku=txt("sku")?;
  let product=self.products.get(&sku).ok_or("SKU không có trong danh mục")?;if string(product,"product_name").trim().is_empty()||string(product,"base_unit").trim().is_empty(){return Err("Danh mục thiếu tên sản phẩm hoặc Base Units".into())}
  let base_override=v["base_override"].as_str().filter(|s|!s.is_empty()).map(str::to_owned);
  if let Some(b)=&base_override{if b.len()>32||b.is_empty()||b.starts_with(['=','+','-','@']){return Err("Base Units không hợp lệ".into())}}
  let input=Input{sku,date:txt("date")?,hour:txt("hour")?,minute:txt("minute")?,shift:txt("shift")?,location:queue::normalize_location(&txt("location")?)?,qty:txt("qty")?,base_override,paths};
  if chrono::NaiveDate::parse_from_str(&input.date,"%Y-%m-%d").is_err()||!input.hour.parse::<u32>().is_ok_and(|n|n<24)||!input.minute.parse::<u32>().is_ok_and(|n|n<60)||!input.qty.parse::<u32>().is_ok_and(|n|n>0&&n<=999999999)||!matches!(input.shift.as_str(),"Ca 1"|"Ca 2"){return Err("Ngày, giờ, ca hoặc số lượng không hợp lệ".into())}
  Ok(input)
 }
 pub fn web_action(&mut self,ctx:&egui::Context,op:&str,v:&Value,paths:Vec<std::path::PathBuf>)->R<()>{
  if op=="auto_sync_toggle"{let on=v["enabled"].as_bool().ok_or("Trạng thái đồng bộ không hợp lệ")?;auto_pref_save(on)?;AUTO_DOWNLOAD.store(on,Ordering::Release);self.manual_read=false;self.manual_edits=false;if !on{self.full_cancel.store(true,Ordering::Relaxed);if self.full_request.take().is_some(){self.full_running=false;}self.full_auto_bootstrap=false;self.full_plan=None;self.catalog_refresh=false;self.report_refresh=false;self.read_trash_due=false;self.read_audit_due=false;self.audit_more=false;self.log_more=false;self.full_status="Đã tắt tự đồng bộ".into();self.sync_status="Chỉ đồng bộ thủ công".into();}else{self.full_auto_due=true;self.next_image_read=Instant::now();self.next_refresh=Instant::now();self.next_archive_read=Instant::now();self.next_read=Instant::now();self.next_sync=Instant::now();self.next_edit=Instant::now();self.auto_sync=!self.offline;self.sync_status="Đã bật tự đồng bộ".into();}self.web_revision=self.web_revision.wrapping_add(1);return Ok(())}
  if op=="full_sync_cancel"{if self.full_running{self.full_cancel.store(true,std::sync::atomic::Ordering::Relaxed);if self.full_request.take().is_some(){self.full_running=false;self.full_auto_bootstrap=false;self.full_auto_due=false;self.next_image_read=Instant::now()+Duration::from_secs(300);self.full_status="Đã dừng đồng bộ".into();}self.web_revision=self.web_revision.wrapping_add(1);}return Ok(())}
   if op=="export_cancel"{if self.export_plan.as_ref().is_some_and(|p|v["id"]==p.id){self.export_plan=None;self.web_revision=self.web_revision.wrapping_add(1);}return Ok(())}
  if op=="verify_device"{if self.busy{return Err("Đang xử lý".into())}if self.profile.is_none(){self.send(Job::DeviceConnect,ctx);}else{self.send(Job::Reconnect,ctx);}return Ok(())}
  let p=self.profile.clone().ok_or("Máy chưa được duyệt")?;
  if p.role=="device"{crate::device::identity()?.business_approval_age()?;}
  if (self.busy&&!self.worker_background)||self.queued_foreground.is_some(){return Err("Đang xử lý, chưa thể nhận yêu cầu mới".into())}
  let report=||self.reports.get(v["id"].as_str().unwrap_or("")).cloned().ok_or("Phiếu không có trong dữ liệu hiện tại".to_owned());
  let confirmed=||if v["confirmed"]==true{Ok(())}else{Err("Cần xác nhận thao tác".to_owned())};
  let online=||if self.offline{Err("Cần kết nối Internet".to_owned())}else{Ok(())};
  let read=||if p.read{Ok(())}else{Err("Không có quyền xem phiếu".to_owned())};
  let owner=||if crate::device::ever_owner()&&(!self.offline||crate::device::identity().and_then(|i|i.cached_age()).is_ok()){Ok(())}else{Err("Máy chưa xác minh quyền xem lịch sử".to_owned())};
  let job=match op{
   "save"=>{if !p.entry{return Err("Không có quyền nhập".into())}if paths.is_empty(){return Err("Cần tối thiểu 1 ảnh hiện trạng".into())}let input=self.web_input(v,paths)?;self.input=input.clone();if p.role=="device"{return self.start_local_save(input,ctx)}Job::Save(input)}
   "edit"=>{read()?;confirmed()?;let r=report()?;if !may_edit(&p,&r){return Err("Không có quyền sửa phiếu".into())}if v["version"]!=r["version"]{return Err("Phiếu đã thay đổi, tải lại trước khi sửa".into())}let mut draft=EditDraft::from_report(&r);draft.input=self.web_input(v,paths)?;if let Some(retained)=v["retained"].as_array(){let requested:Vec<u64>=retained.iter().filter_map(Value::as_u64).collect();if requested.len()!=retained.len()||requested.iter().any(|i|!draft.retained.contains(i))||requested.iter().collect::<std::collections::BTreeSet<_>>().len()!=requested.len(){return Err("Danh sách ảnh giữ lại không hợp lệ".into())}draft.retained=requested;}if draft.retained.len()+draft.input.paths.len()>5{return Err("Tối đa 5 ảnh".into())}Job::Edit(draft)}
   "delete"=>{read()?;online()?;confirmed()?;let ids=v["ids"].as_array().filter(|x|!x.is_empty()&&x.len()<=100).ok_or("Chọn tối đa 100 phiếu")?;let mut rows=vec![];for item in ids{let r=self.reports.get(item["id"].as_str().unwrap_or("")).ok_or("Không tìm thấy phiếu")?;if item["version"]!=r["version"]{return Err("Có phiếu đã thay đổi, tải lại trước khi xóa".into())}rows.push(r.clone());}Job::DeleteMany(rows,String::new())}
   "restore"=>{read()?;online()?;confirmed()?;let r=self.trash_rows.iter().find(|r|r["report"]["report_id"]==v["id"]&&r["report"]["version"]==v["version"]).map(|r|r["report"].clone()).ok_or("Phiếu đã thay đổi hoặc không có trong thùng rác")?;Job::Restore(r)}
   "refresh_reports"=>{read()?;online()?;if p.role=="device"{self.request_read(false,true,false,false,false);return Ok(())}self.report_loaded=false;self.report_refresh=true;Job::Pull(false,self.report_cursor)}
   "refresh_sku"=>{online()?;if p.role=="device"{self.request_read(true,false,false,false,false);return Ok(())}self.catalog_refresh=true;Job::Pull(true,self.product_cursor)}
   "refresh_sku_source"=>{online()?;self.catalog_refresh=true;Job::RefreshSource(self.product_cursor)}
   "sync_range"=>{read()?;if p.role!="device"||self.read_inflight||self.full_running||self.busy||self.local_save.is_some(){return Err("Chờ đồng bộ hiện tại kết thúc".into())}let days=v["days"].as_u64().filter(|d|matches!(d,0|30|60|90)).ok_or("Phạm vi không hợp lệ")? as u32;if days==self.report_days{return Ok(())}let _guard=CACHE_WRITE_LOCK.lock().map_err(|_|"Khóa cache lỗi")?;let mut cache=crate::cache::Cache::open()?;cache.set_report_days(&p.username,days)?;let snap=cache.snapshot(&p.username,true)?;self.report_days=days;self.reports=snap.reports;self.report_cursor=snap.report_cursor;self.report_loaded=snap.reports_complete;self.report_more=!snap.reports_complete;self.report_refresh=true;self.full_plan=None;self.full_auto_due=true;self.next_image_read=Instant::now();self.next_read=Instant::now();self.full_status="Đã đổi phạm vi đồng bộ".into();self.web_revision=self.web_revision.wrapping_add(1);return Ok(())}
   "full_sync_plan"=>{read()?;online()?;if p.role!="device"{return Err("Chỉ hỗ trợ máy đã duyệt".into())}if self.full_running{return Err("Đang kiểm tra đồng bộ toàn bộ".into())}self.full_plan=None;self.full_auto_bootstrap=false;self.full_status="Đang đối chiếu dữ liệu và ảnh local".into();self.full_running=true;self.full_cancel=Default::default();self.full_progress=Default::default();self.full_seen=0;self.full_request=Some(ReadKind::FullPlan);self.next_read=Instant::now();self.web_revision=self.web_revision.wrapping_add(1);return Ok(())}
    "full_sync_confirm"=>{read()?;online()?;confirmed()?;if p.role!="device"||self.full_running{return Err("Chưa sẵn sàng đồng bộ toàn bộ".into())}let plan=self.full_plan.as_ref().filter(|p|v["id"]==p.id).cloned().ok_or("Kiểm tra lại dung lượng trước khi tải")?;self.full_plan=None;self.full_running=true;self.full_status="Đang kiểm tra lại dung lượng và đồng bộ".into();self.full_cancel=Default::default();self.full_progress=Default::default();self.full_seen=0;self.full_request=Some(ReadKind::FullExecute(plan,self.full_cancel.clone(),self.full_progress.clone()));self.next_read=Instant::now();self.web_revision=self.web_revision.wrapping_add(1);return Ok(())}
    "sync"=>{online()?;self.manual_edits=true;self.request_read(true,p.read,true,crate::device::ever_owner(),true);self.next_sync=Instant::now();self.next_edit=Instant::now();Job::SyncPending}
   "queue"=>Job::QueueList,
   "edit_queue"=>Job::EditList,
   "retry_edit"|"archive_edit"|"rebase_edit"=>{read()?;let id=v["id"].as_str().ok_or("Thiếu ID thao tác")?.to_owned();let (_,desired,status,_)=self.edit_queue.iter().find(|x|x.0==id).ok_or("Không có thao tác chờ")?;if op=="retry_edit"{online()?;Job::RetryEdit(id)}else{confirmed()?;if status!="CONFLICT"{return Err("Không có xung đột".into())}if op=="archive_edit"{Job::ArchiveEdit(id)}else{online()?;if !self.report_loaded{return Err("Cần tải đầy đủ dữ liệu Google".into())}let current=self.reports.get(&string(&desired["report"],"report_id")).ok_or("Phiếu Google không còn tồn tại")?;if current["version"]!=v["version"]{return Err("Phiếu Google đã thay đổi".into())}Job::RebaseEdit(id,current.clone())}}}
   "trash"|"trash_next"=>{read()?;if p.role=="device"{self.request_read(false,false,true,false,false);return Ok(())}Job::Trash(if op=="trash_next"{self.trash_next.ok_or("Không còn trang tiếp")?}else{1})}
   "history"|"history_next"=>{owner()?;if p.role=="device"{self.request_read(false,false,false,true,false);return Ok(())}Job::AdminRead(true,if op=="history_next"{Some(self.audit_next.ok_or("Không còn trang cũ hơn")?)}else{None})}
   "logs"=>{owner()?;Job::Logs(false)}
   "archive_refresh_logs"=>{owner()?;self.request_read(false,false,false,false,true);return Ok(())}
   "upload_logs"=>{owner()?;confirmed()?;Job::Logs(true)}
   "open_logs"=>{owner()?;Job::OpenLogs}
   "usage"=>{owner()?;Job::Usage(true)}
   "export_prepare"=>{read()?;self.export_plan=None;Job::PrepareExport(v["word"]==true)}
   "export"=>{read()?;let plan=self.export_plan.as_ref().filter(|p|v["id"]==p.id).ok_or("Chưa tải dữ liệu cho lần xuất này")?;if plan.local&&v["local_confirmed"]!=true{return Err("Cần xác nhận xuất dữ liệu local".into())}let dates=v["dates"].as_array().ok_or("Chọn ngày xuất")?.iter().map(|x|x.as_str().map(str::to_owned).ok_or("Ngày không hợp lệ".to_owned())).collect::<R<Vec<_>>>()?;let shift=string(v,"shift");let rows=crate::export::select_dates(&plan.rows,&dates,&shift,plan.word)?;let from=dates.iter().min().cloned().ok_or("Chọn ngày xuất")?;let to=dates.iter().max().cloned().ok_or("Chọn ngày xuất")?;let word=plan.word;let local=plan.local;let path=if word{rfd::FileDialog::new().pick_folder()}else{rfd::FileDialog::new().add_filter("Excel",&["xlsx"]).set_file_name(crate::export::default_filename(false,&from,&to,&shift)?).save_file()};let Some(path)=path else{return Ok(())};self.export_plan=None;Job::Export(word,path,rows,from,to,shift,local)}
   "import"=>{online()?;if !p.import||self.product_more||self.product_cursor==0{return Err("Cần quyền và danh mục đã tải đủ".into())}let Some(path)=rfd::FileDialog::new().add_filter("Excel",&["xlsx"]).pick_file()else{return Ok(())};Job::Import(path,self.products.clone())}
   "import_commit"=>{online()?;confirmed()?;if !p.import{return Err("Không có quyền nhập SKU".into())}let x=self.import_preview.clone().ok_or("Chưa phân tích Excel")?;let chosen=v["skus"].as_array().ok_or("Thiếu lựa chọn")?;let mut changes=x.new.clone();for r in &mut changes{r["expected"]=Value::Null;}for(old,new)in &x.conflicts{if chosen.iter().any(|v|v==&old["sku"]){let mut row=new.clone();row["expected"]=json!({"change_seq":old["change_seq"],"product_name":old["product_name"],"base_unit":old["base_unit"]});changes.push(row);}}if changes.is_empty()||changes.len()>100000{return Err("Số lượng SKU không hợp lệ".into())}Job::CommitCatalog(x,changes,self.import_batch.clone())}
   "view_image"|"save_image"=>{read()?;let r=report()?;let seq=v["sequence"].as_u64().ok_or("Thiếu thứ tự ảnh")?;let im=r["_images"].as_array().and_then(|a|a.iter().find(|i|i["sequence"].as_u64()==Some(seq))).cloned().ok_or("Ảnh không tồn tại")?;if op=="view_image"{Job::ViewImage(im)}else{let Some(path)=rfd::FileDialog::new().set_file_name(format!("Pickface-{}-{}.img",string(&r,"sku"),seq)).save_file()else{return Ok(())};Job::SaveImage(im,path)}}
   _=>return Err("Nghiệp vụ chưa được hỗ trợ".into())
  };self.send(job,ctx);Ok(())
 }
}

#[cfg(test)]mod export_refresh_tests{use super::*;#[test]fn export_pull_commits_only_after_final_page(){let d=tempfile::tempdir().unwrap();let mut c=crate::cache::Cache::at(d.path().join("cache.db")).unwrap();let row=|seq,id|json!({"change_seq":seq,"report":{"report_id":id},"images":[]});c.apply("u",false,0,1,false,&[row(1,"old")]).unwrap();let r=pull_export_reports(&mut c,"u",|a|if a==1{Ok(Page{changes:vec![row(2,"new")],cursor:2,more:true,sku_source:Value::Null})}else{Err("NETWORK_UNAVAILABLE: test".into())});assert!(r.is_err());assert_eq!(c.report_snapshot("u").unwrap().0,1);let (seq,rows)=pull_export_reports(&mut c,"u",|a|if a==1{Ok(Page{changes:vec![row(2,"new")],cursor:2,more:true,sku_source:Value::Null})}else{Ok(Page{changes:vec![json!({"change_seq":3,"deleted":true,"report":{"report_id":"old"}})],cursor:3,more:false,sku_source:Value::Null})}).unwrap();assert_eq!(seq,3);assert_eq!(rows.len(),1);assert_eq!(rows[0]["report_id"],"new");}}

fn reconnect_delay(failures:u32,background:bool,jitter:u64)->u64{let cap=if background{900}else{300};let exponential=60u64.saturating_mul(1u64<<failures.saturating_sub(1).min(4));exponential.saturating_add(jitter.min(15)).min(cap)}
#[cfg(test)]mod pfd227_reconnect_tests{use super::*;#[test]fn bounded_backoff(){assert_eq!(reconnect_delay(1,false,0),60);assert_eq!(reconnect_delay(2,false,0),120);assert_eq!(reconnect_delay(3,false,15),255);assert_eq!(reconnect_delay(100,false,15),300);assert_eq!(reconnect_delay(100,true,15),900);}}

#[cfg(test)]mod pfd227_scheduler_tests{use super::*;#[test]fn independent_rolling_lanes_and_total_budget(){let t=Instant::now();let mut s=Scheduler::default();for _ in 0..120{s.reserve(RequestClass::Regular,t);s.inflight=0}assert_eq!(s.wait(RequestClass::Regular,t),3600);assert_eq!(s.wait(RequestClass::Bootstrap,t),0);assert_eq!(s.wait(RequestClass::Upload,t),0);for _ in 0..360{s.reserve(RequestClass::Bootstrap,t);s.inflight=0}assert_eq!(s.wait(RequestClass::Bootstrap,t),3600);for _ in 0..120{s.reserve(RequestClass::Upload,t);s.inflight=0}assert_eq!(s.wait(RequestClass::Upload,t),3600);assert_eq!(s.wait(RequestClass::Manual,t),0);assert_eq!(s.wait(RequestClass::Upload,t+Duration::from_secs(3600)),0);}}

#[cfg(test)]mod adaptive_pacing_tests{use super::*;#[test]fn increases_for_slow_large_transfers_and_recovers_with_success(){let mut s=Scheduler::default();assert_eq!(s.spacing(RequestClass::Bootstrap),Duration::from_secs(1));for _ in 0..12{s.observe(Duration::from_secs(20),12_000_000,true)}assert!(s.spacing(RequestClass::Bootstrap)>Duration::from_secs(3));for _ in 0..20{s.observe(Duration::from_secs(2),0,false)}assert!(s.spacing(RequestClass::Regular)<=Duration::from_secs(5));assert_eq!(s.spacing(RequestClass::Manual),Duration::from_millis(250));for _ in 0..40{s.observe(Duration::from_millis(300),2000,true)}assert!(s.spacing(RequestClass::Regular)<=Duration::from_millis(1010));}}
