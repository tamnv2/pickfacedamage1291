//! Local reminder; only ordinary Windows Wi-Fi with explicit user consent.
use serde_json::{Value,json};
use std::{time::{Duration,Instant},sync::mpsc,io::{Read,Write}};
type R<T>=Result<T,String>;
fn minutes(v:&Value)->R<u64>{v.as_u64().filter(|n|[30,60,90,120].contains(n)).ok_or("Chọn 30, 60, 90 hoặc 120 phút".into())}
fn valid(s:&str,max:usize)->bool{!s.is_empty()&&s.len()<=max&&s.trim()==s&&s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b' '|b'.'|b'_'|b'@'|b'-'))}
fn config(v:&Value)->R<Value>{for (k,max) in [("office",32),("pda",32),("profile",128)]{if !v[k].as_str().is_some_and(|s|valid(s,max)){return Err("Tên Wi-Fi hoặc profile không hợp lệ".into())}}if v["office"]==v["pda"]{return Err("Hai SSID phải khác nhau".into())}Ok(json!({"office":v["office"],"pda":v["pda"],"profile":v["profile"],"minutes":minutes(&v["minutes"])?,"approved":v["approved"]==true}))}
fn load()->Option<Value>{let f=std::fs::File::open(crate::storage::path("wifi-reminder-v227.json").ok()?).ok()?;let mut b=Vec::new();f.take(4097).read_to_end(&mut b).ok()?;if b.len()>4096{return None}config(&serde_json::from_slice(&b).ok()?).ok()}
fn save(v:&Value)->R<()>{let p=crate::storage::path("wifi-reminder-v227.json")?;let tmp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));let r=(||->R<()>{let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp).map_err(|_|"Không lưu được cấu hình")?;f.write_all(v.to_string().as_bytes()).map_err(|_|"Không lưu được cấu hình")?;f.sync_all().map_err(|_|"Không lưu được cấu hình")?;drop(f);crate::secure::replace(&tmp,&p)})();if r.is_err(){let _=std::fs::remove_file(tmp);}r}
fn ssid(s:&str)->Option<&str>{let mut it=s.lines().filter_map(|l|{let(k,v)=l.split_once(':')?;(k.trim()=="SSID").then_some(v.trim())});let name=it.next()?;if it.next().is_some()||!valid(name,32){return None}let connected=s.lines().filter_map(|l|l.split_once(':')).filter(|(k,v)|k.trim()=="State"&&v.trim().eq_ignore_ascii_case("connected")).count();(connected==1).then_some(name)}
#[cfg(windows)]
fn netsh(args:&[String])->R<String>{use std::os::windows::process::CommandExt;#[link(name="kernel32")]extern "system"{fn GetSystemDirectoryW(buf:*mut u16,size:u32)->u32;}let mut buf=[0u16;32768];let n=unsafe{GetSystemDirectoryW(buf.as_mut_ptr(),buf.len() as u32)}as usize;if n==0||n>=buf.len(){return Err("Không tìm được công cụ Windows".into())}let path=std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n])).join("netsh.exe");let o=std::process::Command::new(path).args(args).creation_flags(0x08000000).output().map_err(|_|"Windows từ chối yêu cầu Wi-Fi")?;if !o.status.success()||o.stdout.len()>65536{return Err("Windows từ chối yêu cầu Wi-Fi".into())}Ok(String::from_utf8_lossy(&o.stdout).into_owned())}
#[cfg(not(windows))]
fn netsh(_: &[String])->R<String>{Err("Chỉ hỗ trợ Windows".into())}
// These names are available only to the local Settings dialog. No credentials,
// BSSID, MAC, raw command output, or profile XML is collected or uploaded.
fn scan_names(s:&str,profiles:bool)->Vec<String>{
 let mut result=std::collections::BTreeSet::new();
 for l in s.lines(){let Some((key,value))=l.split_once(':')else{continue};let key=key.trim();
  let ok=if profiles{matches!(key,"All User Profile"|"Current User Profile"|"Group Policy Profile")}else{key.strip_prefix("SSID ").is_some_and(|n|!n.is_empty()&&n.bytes().all(|b|b.is_ascii_digit()))};
  let name=value.trim();if ok&&valid(name,if profiles{128}else{32}){result.insert(name.to_owned());}if result.len()>=128{break}
 }result.into_iter().collect()
}
pub fn choices()->Value{
 let current=netsh(&["wlan".into(),"show".into(),"interfaces".into()]).ok().and_then(|s|ssid(&s).map(str::to_owned));
 let networks=netsh(&["wlan".into(),"show".into(),"networks".into(),"mode=ssid".into()]).ok();
 let profiles=netsh(&["wlan".into(),"show".into(),"profiles".into()]).ok();
 let mut names=scan_names(networks.as_deref().unwrap_or(""),false);
 if let Some(name)=&current{if !names.contains(name){names.push(name.clone());names.sort();}}
 json!({"current":current,"networks":names,"profiles":scan_names(profiles.as_deref().unwrap_or(""),true),"manual":networks.is_none()||profiles.is_none()})
}
fn office(c:&Value)->R<bool>{let s=netsh(&["wlan".into(),"show".into(),"interfaces".into()])?;Ok(ssid(&s).is_some_and(|s|c["office"].as_str()==Some(s)))}
fn connect(c:&Value)->R<()>{let c=config(c)?;if c["approved"]!=true||!office(&c)?{return Err("Không xác minh được Office hoặc profile được phép; hãy dùng giao diện Windows.".into())}netsh(&["wlan".into(),"connect".into(),format!("name={}",c["profile"].as_str().unwrap()),format!("ssid={}",c["pda"].as_str().unwrap())])?;Ok(())}
#[derive(Default)]struct Clock{since:Option<Instant>,due:bool}
impl Clock{fn observe(&mut self,office:bool,t:Instant,n:u64){if !office{*self=Self::default();return}let start=*self.since.get_or_insert(t);self.due=t.saturating_duration_since(start)>=Duration::from_secs(n*60)}fn snooze(&mut self,t:Instant){self.since=Some(t);self.due=false}}
enum Work{Check(R<bool>),Connect(R<()>)}
pub struct Reminder{c:Option<Value>,clock:Clock,next:Instant,rx:Option<mpsc::Receiver<Work>>,connecting:bool}
impl Reminder{
 pub fn new()->Self{Self{c:load(),clock:Clock::default(),next:Instant::now(),rx:None,connecting:false}}
 pub fn state(&self)->Value{json!({"config":self.c,"due":self.clock.due,"connecting":self.connecting})}
 pub fn due(&self)->bool{self.clock.due}
 pub fn configure(&mut self,v:&Value)->R<()>{if self.rx.is_some(){return Err("Đang kiểm tra Wi-Fi".into())}let c=config(v)?;save(&c)?;self.c=Some(c);self.clock=Clock::default();self.next=Instant::now();Ok(())}
 pub fn answer(&mut self,v:&Value,fault:bool)->R<()>{if !fault||!self.clock.due||self.rx.is_some(){return Err("Cảnh báo không còn hiệu lực".into())}let mut c=self.c.clone().ok_or("Chưa cấu hình Wi-Fi")?;let n=minutes(&v["minutes"])?;c["minutes"]=json!(n);let yes=v["yes"]==true;if yes&&(c["approved"]!=true||v["confirmed"]!=true){return Err("Cần profile được phép và xác nhận".into())}save(&c)?;self.c=Some(c.clone());let t=Instant::now();self.clock.snooze(t);self.next=t+Duration::from_secs(n*60);if yes{let(tx,rx)=mpsc::channel();self.rx=Some(rx);self.connecting=true;std::thread::spawn(move||{let _=tx.send(Work::Connect(connect(&c)));});}Ok(())}
 pub fn tick(&mut self,fault:bool)->(bool,Option<R<()>>){let t=Instant::now();let mut changed=false;let mut result=None;if !fault{changed=self.clock.due||self.clock.since.is_some();self.clock=Clock::default();self.next=t}let outcome=self.rx.as_ref().map(|r|r.try_recv());match outcome{Some(Ok(w))=>{self.rx=None;match w{Work::Check(r)=>{if fault{if let Some(c)=&self.c{let n=minutes(&c["minutes"]).unwrap_or(30);self.clock.observe(r.unwrap_or(false),t,n);self.next=if self.clock.due{t+Duration::from_secs(300)}else{self.clock.since.map(|s|s+Duration::from_secs(n*60)).unwrap_or(t+Duration::from_secs(300))};changed=true}}},Work::Connect(r)=>{self.connecting=false;result=Some(r);changed=true}}},Some(Err(mpsc::TryRecvError::Disconnected))=>{self.rx=None;self.connecting=false;self.clock=Clock::default();self.next=t+Duration::from_secs(300);changed=true},_=>{}}if fault&&t>=self.next&&self.rx.is_none(){if let Some(c)=self.c.clone(){let(tx,rx)=mpsc::channel();self.rx=Some(rx);self.next=t+Duration::from_secs(300);std::thread::spawn(move||{let _=tx.send(Work::Check(office(&c)));});}}(changed,result)}
}
#[cfg(test)]mod tests{use super::*;#[test]fn ssid_exact(){assert_eq!(ssid("State : connected\nSSID : test-office\nBSSID : 01:23"),Some("test-office"));assert_eq!(ssid("State : connected\nBSSID : test-office"),None);assert_eq!(ssid("State : connected\nSSID : test-office\nSSID : other"),None);assert_eq!(ssid("State : disconnected\nSSID : test-office"),None)}#[test]fn timer(){let t=Instant::now();let mut c=Clock::default();c.observe(true,t,30);c.observe(true,t+Duration::from_secs(1799),30);assert!(!c.due);c.observe(true,t+Duration::from_secs(1800),30);assert!(c.due);c.snooze(t+Duration::from_secs(1800));c.observe(true,t+Duration::from_secs(5400),60);assert!(c.due);c.observe(false,t+Duration::from_secs(5401),60);assert!(!c.due);for n in [30,60,90,120]{assert!(minutes(&json!(n)).is_ok())}assert!(minutes(&json!(31)).is_err());assert!(!valid("bad\nname",32));}}

#[cfg(test)]mod selection_tests{use super::*;#[test]fn picks_only_ssids_and_saved_profile_names(){assert_eq!(scan_names("SSID 1 : Office-test\nBSSID 1 : aa:bb\nSSID 2 : Internet-test\nSSID 3 : Office-test\nSSID 4 : \nSSID x : no",false),vec!["Internet-test","Office-test"]);assert_eq!(scan_names("All User Profile : net-profile\nCurrent User Profile : other\nKey Content : synthetic-secret\nSSID 1 : not-profile",true),vec!["net-profile","other"]);}#[test]fn distinct_roles_and_saved_interval(){let mut c=json!({"office":"office-v1","pda":"internet-v1","profile":"existing-profile","minutes":60,"approved":true});assert_eq!(config(&c).unwrap()["minutes"],60);c["office"]=json!("internet-v1");assert!(config(&c).is_err());c["office"]=json!("office-v2");c["pda"]=json!("internet-v2");c["approved"]=json!(false);assert_eq!(config(&c).unwrap()["approved"],false);}}
