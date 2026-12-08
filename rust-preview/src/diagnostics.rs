use std::{path::{Path,PathBuf},io::Write,sync::{Mutex,OnceLock}};
use serde_json::{Value,json};
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
pub fn root()->R<PathBuf>{crate::storage::root()}
fn valid_uid(uid:&str)->bool{!uid.is_empty()&&uid.len()<150&&uid.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
pub fn log_dir(uid:&str)->R<PathBuf>{if !valid_uid(uid){return Err("UID sai".into())}let p=crate::storage::path("logs")?.join(uid);std::fs::create_dir_all(&p).map_err(err)?;Ok(p)}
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
 if meta.file_type().is_symlink(){return 0}#[cfg(windows)]{use std::os::windows::fs::MetadataExt;if meta.file_attributes()&0x400!=0{return 0}}if meta.is_file(){return meta.len()}if !meta.is_dir(){return 0}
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
pub fn resources()->R<Value>{let inv=crate::storage::inventory()?;let mut database=0u64;let mut images=0u64;let mut logs=0u64;for row in inv["groups"].as_array().into_iter().flatten(){let n=row["bytes"].as_u64().unwrap_or(0);match row["id"].as_str().unwrap_or(""){"queue"|"cache"|"archive"=>database=database.saturating_add(n),"originals"|"drafts"|"image-cache"=>images=images.saturating_add(n),"logs"=>logs=n,_=>{}}}Ok(json!({"total":inv["total"],"database":database,"images":images,"logs":logs,"ram":ram()}))}
pub fn storage_snapshot()->R<Value>{let mut v=crate::storage::inventory()?;v["ram_bytes"]=json!(ram());v["measured_at"]=json!(chrono::Utc::now().to_rfc3339());Ok(v)}
pub fn open_dir(p:&Path)->R<()>{std::fs::create_dir_all(p).map_err(err)?;std::process::Command::new("explorer.exe").arg(p).spawn().map_err(err)?;Ok(())}
pub fn open_url(url:&str)->R<()>{if !matches!(url,"https://drive.google.com/drive/folders/16jDCy5_Z1X5cKJyNPR1rn_ZqbExQSAeC"|"https://drive.google.com/drive/folders/1Z19VgAAmCN1u7z_xSSztx9IVuq3kFSlK"|"https://github.com/tamnv2/pickfacedamage1291/releases"){return Err("URL ngoài phạm vi".into())}std::process::Command::new("explorer.exe").arg(url).spawn().map_err(err)?;Ok(())}
struct Meter{v:Value,last:std::time::Instant,persist:bool}
static COUNTERS:OnceLock<Mutex<Meter>>=OnceLock::new();
fn periods()->(String,String,String){
 let now=chrono::Utc::now().with_timezone(&chrono::FixedOffset::east_opt(7*3600).unwrap());(now.format("%Y-%m-%d-%H").to_string(),now.format("%Y-%m-%d").to_string(),now.format("%Y-%m").to_string())
}
fn fresh_meter()->Value{let (hour,day,month)=periods();json!({"device_id":format!("rust-{}",uuid::Uuid::new_v4().simple()),"hour":hour,"day":day,"month":month,"hour_metrics":{},"day_metrics":{},"month_metrics":{}})}
fn meter_file()->R<PathBuf>{crate::storage::path("usage-v2.json")}
fn load_meter()->Meter{
 let mut v=fresh_meter();let mut persist=true;
 if let Ok(p)=meter_file(){match std::fs::read(p){Ok(bytes)=>{match serde_json::from_slice::<Value>(&bytes){Ok(old) if old["device_id"].as_str().is_some_and(|x|x.starts_with("rust-")&&valid_uid(x))&&["hour_metrics","day_metrics","month_metrics"].iter().all(|k|old[*k].is_object())=>v=old,_=>persist=false}},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(_)=>persist=false}}else{persist=false}
 Meter{v,last:std::time::Instant::now()-std::time::Duration::from_secs(60),persist}
}
fn rotate(v:&mut Value){
 let (h,d,m)=periods();
 for (k,b,value) in [("month","month_metrics",m),("day","day_metrics",d),("hour","hour_metrics",h)]{if v[k]!=value{v[k]=json!(value);v[b]=json!({});}}
}
fn add(v:&mut Value,key:&str,n:u64){rotate(v);for b in ["hour_metrics","day_metrics","month_metrics"]{let old=v[b][key].as_u64().unwrap_or(0);v[b][key]=json!(old.saturating_add(n));}}
fn persist_meter(m:&mut Meter)->R<()>{
 if !m.persist{return Err("Không đọc được usage cũ; không ghi đè.".into())}
 let p=meter_file()?;let t=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));
 let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&t).map_err(err)?;f.write_all(&serde_json::to_vec(&m.v).map_err(err)?).map_err(err)?;f.sync_all().map_err(err)?;drop(f);crate::secure::replace(&t,&p)?;m.last=std::time::Instant::now();Ok(())
}
pub fn meter(key:&str,n:u64){
 if n==0||key.len()>128||!key.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||b==b'_'){return}
 let lock=COUNTERS.get_or_init(||Mutex::new(load_meter()));if let Ok(mut m)=lock.lock(){add(&mut m.v,key,n);if m.last.elapsed()>=std::time::Duration::from_secs(15){let _=persist_meter(&mut m);}}
}
pub fn flush()->R<()>{if let Some(lock)=COUNTERS.get(){let mut m=lock.lock().map_err(|_|"Usage lock lỗi")?;persist_meter(&mut m)?;}Ok(())}
pub fn usage()->Value{COUNTERS.get().and_then(|v|v.lock().ok().map(|mut m|{rotate(&mut m.v);m.v.clone()})).unwrap_or_else(||json!({}))}
pub fn snapshot()->R<(String,Value)>{
 let lock=COUNTERS.get_or_init(||Mutex::new(load_meter()));let mut m=lock.lock().map_err(|_|"Usage lock lỗi")?;rotate(&mut m.v);persist_meter(&mut m)?;
 let id=m.v["device_id"].as_str().ok_or("Thiếu ID máy")?.to_owned();let mut snap=m.v.clone();snap.as_object_mut().unwrap().remove("device_id");snap["schema"]=json!(1);snap["app_version"]=json!(env!("CARGO_PKG_VERSION"));
 let sum=|names:&[&str]|->R<u64>{let mut n=0u64;for name in names{let p=crate::storage::path(name)?;n=n.saturating_add(size(&p));}Ok(n)};let db=sum(&["outbox-v2.db","outbox-v2.db-wal","outbox-v2.db-shm","read-cache-v2.db","read-cache-v2.db-wal","read-cache-v2.db-shm","local-archive-v218.db","local-archive-v218.db-wal","local-archive-v218.db-shm"])?;let imgs=sum(&["originals","drafts","image-cache"])?;snap["gauges"]=json!({"local_database_bytes":db,"local_images_bytes":imgs,"local_ram_bytes":ram()});Ok((id,snap))
}
pub fn aggregate(entries:&[Value],truncated:bool)->Value{
 let (hour,day,month)=periods();let now=chrono::Utc::now().timestamp_millis();let mut latest=std::collections::BTreeMap::<String,&Value>::new();
 for e in entries{if e["action"]!="USAGE_SNAPSHOT_V146"||e["details"]["schema"]!=1{continue}let Some(id)=e["device_id"].as_str().filter(|x|!x.is_empty())else{continue};let t=e["server_time"].as_i64().unwrap_or(0);if latest.get(id).is_none_or(|old|old["server_time"].as_i64().unwrap_or(0)<t){latest.insert(id.to_owned(),e);}}
 let mut total=json!({"hour":hour,"day":day,"month":month,"hour_metrics":{},"day_metrics":{},"month_metrics":{},"gauges":{},"active_clients":0,"month_clients":0,"truncated":truncated,"clients":[]});
 fn merge(dst:&mut Value,src:&Value){if let Some(o)=src.as_object(){for(k,v)in o{if let Some(n)=v.as_u64(){dst[k]=json!(dst[k].as_u64().unwrap_or(0).saturating_add(n));}}}}
 for (id,e) in latest{let s=&e["details"];let ts=e["server_time"].as_i64().unwrap_or(0);let active=ts>0&&now.saturating_sub(ts)<90*60*1000;
  if s["month"]!=month{continue}total["month_clients"]=json!(total["month_clients"].as_u64().unwrap_or(0)+1);merge(&mut total["month_metrics"],&s["month_metrics"]);
  if s["day"]==day{merge(&mut total["day_metrics"],&s["day_metrics"]);}if s["hour"]==hour{merge(&mut total["hour_metrics"],&s["hour_metrics"]);}
  if active{total["active_clients"]=json!(total["active_clients"].as_u64().unwrap_or(0)+1);merge(&mut total["gauges"],&s["gauges"]);}
  total["clients"].as_array_mut().unwrap().push(json!({"device_id":id,"username":e["username"],"app_version":s["app_version"],"active":active,"server_time":ts}));
 }
 total
}
#[cfg(test)]mod tests{use super::*;#[test]fn only_static_metrics(){let mut m=fresh_meter();add(&mut m,"test_counter",1);add(&mut m,"test_counter",2);assert_eq!(m["month_metrics"]["test_counter"],3);assert!(!valid_uid("../outside"));}#[test]fn latest_per_device(){let (_,_,month)=periods();let a=json!({"action":"USAGE_SNAPSHOT_V146","device_id":"a","server_time":1,"details":{"schema":1,"month":month,"month_metrics":{"apps_script_requests":2}}});let mut b=a.clone();b["server_time"]=json!(2);b["details"]["month_metrics"]["apps_script_requests"]=json!(3);let out=aggregate(&[a,b],false);assert_eq!(out["month_metrics"]["apps_script_requests"],3);assert_eq!(out["month_clients"],1);}}

struct Transfer{op:String,up:u64,total_up:u64,down:u64,total_down:Option<u64>,phase:&'static str,start:std::time::Instant,phase_start:std::time::Instant,up_rate:f64}
static TRANSFERS:OnceLock<Mutex<std::collections::BTreeMap<u64,Transfer>>>=OnceLock::new();
static TRANSFER_ID:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
fn transfers()->&'static Mutex<std::collections::BTreeMap<u64,Transfer>>{TRANSFERS.get_or_init(||Mutex::new(std::collections::BTreeMap::new()))}
pub struct TransferGuard(u64);
impl TransferGuard{
 pub fn new(op:&str,total:u64)->Self{let id=TRANSFER_ID.fetch_add(1,std::sync::atomic::Ordering::Relaxed);let now=std::time::Instant::now();if let Ok(mut m)=transfers().lock(){m.insert(id,Transfer{op:if op.len()<=64&&op.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'){op.to_owned()}else{"gateway".into()},up:0,total_up:total,down:0,total_down:None,phase:"upload",start:now,phase_start:now,up_rate:0.});}Self(id)}
 pub fn reader(&self,bytes:Vec<u8>)->TransferReader{TransferReader{cursor:std::io::Cursor::new(bytes),id:self.0}}
 pub fn uploaded(&self,n:u64){if let Ok(mut m)=transfers().lock(){if let Some(t)=m.get_mut(&self.0){t.up=n.min(t.total_up);if t.up>=t.total_up{t.up_rate=t.up as f64/t.phase_start.elapsed().as_secs_f64().max(0.001);t.phase="wait";}}}}
 pub fn response(&self,total:Option<u64>){if let Ok(mut m)=transfers().lock(){if let Some(t)=m.get_mut(&self.0){if t.phase=="upload"{t.up_rate=t.up as f64/t.phase_start.elapsed().as_secs_f64().max(0.001);}t.phase="download";t.phase_start=std::time::Instant::now();t.total_down=total;}}}
 pub fn received(&self,n:u64){if let Ok(mut m)=transfers().lock(){if let Some(t)=m.get_mut(&self.0){t.down=t.down.saturating_add(n);}}}
}
impl Drop for TransferGuard{fn drop(&mut self){if let Ok(mut m)=transfers().lock(){m.remove(&self.0);}}}
pub struct TransferReader{cursor:std::io::Cursor<Vec<u8>>,id:u64}
impl std::io::Read for TransferReader{fn read(&mut self,buf:&mut [u8])->std::io::Result<usize>{let n=std::io::Read::read(&mut self.cursor,buf)?;if let Ok(mut m)=transfers().lock(){if let Some(t)=m.get_mut(&self.id){t.up=t.up.saturating_add(n as u64);if t.up>=t.total_up&&t.phase=="upload"{t.up_rate=t.up as f64/t.phase_start.elapsed().as_secs_f64().max(0.001);t.phase="wait";}}}Ok(n)}}
pub fn transfer_snapshot()->Value{let Ok(m)=transfers().lock()else{return json!([])};json!(m.values().map(|t|json!({"operation":t.op,"phase":t.phase,"up":t.up,"up_total":t.total_up,"down":t.down,"down_total":t.total_down,"up_rate":if t.phase=="upload"{t.up as f64/t.phase_start.elapsed().as_secs_f64().max(0.001)}else{t.up_rate},"down_rate":if t.phase=="download"{t.down as f64/t.phase_start.elapsed().as_secs_f64().max(0.001)}else{0.},"elapsed_ms":t.start.elapsed().as_millis() as u64})).collect::<Vec<_>>())}

#[cfg(test)]mod transfer_tests{use super::*;use std::io::Read;#[test]fn transfer_counts_payload_and_cleans_up(){let g=TransferGuard::new("synthetic_transfer_test",4);let mut r=g.reader(vec![1,2,3,4]);let mut b=vec![];r.read_to_end(&mut b).unwrap();g.response(Some(8));g.received(3);let s=transfer_snapshot();let t=s.as_array().unwrap().iter().find(|x|x["operation"]=="synthetic_transfer_test").unwrap();assert_eq!(t["up"],4);assert_eq!(t["up_total"],4);assert_eq!(t["down"],3);assert_eq!(t["down_total"],8);assert!(t["up_rate"].as_f64().unwrap()>0.);drop(g);assert!(!transfer_snapshot().as_array().unwrap().iter().any(|x|x["operation"]=="synthetic_transfer_test"));}}
