//! Optional, application-scoped routing for approved direct Internet traffic.
//! Reqwest 0.12 does not expose the connected socket. Keep its TLS and HTTP
//! contracts unchanged: an authenticated, HTTPS CONNECT-only loopback relay
//! supplies a verified Windows socket. No OS route, DNS, adapter or proxy changes.
use base64::Engine;
use reqwest::blocking::{Client, ClientBuilder};
use std::{
    io, net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    ops::Deref,
    sync::{Arc, Mutex, OnceLock, Weak, atomic::{AtomicU64, AtomicU8, Ordering}},
    time::{Duration, Instant},
};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::{TcpListener,TcpStream}, sync::{oneshot,Semaphore}};

type R<T> = Result<T,String>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter { index:u32, identity:String, ip:Ipv4Addr }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route { SystemDefault, Wifi(Adapter), ApprovedProxy(String) }
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Interface { index:u32, identity:String, kind:u32, ips:Vec<Ipv4Addr> }

fn usable(ip:Ipv4Addr)->bool{
    !ip.is_unspecified()&&!ip.is_loopback()&&!ip.is_link_local()&&!ip.is_multicast()&&!ip.is_broadcast()
}
fn choose(enabled:bool, interfaces:&[Interface])->R<Route>{
    if !enabled{return Ok(Route::SystemDefault)}
    let wifi:Vec<_>=interfaces.iter().filter(|a|a.kind==71).collect();
    if wifi.is_empty(){return Err("WIFI_UNAVAILABLE: Wi-Fi chưa kết nối".into())}
    if wifi.len()!=1{return Err("WIFI_AMBIGUOUS: Có nhiều card Wi-Fi đang hoạt động".into())}
    let a=wifi[0];
    if a.ips.is_empty(){return Err("WIFI_UNAVAILABLE: Wi-Fi chưa có IPv4 sử dụng được".into())}
    if a.ips.len()!=1||a.index==0||a.identity.is_empty(){return Err("WIFI_AMBIGUOUS: Không xác định duy nhất địa chỉ Wi-Fi".into())}
    Ok(Route::Wifi(Adapter{index:a.index,identity:a.identity.clone(),ip:a.ips[0]}))
}
#[cfg(windows)]
pub(crate) fn interfaces()->R<Vec<Interface>>{
    use std::{ffi::CStr,ptr};
    use windows_sys::Win32::{
        NetworkManagement::IpHelper::{GetAdaptersAddresses,IP_ADAPTER_ADDRESSES_LH},
        Networking::WinSock::{AF_INET,SOCKADDR_IN},
    };
    let mut size=15000u32;
    for _ in 0..3{
        if size as usize>4*1024*1024{return Err("ADAPTER_ENUM_FAILED: Kích thước danh sách card vượt giới hạn".into())}
        // Aligned storage for the Windows SDK structures and linked records.
        let mut buf=vec![0usize;(size as usize+std::mem::size_of::<usize>()-1)/std::mem::size_of::<usize>()];
        let first=buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let rc=unsafe{GetAdaptersAddresses(AF_INET as u32,14,ptr::null_mut(),first,&mut size)};
        if rc==111{continue}
        if rc==232{return Ok(vec![])}
        if rc!=0{return Err(format!("ADAPTER_ENUM_FAILED: Windows {rc}"))}
        let mut output=Vec::new();let mut p=first;
        while !p.is_null(){
            let a=unsafe{&*p};
            if a.OperStatus==1&&(a.IfType==6||a.IfType==71){
                let index=unsafe{a.Anonymous1.Anonymous.IfIndex};
                let identity=if a.AdapterName.is_null(){String::new()}else{unsafe{CStr::from_ptr(a.AdapterName.cast())}.to_string_lossy().into_owned()};
                let mut ips=Vec::new();let mut u=a.FirstUnicastAddress;
                while !u.is_null(){
                    let v=unsafe{&*u};let address=v.Address;
                    if v.DadState==4&&!address.lpSockaddr.is_null()&&address.iSockaddrLength>=std::mem::size_of::<SOCKADDR_IN>() as i32{
                        let sockaddr=unsafe{&*address.lpSockaddr.cast::<SOCKADDR_IN>()};
                        if sockaddr.sin_family==AF_INET{
                            let ip=Ipv4Addr::from(unsafe{sockaddr.sin_addr.S_un.S_addr}.to_ne_bytes());
                            if usable(ip)&&!ips.contains(&ip){ips.push(ip)}
                        }
                    }
                    u=v.Next;
                }
                ips.sort_unstable();
                output.push(Interface{index,identity,kind:a.IfType,ips});
            }
            p=a.Next;
        }
        output.sort_by(|a,b|a.index.cmp(&b.index).then_with(||a.identity.cmp(&b.identity)).then_with(||a.kind.cmp(&b.kind)).then_with(||a.ips.cmp(&b.ips)));
        return Ok(output)
    }
    Err("ADAPTER_ENUM_FAILED: Danh sách card thay đổi liên tục".into())
}
#[cfg(not(windows))]
pub(crate) fn interfaces()->R<Vec<Interface>>{Err("Chọn card Wi-Fi chỉ hỗ trợ Windows".into())}

// 0=system policy, 1=direct Wi-Fi, 2=explicitly approved launcher proxy.
static OPTIONS:OnceLock<AtomicU8>=OnceLock::new();
fn config()->serde_json::Value{
    crate::storage::path("network-prefs.json").ok().and_then(|p|std::fs::read(p).ok())
      .filter(|b|b.len()<=4096).and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or_default()
}
fn decode_options(v:&serde_json::Value)->u8{
    // New UI has one automatic mode. Old launcher mode is migrated to the
    // policy-checked auto preference, not to an implicitly trusted proxy.
    let on=v["auto_route"].as_bool().or_else(||v["prefer_wifi"].as_bool()).unwrap_or(true);
    if on{1}else{0}
}
fn options()->&'static AtomicU8{OPTIONS.get_or_init(||AtomicU8::new(decode_options(&config())))}
pub fn mode()->u8{options().load(Ordering::Acquire)&3}
pub fn fallback()->bool{options().load(Ordering::Acquire)&4!=0}
pub fn preferred()->bool{mode()!=0}
pub fn set_preferred(on:bool)->R<()>{set_options(if on{1}else{0},false)}
pub fn set_options(m:u8,_fb:bool)->R<()>{
    use std::io::Write;
    if m>1{return Err("Chế độ mạng không hợp lệ".into())}
    // E144: legacy clients/config cannot silently re-enable Ethernet fallback.
    let fb=false;
    let p=crate::storage::path("network-prefs.json")?;
    let tmp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));
    let value=serde_json::json!({"auto_route":m!=0,"prefer_wifi":m!=0,"mode":"direct","fallback_when_wifi_absent":fb});
    let result=(||{
        let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp).map_err(|_|"Không ghi được cấu hình mạng".to_owned())?;
        f.write_all(value.to_string().as_bytes()).map_err(|_|"Không ghi được cấu hình mạng".to_owned())?;
        f.sync_all().map_err(|_|"Không lưu được cấu hình mạng".to_owned())?;drop(f);
        crate::secure::replace(&tmp,&p)
    })();
    if result.is_err(){let _=std::fs::remove_file(&tmp);}result?;
    options().store(m|if fb{4}else{0},Ordering::Release);
    if let Ok(mut last)=summary_cell().lock(){last.clear();}
    if let Ok(mut seen)=LOG_LOCK.get_or_init(||Mutex::new(std::collections::BTreeMap::new())).lock(){seen.clear();}
    event("PREFERENCE",match m{0=>"SYSTEM",1=>"WIFI_DIRECT",_=>"WIFI_PROXY"},None,None);
    Ok(())
}
// Only a consistent, explicit HTTP loopback proxy from the launching process is
// accepted. Never read another project's config, guess a port or persist a port.
fn parse_proxy(raw:&str)->Option<String>{
    let u=reqwest::Url::parse(raw).ok()?;
    if u.scheme()!="http"||u.host_str()!=Some("127.0.0.1")||u.port().unwrap_or(0)==0||
       !u.username().is_empty()||u.password().is_some()||u.path()!="/"||u.query().is_some()||u.fragment().is_some(){return None}
    Some(format!("http://127.0.0.1:{}",u.port()?))
}
const PROXY_ENV:[&str;6]=["HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"];
pub(crate) fn launcher_proxy()->R<String>{
    let mut found=None;
    for k in PROXY_ENV{if let Some(v)=std::env::var_os(k){if v.is_empty(){continue}
        let parsed=v.to_str().and_then(parse_proxy).ok_or("PROXY_POLICY: Proxy không phải loopback hợp lệ")?;
        if found.as_ref().is_some_and(|old|old!=&parsed){return Err("PROXY_POLICY: Cấu hình proxy không nhất quán".into())}
        found=Some(parsed);
    }}
    found.ok_or("PROXY_NOT_CONFIGURED: Hãy mở lại từ Network Switch được IT cho phép".into())
}
// Diagnostics may observe the launcher environment; this never changes routing.
pub(crate) fn inherited_proxy_present()->bool{
    PROXY_ENV.iter().any(|k|std::env::var_os(k).is_some_and(|v|!v.is_empty()))
}
fn diagnostic_contract(http:&str,https:&str,all:&str,no_proxy:&str)->Option<String>{
    let p=parse_proxy(http)?;
    if parse_proxy(https).as_ref()!=Some(&p)||parse_proxy(all).as_ref()!=Some(&p){return None}
    if no_proxy!="localhost,127.0.0.1,::1"{return None}
    Some(p)
}
pub(crate) fn diagnostic_launcher_proxy()->R<String>{
    let http=std::env::var("HTTP_PROXY").unwrap_or_default();
    let https=std::env::var("HTTPS_PROXY").unwrap_or_default();
    let all=std::env::var("ALL_PROXY").unwrap_or_default();
    let no=std::env::var("NO_PROXY").unwrap_or_default();
    let p=diagnostic_contract(&http,&https,&all,&no).ok_or("LAUNCHER_CONTRACT_INVALID")?;
    if launcher_proxy()?!=p{return Err("LAUNCHER_CONTRACT_INVALID".into())}
    Ok(p)
}
#[test]
fn switch_diagnostic_contract_is_strict(){
    let p="http://127.0.0.1:32123";
    assert!(diagnostic_contract(p,p,p,"localhost,127.0.0.1,::1").is_some());
    assert!(diagnostic_contract(p,p,"http://127.0.0.1:32124","localhost,127.0.0.1,::1").is_none());
    assert!(diagnostic_contract(p,p,p,"*").is_none());
    assert!(diagnostic_contract("http://user:pass@127.0.0.1:32123",p,p,"localhost,127.0.0.1,::1").is_none());
    assert!(diagnostic_contract("http://192.0.2.1:32123",p,p,"localhost,127.0.0.1,::1").is_none());
}
// Only static codes and numeric values enter network logs; never record URL,
// hostname, IP, proxy port, raw exception, request body or credentials.
pub fn log_dir()->R<std::path::PathBuf>{
    let p=crate::storage::path("logs")?;
    std::fs::create_dir_all(&p).map_err(|_|"Không tạo được thư mục log")?;
    let p=crate::storage::path("logs")?.join("network-diagnostics");
    std::fs::create_dir_all(&p).map_err(|_|"Không tạo được thư mục chẩn đoán mạng")?;
    let m=std::fs::symlink_metadata(&p).map_err(|_|"Không kiểm tra được thư mục chẩn đoán")?;
    if !m.is_dir()||m.file_type().is_symlink(){return Err("Thư mục chẩn đoán không hợp lệ".into())}
    #[cfg(windows)] {use std::os::windows::fs::MetadataExt;if m.file_attributes()&0x400!=0{return Err("Thư mục chẩn đoán là reparse point".into())}}
    Ok(p)
}
fn safe_log_file(p:&std::path::Path)->bool{
    match std::fs::symlink_metadata(p){
        Ok(m)=>{if !m.is_file()||m.file_type().is_symlink(){return false}
            #[cfg(windows)] {use std::os::windows::fs::MetadataExt;if m.file_attributes()&0x400!=0{return false}}
            true},
        Err(e)=>e.kind()==io::ErrorKind::NotFound
    }
}
static SUMMARY:OnceLock<Mutex<std::collections::BTreeMap<&'static str,serde_json::Value>>>=OnceLock::new();
fn summary_cell()->&'static Mutex<std::collections::BTreeMap<&'static str,serde_json::Value>>{SUMMARY.get_or_init(||Mutex::new(std::collections::BTreeMap::new()))}
pub fn summary()->serde_json::Value{summary_cell().lock().map(|m|serde_json::json!(*m)).unwrap_or_default()}
fn update_summary(stage:&'static str,code:&'static str,number:Option<u32>,elapsed:Option<u64>){
    let key=match (stage,code){("ADAPTER","WIFI_UP")=>"wifi",("ADAPTER","ETHERNET_UP")=>"ethernet",("ADAPTER","ENUM_FAILED")=>"adapter_error",("POLICY","WINDOWS_PROXY_OR_PAC"|"WINDOWS_PROXY_UNKNOWN"|"DIRECT_POLICY_CLEAR"|"ENV_PROXY_PRESENT")=>"policy",("GATEWAY_PAC",_)=>"gateway_policy",("GITHUB_PAC",_)=>"github_policy",("FIREBASE_PAC",_)=>"firebase_policy",("GATEWAY_ROUTE",_)=>"gateway_route",("FIREBASE_ROUTE",_)=>"firebase_route",("GITHUB_ROUTE",_)=>"github_route",("ROUTE",_)=>"route",("GATEWAY"|"GATEWAY_PROBE",_)=>"gateway",("FIREBASE_AUTH","FIREBASE_AUTH_VERIFIED"|"FIREBASE_AUTH_NOT_APPLICABLE"|"FIREBASE_AUTH_SESSION_REQUIRED"|"FIREBASE_AUTH_FAILED")=>"firebase_auth",("FIREBASE_RTDB","FIREBASE_RTDB_READ_VERIFIED"|"FIREBASE_RTDB_WRITE_VERIFIED")=>"firebase_access",("FIREBASE_AUTH"|"FIREBASE_RTDB",_)=>"firebase",("GITHUB_API"|"GITHUB_DOWNLOAD"|"GITHUB_PROBE",_)=>"github",_=>return};
    if let Ok(mut m)=summary_cell().lock(){m.insert(key,serde_json::json!({"code":code,"number":number,"elapsed_ms":elapsed,"time":chrono::Utc::now().to_rfc3339()}));}
}
// Closed vocabulary: even a future caller cannot accidentally write an arbitrary
// string (URL, raw error, credential, IP or record) to this diagnostic stream.
fn log_group(stage:&str,code:&str)->Option<&'static str>{
    if !matches!(stage,"PREFERENCE"|"ADAPTER"|"ROUTE"|"POLICY"|"PROXY"|"CONNECT"|"GATEWAY_TCP"|"FIREBASE_AUTH_TCP"|"FIREBASE_RTDB_TCP"|"GITHUB_TCP"|"UNKNOWN_TCP"|"GATEWAY_OPERATION"|"OWNER_VERIFY"|"OWNER_ACTIVATE"|"GATEWAY"|"GATEWAY_PROBE"|"FIREBASE_AUTH"|"FIREBASE_RTDB"|"GITHUB_API"|"GITHUB_DOWNLOAD"|"GITHUB_PROBE"|"GATEWAY_PAC"|"GITHUB_PAC"|"FIREBASE_PAC"|"GATEWAY_ROUTE"|"FIREBASE_ROUTE"|"GITHUB_ROUTE"){return None}
    if !matches!(code,
        "SYSTEM"|"WIFI_DIRECT"|"WIFI_PROXY"|"ENV_PROXY_PRESENT"|"WINDOWS_AUTO_DETECT"|"WINDOWS_PAC_CONFIGURED"|"WINDOWS_EXPLICIT_PROXY"|"WINHTTP_PROXY_ACCESS_TYPE"|"WINDOWS_PROXY_UNKNOWN"|"WINDOWS_PROXY_OR_PAC"|"DIRECT_POLICY_CLEAR"|"PAC_RESOLUTION_STARTED"|"PAC_RESOLUTION_SUCCESS"|"PAC_REDIRECT_URL_RESOLVED"|"PAC_RESULT_DIRECT"|"PAC_RESULT_PROXY"|"PAC_RESOLUTION_FAILED"|"PAC_NOT_CONFIGURED"|"PAC_RESULT_UNKNOWN"|"PAC_POLICY_CONFLICT"|"PAC_SESSION_ERROR"|"PAC_CALLBACK_ERROR"|"PAC_RESOLVER_ERROR"|"PAC_CALLBACK_TIMEOUT"|"PAC_ASYNC_ERROR"|"PAC_START_ERROR"|"PAC_RESULT_ERROR"|"PAC_RESOLUTION_RETRY"|
        "SYSTEM_DEFAULT"|"ENUM_FAILED"|"ADAPTER_ENUM_FAILED"|"WIFI_UP"|"ETHERNET_UP"|"SYSTEM_FALLBACK_WIFI_ABSENT"|"WIFI_AMBIGUOUS"|"WIFI_UNAVAILABLE"|"NOT_CONFIGURED"|"POLICY_REJECTED"|"PROXY_UNAVAILABLE"|"PROXY_POLICY_REJECTED"|"APPROVED_LOOPBACK_PROXY_UNVERIFIED_INTERFACE"|"LOOPBACK_PROXY_SELECTED"|"WIFI_DIRECT_SELECTED"|"DIRECT_WIFI_ROUTE_SELECTED"|"PAC_PROXY_ROUTE_SELECTED"|"PAC_DIRECT_DEFAULT_SELECTED"|"PAC_ROUTE_UNAVAILABLE"|"WIFI_PROXY_UNBOUND"|"FALLBACK_TO_DEFAULT_ROUTE"|"CLIENT_BUILD_FAILED"|
        "NETWORK_CHANGED_BEFORE_DNS"|"DNS_RESOLUTION_FAILED"|"DNS_NO_ALLOWED_PUBLIC_IPV4"|"DNS_ALLOWED_IPV4_COUNT"|"DNS_RESOLVED"|"NETWORK_CHANGED_AFTER_DNS"|"WIFI_INTERFACE_AND_SOURCE_MATCH"|"WIFI_INTERFACE_BOUND"|"WIFI_ROUTE_VERIFIED"|"INTERFACE_MISMATCH"|"SOURCE_IP_MISMATCH"|"DIAL_FAILED"|"DIAL_TIMEOUT"|"DESTINATION_OR_AUTH_REJECTED"|"CONNECT_UPSTREAM_FAILED"|
        "TLS_FAILED"|"TLS_VERIFIED_HTTP_RESPONSE"|"TLS_HANDSHAKE_OK"|"TLS_CERTIFICATE_ERROR"|"HTTP_TIMEOUT"|"CONNECT_OR_TLS_FAILED"|"REDIRECT_REJECTED"|"BODY_FAILED"|"DECODE_FAILED"|"HTTP_FAILED"|"SERVICE_ACCESS_DENIED"|"PROXY_AUTH_REQUIRED"|"PROXY_AUTH_NEGOTIATED"|"FIREBASE_AUTH_VERIFIED"|"FIREBASE_AUTH_NOT_APPLICABLE"|"FIREBASE_AUTH_SESSION_REQUIRED"|"FIREBASE_AUTH_FAILED"|"FIREBASE_RTDB_READ_VERIFIED"|"FIREBASE_RTDB_WRITE_VERIFIED"|"RATE_LIMITED"|"HTTP_RESPONSE"|"HTTP_ERROR"|"BUSINESS_RESPONSE_OK"|"BUSINESS_RESPONSE_DENIED"|
        "PROXY_CONNECT_FAILED"|"PROXY_CONNECT_TRANSIENT"|"PROXY_CONNECT_RETRY"|"HTTP_REDIRECT"|"DNS_LOOPBACK_COUNT"|"DNS_OTHER_IPV4_COUNT"|"DNS_IPV6_COUNT"|"OWNER_REQUEST_STARTED"|"OWNER_SERVER_CONFIRMED"|"OWNER_RESPONSE_INVALID"|"OWNER_TRANSPORT_FAILED"|"OWNER_CREDENTIAL_DENIED"|"OWNER_SESSION_EXPIRED"|"OWNER_DEVICE_REVOKED"|"OWNER_REQUEST_FAILED"|"OWNER_LOCAL_VERIFIED"|"OWNER_LOCAL_SAVE_FAILED"|"OWNER_OFFLINE_BLOCKED"|
        "IMAGE_READ"|"REPORT_WRITE"|"SYNC_READ"|"SKU"|"AUTH"|"OTHER"){return None}
    Some(if code.starts_with("PAC_"){"POLICY"}else if code.starts_with("DNS_"){"DNS"}else if code.starts_with("TLS_"){"TLS"}else if code.starts_with("PROXY_AUTH_"){"PROXY"}else if stage.ends_with("_ROUTE"){"ROUTE"}else if stage.ends_with("_TCP"){"TCP"}else if stage=="CONNECT"{"PROXY"}else if stage=="PREFERENCE"{"ROUTE"}else if stage.starts_with("OWNER_"){"AUTH"}else if stage.starts_with("GATEWAY"){"GATEWAY"}else if stage.starts_with("FIREBASE"){"FIREBASE"}else if stage.starts_with("GITHUB"){"GITHUB"}else{match stage{"ADAPTER"=>"ADAPTER","ROUTE"=>"ROUTE","POLICY"=>"POLICY","PROXY"=>"PROXY",_=>return None}})
}
fn record(stage:&str,code:&str,number:Option<u32>,elapsed:Option<u64>)->Option<Vec<u8>>{
    let group=log_group(stage,code)?;
    let mut bytes=serde_json::to_vec(&serde_json::json!({"time":chrono::Utc::now().to_rfc3339(),"version":env!("CARGO_PKG_VERSION"),"group":group,"stage":stage,"code":code,"number":number,"elapsed_ms":elapsed})).ok()?;
    bytes.push(b'\n');Some(bytes)
}
const LOG_SEGMENT:u64=512*1024;
fn append_record(dir:&std::path::Path,bytes:&[u8])->io::Result<()>{
    use std::io::Write;
    use fs2::FileExt;
    let file=dir.join("network-current.jsonl");let previous=dir.join("network-previous.jsonl");let lock=dir.join("network.lock");
    if ![&file,&previous,&lock].iter().all(|p|safe_log_file(p)){return Err(io::Error::other("unsafe diagnostic path"))}
    if bytes.len() as u64>LOG_SEGMENT{return Err(io::Error::other("record too large"))}
    let l=std::fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(lock)?;
    l.try_lock_exclusive()?;
    if file.metadata().is_ok_and(|m|m.len().saturating_add(bytes.len() as u64)>LOG_SEGMENT){
        crate::secure::replace(&file,&previous).map_err(io::Error::other)?;
    }
    let mut f=std::fs::OpenOptions::new().create(true).append(true).open(file)?;
    f.write_all(bytes)
}
static LOG_LOCK:OnceLock<Mutex<std::collections::BTreeMap<(&'static str,&'static str,Option<u32>),Instant>>>=OnceLock::new();
pub fn event(stage:&'static str,code:&'static str,number:Option<u32>,elapsed:Option<u64>){
    if log_group(stage,code).is_none(){return}
    let Ok(mut seen)=LOG_LOCK.get_or_init(||Mutex::new(std::collections::BTreeMap::new())).lock()else{return};
    let now=Instant::now();let key=(stage,code,number);
    // Deduplicate only consecutive results for a stage; preserve transitions.
    let latest=seen.iter().filter(|((s,_,_),_)|*s==stage).max_by_key(|(_,t)|*t).map(|(k,t)|(*k,*t));
    if let Some((last,t))=latest{if last==key&&now.duration_since(t)<Duration::from_secs(10){update_summary(stage,code,number,elapsed);return}}
    update_summary(stage,code,number,elapsed);
    if seen.len()>256{seen.retain(|_,t|now.duration_since(*t)<Duration::from_secs(10));if seen.len()>256{seen.clear();}}
    let (Ok(dir),Some(bytes))=(log_dir(),record(stage,code,number,elapsed))else{return};
    if append_record(&dir,&bytes).is_ok(){seen.insert(key,now);}
}
pub fn http_error(service:&'static str,e:&reqwest::Error){
    let mut cause=std::error::Error::source(e);let mut tls=false;let mut cert=false;let mut proxy_auth=e.status().is_some_and(|s|s.as_u16()==407);
    while let Some(c)=cause{let msg=c.to_string().to_ascii_lowercase();if msg.contains("proxy authentication required")||msg.contains("407 proxy"){proxy_auth=true;}if let Some(err)=c.downcast_ref::<rustls::Error>(){tls=true;cert=matches!(err,rustls::Error::InvalidCertificate(_));break}cause=c.source();}
    event(service,if proxy_auth{"PROXY_AUTH_REQUIRED"}else if cert{"TLS_CERTIFICATE_ERROR"}else if tls{"TLS_FAILED"}else if e.is_timeout(){"HTTP_TIMEOUT"}else if e.is_connect(){"CONNECT_OR_TLS_FAILED"}else if e.is_redirect(){"REDIRECT_REJECTED"}else if e.is_body(){"BODY_FAILED"}else if e.is_decode(){"DECODE_FAILED"}else{"HTTP_FAILED"},e.status().map(|v|v.as_u16() as u32),None);
}
pub fn http_status(service:&'static str,status:reqwest::StatusCode,started:Instant){
    // HTTP status is obtained only after reqwest validated the HTTPS connection.
    if status.as_u16()!=407{event(service,"TLS_VERIFIED_HTTP_RESPONSE",None,None);}
    event(service,match status.as_u16(){401|403=>"SERVICE_ACCESS_DENIED",407=>"PROXY_AUTH_REQUIRED",429=>"RATE_LIMITED",301|302|303|307|308=>"HTTP_REDIRECT",_ if status.is_success()=>"HTTP_RESPONSE",_=>"HTTP_ERROR"},Some(status.as_u16() as u32),Some(started.elapsed().as_millis() as u64));
}
// Respect configured corporate proxies rather than replacing them with the
// application's direct transport. An explicit proxy/PAC or uncertain proxy
// discovery is a fail-closed condition for the optional Wi-Fi route.
#[cfg(windows)]
fn direct_policy(approved_launcher:bool)->R<()>{
    use std::{ffi::c_void,ptr::null_mut};
    if !approved_launcher&&PROXY_ENV.iter().any(|k|std::env::var_os(k).is_some_and(|v|!v.is_empty())){
        event("POLICY","ENV_PROXY_PRESENT",None,None);
        return Err("PROXY_POLICY: Máy có proxy môi trường; hãy sử dụng chế độ mạng mặc định".into())
    }
    #[repr(C)] struct IeProxy{auto_detect:i32,pac:*mut u16,proxy:*mut u16,bypass:*mut u16}
    #[repr(C)] struct WinHttpProxy{access_type:u32,proxy:*mut u16,bypass:*mut u16}
    #[link(name="winhttp")]extern "system"{
        fn WinHttpGetIEProxyConfigForCurrentUser(config:*mut IeProxy)->i32;
        fn WinHttpGetDefaultProxyConfiguration(config:*mut WinHttpProxy)->i32;
    }
    #[link(name="kernel32")]extern "system"{fn GlobalFree(p:*mut c_void)->*mut c_void;}
    let mut ie=IeProxy{auto_detect:0,pac:null_mut(),proxy:null_mut(),bypass:null_mut()};
    let ie_ok=unsafe{WinHttpGetIEProxyConfigForCurrentUser(&mut ie)}!=0;
    let ie_proxy=ie.auto_detect!=0||!ie.pac.is_null()||!ie.proxy.is_null();
    if ie_ok{event("POLICY","WINDOWS_AUTO_DETECT",Some((ie.auto_detect!=0) as u32),None);event("POLICY","WINDOWS_PAC_CONFIGURED",Some((!ie.pac.is_null()) as u32),None);event("POLICY","WINDOWS_EXPLICIT_PROXY",Some((!ie.proxy.is_null()) as u32),None);}
    for p in [ie.pac,ie.proxy,ie.bypass]{if !p.is_null(){unsafe{GlobalFree(p.cast());}}}
    let mut http=WinHttpProxy{access_type:0,proxy:null_mut(),bypass:null_mut()};
    let http_ok=unsafe{WinHttpGetDefaultProxyConfiguration(&mut http)}!=0;
    let http_proxy=http.access_type!=1||!http.proxy.is_null();
    if http_ok{event("POLICY","WINHTTP_PROXY_ACCESS_TYPE",Some(http.access_type),None);}
    for p in [http.proxy,http.bypass]{if !p.is_null(){unsafe{GlobalFree(p.cast());}}}
    event("POLICY",if !ie_ok||!http_ok{"WINDOWS_PROXY_UNKNOWN"}else if ie_proxy||http_proxy{"WINDOWS_PROXY_OR_PAC"}else{"DIRECT_POLICY_CLEAR"},None,None);
    if !ie_ok||!http_ok||ie_proxy||http_proxy{
        return Err("PROXY_POLICY: Windows có proxy/PAC hoặc tự dò proxy, hoặc chưa xác minh được tuyến trực tiếp. Giữ chế độ mạng mặc định và chính sách IT.".into())
    }
    Ok(())
}
#[cfg(not(windows))]
fn direct_policy(_:bool)->R<()>{Err("Windows only".into())}

// Read-only diagnostics for the exact, unauthenticated service probe URL.
// This never changes the selected route, requests a business endpoint, or
// interprets a PAC result as permission to bypass policy on other URLs.
#[cfg(windows)]
pub fn diagnose_pac(stage:&'static str,url:&reqwest::Url){
    use std::{ffi::c_void,ptr::null_mut,ptr::null};
    if url.scheme()!="https"||url.host_str().is_none_or(|h|!allowed(h))||url.query().is_some()||url.fragment().is_some()||!url.username().is_empty()||url.password().is_some(){return}
    #[repr(C)] struct IeProxy{auto_detect:i32,pac:*mut u16,proxy:*mut u16,bypass:*mut u16}
    #[repr(C)] struct ProxyInfo{access_type:u32,proxy:*mut u16,bypass:*mut u16}
    #[repr(C)] struct AutoOptions{flags:u32,detect:u32,pac:*const u16,reserved:*mut c_void,reserved_number:u32,auto_logon:i32}
    #[link(name="winhttp")]extern "system"{
        fn WinHttpGetIEProxyConfigForCurrentUser(config:*mut IeProxy)->i32;
        fn WinHttpOpen(agent:*const u16,access:u32,proxy:*const u16,bypass:*const u16,flags:u32)->*mut c_void;
        fn WinHttpSetTimeouts(session:*mut c_void,resolve:i32,connect:i32,send:i32,receive:i32)->i32;
        fn WinHttpGetProxyForUrl(session:*mut c_void,url:*const u16,options:*mut AutoOptions,info:*mut ProxyInfo)->i32;
        fn WinHttpCloseHandle(handle:*mut c_void)->i32;
    }
    #[link(name="kernel32")]extern "system"{fn GlobalFree(p:*mut c_void)->*mut c_void;}
    struct Config(IeProxy);
    impl Drop for Config{fn drop(&mut self){for p in [self.0.pac,self.0.proxy,self.0.bypass]{if !p.is_null(){unsafe{GlobalFree(p.cast());}}}}}
    struct Info(ProxyInfo);
    impl Drop for Info{fn drop(&mut self){for p in [self.0.proxy,self.0.bypass]{if !p.is_null(){unsafe{GlobalFree(p.cast());}}}}}
    struct Handle(*mut c_void);
    impl Drop for Handle{fn drop(&mut self){if !self.0.is_null(){unsafe{WinHttpCloseHandle(self.0);}}}}
    let start=Instant::now();
    let mut config=Config(IeProxy{auto_detect:0,pac:null_mut(),proxy:null_mut(),bypass:null_mut()});
    if unsafe{WinHttpGetIEProxyConfigForCurrentUser(&mut config.0)}==0{
        event(stage,"PAC_RESOLUTION_FAILED",io::Error::last_os_error().raw_os_error().map(|n|n as u32),None);return
    }
    let mut opts=AutoOptions{flags:0,detect:0,pac:config.0.pac,reserved:null_mut(),reserved_number:0,auto_logon:0};
    if !config.0.pac.is_null(){opts.flags|=2;}
    if config.0.auto_detect!=0{opts.flags|=1;opts.detect=3;}
    if opts.flags==0{event(stage,"PAC_NOT_CONFIGURED",None,None);return}
    event(stage,"PAC_RESOLUTION_STARTED",None,None);
    let agent:Vec<u16>="PickfaceDamage1291-Rust".encode_utf16().chain(std::iter::once(0)).collect();
    let session=Handle(unsafe{WinHttpOpen(agent.as_ptr(),1,null(),null(),0)});
    if session.0.is_null()||unsafe{WinHttpSetTimeouts(session.0,5000,5000,5000,5000)}==0{
        event(stage,"PAC_RESOLUTION_FAILED",io::Error::last_os_error().raw_os_error().map(|n|n as u32),None);return
    }
    let target:Vec<u16>=url.as_str().encode_utf16().chain(std::iter::once(0)).collect();
    let mut info=Info(ProxyInfo{access_type:0,proxy:null_mut(),bypass:null_mut()});
    let ok=unsafe{WinHttpGetProxyForUrl(session.0,target.as_ptr(),&mut opts,&mut info.0)}!=0;
    let elapsed=Some(start.elapsed().as_millis() as u64);
    if !ok{event(stage,"PAC_RESOLUTION_FAILED",io::Error::last_os_error().raw_os_error().map(|n|n as u32),elapsed);return}
    let code=match info.0.access_type{1 if info.0.proxy.is_null()=>"PAC_RESULT_DIRECT",3 if !info.0.proxy.is_null()=>"PAC_RESULT_PROXY",_=>"PAC_RESULT_UNKNOWN"};
    // Never record proxy/PAC address, host, URL or raw error.
    event(stage,code,None,elapsed);
}
#[cfg(not(windows))]
pub fn diagnose_pac(_:&'static str,_:&reqwest::Url){}

// A launcher-supplied loopback is never implicitly selected by reqwest in
// system/fallback mode. Select the approved proxy mode explicitly, or restart
// outside the launcher; do not silently replace the IT system proxy/PAC.
fn system_route(code:&'static str)->R<Route>{
    if PROXY_ENV.iter().any(|k|std::env::var(k).ok().as_deref().and_then(parse_proxy).is_some()){
        event("PROXY","POLICY_REJECTED",None,None);event("ROUTE","PROXY_POLICY_REJECTED",None,None);
        return Err("PROXY_POLICY: Mở EXE trực tiếp để sử dụng mạng mặc định; proxy loopback cần chọn chế độ rõ ràng".into())
    }
    event("ROUTE",code,None,None);Ok(Route::SystemDefault)
}
fn route_error(e:String)->String{format!("NETWORK_UNAVAILABLE: {e}")}
pub fn route_now()->R<Route>{Ok(Route::SystemDefault)} // Logical client generation; PAC is evaluated at send time.
fn route_now_inner()->R<Route>{
    let cfg=options().load(Ordering::Acquire);let m=cfg&3;let allow_fallback=cfg&4!=0;
    let adapters=interfaces();
    if m==0{
        if let Ok(a)=&adapters{event("ADAPTER","WIFI_UP",Some(a.iter().filter(|v|v.kind==71).count() as u32),None);event("ADAPTER","ETHERNET_UP",Some(a.iter().filter(|v|v.kind==6).count() as u32),None);}else{event("ADAPTER","ENUM_FAILED",None,None);}
        let _=direct_policy(false); // Observation only; default client is not claimed PAC-verified.
        return system_route("SYSTEM_DEFAULT")
    }
    let a=adapters.map_err(|e|{event("ADAPTER","ENUM_FAILED",None,None);event("ROUTE","ADAPTER_ENUM_FAILED",None,None);e})?;
    let wifi=a.iter().filter(|v|v.kind==71).count();
    let ethernet=a.iter().filter(|v|v.kind==6).count();
    event("ADAPTER","WIFI_UP",Some(wifi as u32),None);
    event("ADAPTER","ETHERNET_UP",Some(ethernet as u32),None);
    if wifi==0&&allow_fallback{
        // Automatic fallback must not create a new direct path if PAC/proxy
        // policy cannot be evaluated by this transport. Keep local work safe.
        direct_policy(false).map_err(|e|{event("ROUTE","PROXY_POLICY_REJECTED",None,None);e})?;
        return system_route("FALLBACK_TO_DEFAULT_ROUTE")
    }
    let route=choose(true,&a).map_err(|e|{event("ROUTE",if e.starts_with("WIFI_AMBIGUOUS"){"WIFI_AMBIGUOUS"}else{"WIFI_UNAVAILABLE"},None,None);e})?;
    if m==2{
        let proxy=launcher_proxy().map_err(|e|{event("PROXY",if e.starts_with("PROXY_NOT_CONFIGURED"){"NOT_CONFIGURED"}else{"POLICY_REJECTED"},None,None);event("ROUTE","PROXY_UNAVAILABLE",None,None);e})?;
        direct_policy(true).map_err(|e|{event("ROUTE","PROXY_POLICY_REJECTED",None,None);e})?;
        event("PROXY","LOOPBACK_PROXY_SELECTED",None,None);
        event("ROUTE","APPROVED_LOOPBACK_PROXY_UNVERIFIED_INTERFACE",None,None);
        return Ok(Route::ApprovedProxy(proxy));
    }
    direct_policy(false).map_err(|e|{event("ROUTE","PROXY_POLICY_REJECTED",None,None);e})?;
    event("ROUTE","DIRECT_WIFI_ROUTE_SELECTED",None,None);Ok(route)
}
pub(crate) fn adapter_route()->R<(Vec<Interface>,Option<Route>)>{
    let a=interfaces()?;
    event("ADAPTER","WIFI_UP",Some(a.iter().filter(|v|v.kind==71).count() as u32),None);
    event("ADAPTER","ETHERNET_UP",Some(a.iter().filter(|v|v.kind==6).count() as u32),None);
    let r=if preferred(){Some(choose(true,&a).map_err(route_error)?)}else{None};Ok((a,r))
}
// Native WinHTTP can honor PAC and Windows proxy authentication, but
// does not expose a verified pre-send Wi-Fi socket binding. Never start
// that unbound transport while Ethernet is also up in Wi-Fi mode.
fn native_proxy_allowed_for(on:bool,a:&[Interface])->R<()>{
    if !on{return Ok(())}
    choose(true,a).map_err(route_error)?;
    if a.iter().any(|v|v.kind==6){return Err("NETWORK_UNAVAILABLE: WIFI_PROXY_UNBOUND: PAC yêu cầu Proxy nhưng chưa xác minh được tuyến Wi-Fi khi Ethernet đang kết nối.".into())}
    Ok(())
}
pub(crate) fn guard_native_proxy(stage:&'static str)->R<()>{
    if !preferred(){return Ok(())}
    let a=interfaces().map_err(route_error)?;
    let result=native_proxy_allowed_for(true,&a);
    if result.is_err(){event(stage,"WIFI_PROXY_UNBOUND",None,None);}
    result
}
pub fn snapshot()->serde_json::Value{
    match interfaces(){
        Ok(a)=>serde_json::json!({"enumeration_ok":true,"ethernet_up":a.iter().filter(|v|v.kind==6).count(),"wifi_up":a.iter().filter(|v|v.kind==71).count(),"wifi_with_ipv4":a.iter().filter(|v|v.kind==71&&!v.ips.is_empty()).count()}),
        Err(_)=>serde_json::json!({"enumeration_ok":false})
    }
}
pub struct Resolver { cached:Option<(Instant,u8,bool,R<Route>)> }
impl Resolver{
    pub fn new()->Self{Self{cached:None}}
    pub fn route(&mut self)->R<Route>{
        let on=mode();let fb=fallback();
        if let Some((when,old,old_fb,result))=&self.cached{
            if *old==on&&*old_fb==fb&&when.elapsed()<Duration::from_secs(2){return result.clone()}
        }
        let result=route_now();self.cached=Some((Instant::now(),on,fb,result.clone()));result
    }
}
// Fixed project endpoints only, including the existing approved redirect hosts.
// No arbitrary URLs, ports, public listener, HTTP forward proxy, or TLS interception.
fn service(host:&str)->&'static str{match host{
    "script.google.com"|"script.googleusercontent.com"=>"GATEWAY_TCP",
    "securetoken.googleapis.com"|"identitytoolkit.googleapis.com"=>"FIREBASE_AUTH_TCP",
    "pickface-damage-1291-default-rtdb.asia-southeast1.firebasedatabase.app"=>"FIREBASE_RTDB_TCP",
    "api.github.com"|"github.com"|"release-assets.githubusercontent.com"|"objects.githubusercontent.com"=>"GITHUB_TCP",
    _=>"UNKNOWN_TCP"
}}
pub(crate) fn allowed(host:&str)->bool{
    matches!(host,
        "script.google.com"|"script.googleusercontent.com"|
        "pickface-damage-1291-default-rtdb.asia-southeast1.firebasedatabase.app"|
        "securetoken.googleapis.com"|"identitytoolkit.googleapis.com"|
        "github.com"|"api.github.com"|"release-assets.githubusercontent.com"|"objects.githubusercontent.com")
}
fn destination(ip:Ipv4Addr)->bool{
    let [a,b,c,_]=ip.octets();
    usable(ip)&&!ip.is_private()&&a!=0&&a<224
        &&!(a==100&&(64..=127).contains(&b))
        &&!(a==192&&b==0&&(c==0||c==2))
        &&!(a==192&&b==88&&c==99)
        &&!(a==198&&(b==18||b==19||b==51&&c==100))
        &&!(a==203&&b==0&&c==113)
}
fn parse_connect(header:&[u8], expected:&str)->Option<String>{
    let text=std::str::from_utf8(header).ok()?;
    if !text.is_ascii()||!text.ends_with("\r\n\r\n"){return None}
    let mut lines=text[..text.len()-4].split("\r\n");
    let mut first=lines.next()?.split_ascii_whitespace();
    if first.next()? !="CONNECT"{return None}
    let authority=first.next()?;
    if !matches!(first.next()?,"HTTP/1.0"|"HTTP/1.1")||first.next().is_some(){return None}
    let host=authority.strip_suffix(":443")?.to_ascii_lowercase();
    if !allowed(&host){return None}
    let mut auth=None;
    for line in lines{
        let (name,value)=line.split_once(':')?;
        if name.eq_ignore_ascii_case("Proxy-Authorization"){
            if auth.is_some(){return None}auth=Some(value.trim())
        }
        if name.eq_ignore_ascii_case("Transfer-Encoding")||
            (name.eq_ignore_ascii_case("Content-Length")&&value.trim()!="0"){return None}
    }
    if auth!=Some(expected){return None}
    Some(host)
}
#[cfg(windows)]
fn set_interface(socket:&tokio::net::TcpSocket,a:&Adapter)->io::Result<()>{
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{setsockopt,WSAGetLastError};
    let encoded=a.index.to_be();
    if unsafe{setsockopt(socket.as_raw_socket() as usize,0,31,(&encoded as *const u32).cast(),4)}!=0{
        return Err(io::Error::from_raw_os_error(unsafe{WSAGetLastError()}))
    }
    verify_interface(socket.as_raw_socket() as usize,a.index)
}
#[cfg(windows)]
fn verify_interface(socket:usize,index:u32)->io::Result<()>{
    use windows_sys::Win32::Networking::WinSock::{getsockopt,WSAGetLastError};
    let mut actual=0u32;let mut len=4i32;
    if unsafe{getsockopt(socket,0,31,(&mut actual as *mut u32).cast(),&mut len)}!=0{
        return Err(io::Error::from_raw_os_error(unsafe{WSAGetLastError()}))
    }
    if actual!=index||len!=4{return Err(io::Error::other("INTERFACE_MISMATCH"))}Ok(())
}
#[cfg(windows)]
async fn bound(a:&Adapter,dst:SocketAddrV4,group:&'static str)->io::Result<TcpStream>{
    use std::os::windows::io::AsRawSocket;
    let socket=tokio::net::TcpSocket::new_v4()?;
    set_interface(&socket,a)?;
    socket.bind(SocketAddr::V4(SocketAddrV4::new(a.ip,0)))?;
    event(group,"WIFI_INTERFACE_BOUND",None,None);
    let stream=socket.connect(SocketAddr::V4(dst)).await?;
    verify_interface(stream.as_raw_socket() as usize,a.index)?;
    if stream.local_addr()?.ip()!=std::net::IpAddr::V4(a.ip){return Err(io::Error::other("SOURCE_IP_MISMATCH"))}
    Ok(stream)
}
#[cfg(not(windows))]
async fn bound(_: &Adapter,_:SocketAddrV4,_:&'static str)->io::Result<TcpStream>{Err(io::Error::other("Windows only"))}

async fn connect(a:&Adapter,host:&str)->io::Result<TcpStream>{
    // Revalidate the generation at every actual TCP dial. Never silently route
    // through Ethernet after a Wi-Fi-selected connection fails.
    let group=service(host);
    if !preferred()||interfaces().ok().and_then(|v|choose(true,&v).ok())!=Some(Route::Wifi(a.clone())){event(group,"NETWORK_CHANGED_BEFORE_DNS",None,None);return Err(io::Error::other("NETWORK_CHANGED"))}
    let start=Instant::now();
    let ips=tokio::net::lookup_host((host,443)).await.map_err(|e|{event(group,"DNS_RESOLUTION_FAILED",e.raw_os_error().map(|v|v as u32),Some(start.elapsed().as_millis() as u64));e})?;
    let ips:Vec<_>=ips.collect();
    let eligible=ips.iter().filter(|x|matches!(x,SocketAddr::V4(v) if destination(*v.ip()))).count();
    if eligible==0{
        event(group,"DNS_LOOPBACK_COUNT",Some(ips.iter().filter(|x|matches!(x,SocketAddr::V4(v) if v.ip().is_loopback())).count() as u32),None);
        event(group,"DNS_OTHER_IPV4_COUNT",Some(ips.iter().filter(|x|matches!(x,SocketAddr::V4(v) if !v.ip().is_loopback()&&!destination(*v.ip()))).count() as u32),None);
        event(group,"DNS_IPV6_COUNT",Some(ips.iter().filter(|x|x.is_ipv6()).count() as u32),None);
    }
    event(group,if eligible==0{"DNS_NO_ALLOWED_PUBLIC_IPV4"}else{"DNS_RESOLVED"},Some(eligible as u32),Some(start.elapsed().as_millis() as u64));
    if !preferred()||interfaces().ok().and_then(|v|choose(true,&v).ok())!=Some(Route::Wifi(a.clone())){event(group,"NETWORK_CHANGED_AFTER_DNS",None,None);return Err(io::Error::other("NETWORK_CHANGED"))}
    let mut last=io::Error::other("DNS_FAILED");
    for addr in ips.into_iter().filter_map(|x|match x{SocketAddr::V4(v) if destination(*v.ip())=>Some(v),_=>None}).take(8){
        match tokio::time::timeout(Duration::from_secs(3),bound(a,addr,group)).await{
            Ok(Ok(s))=>{event(group,"WIFI_INTERFACE_AND_SOURCE_MATCH",None,Some(start.elapsed().as_millis() as u64));return Ok(s)},
            Ok(Err(e))=>{event(group,if e.to_string()=="INTERFACE_MISMATCH"{"INTERFACE_MISMATCH"}else if e.to_string()=="SOURCE_IP_MISMATCH"{"SOURCE_IP_MISMATCH"}else{"DIAL_FAILED"},e.raw_os_error().map(|v|v as u32),None);last=e},
            Err(_)=>{event(group,"DIAL_TIMEOUT",None,None);last=io::Error::new(io::ErrorKind::TimedOut,"TCP_TIMEOUT")},
        }
    }
    Err(last)
}
async fn tunnel(mut downstream:TcpStream,a:Adapter,auth:Arc<str>,verified:Arc<AtomicU64>)->io::Result<()>{
    let host=tokio::time::timeout(Duration::from_secs(3),async{
        let mut header=Vec::with_capacity(1024);
        while header.len()<8192{
            header.push(downstream.read_u8().await?);
            if header.ends_with(b"\r\n\r\n"){return Ok::<_,io::Error>(parse_connect(&header,&auth))}
        }
        Ok(None)
    }).await.map_err(|_|io::Error::new(io::ErrorKind::TimedOut,"CONNECT header"))??;
    let Some(host)=host else{
        event("CONNECT","DESTINATION_OR_AUTH_REJECTED",None,None);
        downstream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;return Ok(())
    };
    let mut upstream=match tokio::time::timeout(Duration::from_secs(7),connect(&a,&host)).await{
        Ok(Ok(s))=>s,
        _=>{event(service(&host),"CONNECT_UPSTREAM_FAILED",None,None);downstream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;return Ok(())}
    };
    verified.fetch_add(1,Ordering::Relaxed);
    downstream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?;
    // TLS is end to end in reqwest. Neither requests nor credentials are logged.
    tokio::io::copy_bidirectional(&mut downstream,&mut upstream).await?;
    Ok(())
}
struct Relay{adapter:Adapter,port:u16,password:String,verified:Arc<AtomicU64>,stop:Option<oneshot::Sender<()>>}
impl Drop for Relay{fn drop(&mut self){if let Some(s)=self.stop.take(){let _=s.send(());}}}
impl Relay{
    fn start(adapter:&Adapter)->R<Arc<Self>>{
        let listener=std::net::TcpListener::bind((Ipv4Addr::LOCALHOST,0)).map_err(|_|"Không mở được transport Wi-Fi nội bộ".to_owned())?;
        let port=listener.local_addr().map_err(|_|"Không lấy được cổng transport Wi-Fi".to_owned())?.port();
        listener.set_nonblocking(true).map_err(|_|"Không khởi tạo được transport Wi-Fi".to_owned())?;
        let password=uuid::Uuid::new_v4().simple().to_string()+&uuid::Uuid::new_v4().simple().to_string();
        let auth:Arc<str>=format!("Basic {}",base64::engine::general_purpose::STANDARD.encode(format!("pfd:{password}"))).into();
        let (stop,mut shutdown)=oneshot::channel();let a=adapter.clone();let verified=Arc::new(AtomicU64::new(0));let counter=verified.clone();
        let (tx,rx)=std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new().name("pfd-wifi-transport".into()).spawn(move||{
            let runtime=match tokio::runtime::Builder::new_current_thread().enable_all().max_blocking_threads(4).build(){
                Ok(r)=>r,Err(_)=>{let _=tx.send(false);return}
            };
            runtime.block_on(async move{
                let listener=match TcpListener::from_std(listener){Ok(s)=>s,Err(_)=>{let _=tx.send(false);return}};
                let slots=Arc::new(Semaphore::new(8));let _=tx.send(true);
                loop{
                    tokio::select!{
                        _=&mut shutdown=>break,
                        incoming=listener.accept()=>{
                            match incoming{
                                Ok((stream,peer))=>{
                                    if !peer.ip().is_loopback(){continue}
                                    let Ok(permit)=slots.clone().try_acquire_owned()else{continue};
                                    let a=a.clone();let auth=auth.clone();let counter=counter.clone();
                                    tokio::spawn(async move{let _permit=permit;let _=tunnel(stream,a,auth,counter).await;});
                                }
                                Err(_)=>tokio::time::sleep(Duration::from_millis(100)).await,
                            }
                        }
                    }
                }
            });
            runtime.shutdown_timeout(Duration::from_secs(1));
        }).map_err(|_|"Không tạo được worker transport Wi-Fi".to_owned())?;
        if rx.recv_timeout(Duration::from_secs(3)).ok()!=Some(true){return Err("Không khởi động được transport Wi-Fi".into())}
        Ok(Arc::new(Self{adapter:adapter.clone(),port,password,verified,stop:Some(stop)}))
    }
}
static RELAY:OnceLock<Mutex<Weak<Relay>>>=OnceLock::new();
fn relay(adapter:&Adapter)->R<Arc<Relay>>{
    let mut cache=RELAY.get_or_init(||Mutex::new(Weak::new())).lock().map_err(|_|"Transport Wi-Fi không sẵn sàng".to_owned())?;
    if let Some(r)=cache.upgrade(){if r.adapter==*adapter{return Ok(r)}}
    let r=Relay::start(adapter)?;*cache=Arc::downgrade(&r);Ok(r)
}
pub struct Managed { client:Client, _relay:Option<Arc<Relay>>, external:bool }
impl Managed{pub(crate) fn policy_proxy(client:Client)->Self{Self{client,_relay:None,external:true}}}
impl Managed{
    pub fn verified_dials(&self)->Option<u64>{self._relay.as_ref().map(|r|r.verified.load(Ordering::Relaxed))}
    pub fn evidence(&self,before:Option<u64>)->R<serde_json::Value>{
        match (before,self.verified_dials()){
            (Some(a),Some(b)) if b>a=>Ok(serde_json::json!({"route":"wifi_ipv4","verified_new_tcp_dials":b-a,"interface_readback":"MATCH","source_ipv4":"MATCH","tls_verified":true})),
            (None,None) if self.external=>Ok(serde_json::json!({"route":"approved_proxy","interface_readback":"UNVERIFIED_EXTERNAL_PROXY","tls_verified":true})),
            (None,None)=>Ok(serde_json::json!({"route":"system_default","verified_new_tcp_dials":null,"interface_readback":"NOT_APPLICABLE","source_ipv4":"NOT_CHECKED","tls_verified":true})),
            _=>Err("Không có bằng chứng socket Wi-Fi mới đã xác minh".into())
        }
    }
}
impl Deref for Managed{type Target=Client;fn deref(&self)->&Client{&self.client}}
pub fn build(builder:ClientBuilder,route:&Route)->R<Managed>{build_inner(builder,route,true).map_err(|e|{event("ROUTE","CLIENT_BUILD_FAILED",None,None);route_error(e)})}
// A manual/CLI check gets an isolated relay counter so unrelated background
// traffic can never count as proof of its own socket.
pub(crate) fn build_pac_direct(builder:ClientBuilder,route:&Route)->R<Managed>{
    match route{Route::SystemDefault=>build_inner(builder.no_proxy(),route,false),Route::Wifi(_)=>build_inner(builder,route,false),_=>Err("Invalid direct policy route".into())}
}
pub fn build_probe(builder:ClientBuilder,route:&Route)->R<Managed>{build_inner(builder,route,false).map_err(|e|{event("ROUTE","CLIENT_BUILD_FAILED",None,None);route_error(e)})}
fn build_inner(builder:ClientBuilder,route:&Route,share:bool)->R<Managed>{
    let (builder,relay)=match route{
        Route::SystemDefault=>(builder,None),
        Route::ApprovedProxy(url)=>{let validated=parse_proxy(url).ok_or("Proxy không phải loopback hợp lệ")?;let proxy=reqwest::Proxy::https(validated.as_str()).map_err(|_|"Proxy không hợp lệ".to_owned())?;(builder.no_proxy().proxy(proxy),None)},
        Route::Wifi(a)=>{
            let r=if share{relay(a)?}else{Relay::start(a)?};
            let proxy=reqwest::Proxy::https(format!("http://127.0.0.1:{}",r.port)).map_err(|_|"Không tạo được transport Wi-Fi".to_owned())?.basic_auth("pfd",&r.password);
            (builder.no_proxy().proxy(proxy),Some(r))
        }
    };
    let client=builder.build().map_err(|_|"Không tạo được HTTP client".to_owned())?;
    Ok(Managed{client,_relay:relay,external:matches!(route,Route::ApprovedProxy(_))})
}
#[cfg(test)]
mod tests{
    use super::*;
    fn iface(kind:u32,ips:&[Ipv4Addr])->Interface{Interface{index:7,identity:"synthetic".into(),kind,ips:ips.to_vec()}}
    #[test]fn dual_only_and_no_guess(){
        let wifi=iface(71,&[Ipv4Addr::new(192,168,1,23)]);
        let eth=iface(6,&[Ipv4Addr::new(10,1,2,3)]);
        assert_eq!(choose(false,&[wifi.clone(),eth.clone()]).unwrap(),Route::SystemDefault);
        assert!(matches!(choose(true,&[wifi.clone()]).unwrap(),Route::Wifi(_)));
        assert!(choose(true,&[eth.clone()]).is_err());
        assert!(matches!(choose(true,&[wifi.clone(),eth.clone()]).unwrap(),Route::Wifi(_)));
        assert!(choose(true,&[wifi.clone(),wifi,eth.clone()]).is_err());
        assert!(choose(true,&[iface(71,&[]),eth.clone()]).is_err());
        assert!(choose(true,&[iface(71,&[Ipv4Addr::new(192,168,1,1),Ipv4Addr::new(192,168,1,2)]),eth]).is_err());
    }
    #[test]fn automatic_pref_migrates_without_launcher(){
        use serde_json::json;
        assert_eq!(decode_options(&json!({})),1);
        assert_eq!(decode_options(&json!({"prefer_wifi":true,"mode":"proxy","fallback_when_wifi_absent":false})),1);
        assert_eq!(decode_options(&json!({"auto_route":true,"fallback_when_wifi_absent":true})),1);
        assert_eq!(decode_options(&json!({"prefer_wifi":false})),0);
        assert_eq!(decode_options(&json!({"auto_route":false,"prefer_wifi":true})),0);
    }
    #[test]fn wifi_mode_never_selects_unbound_proxy_with_ethernet(){
        let wifi=iface(71,&[Ipv4Addr::new(192,168,1,5)]);
        let eth=iface(6,&[Ipv4Addr::new(10,1,2,3)]);
        assert!(native_proxy_allowed_for(true,&[wifi.clone(),eth.clone()]).unwrap_err().contains("WIFI_PROXY_UNBOUND"));
        assert!(native_proxy_allowed_for(true,&[eth.clone()]).is_err());
        assert!(native_proxy_allowed_for(true,&[]).is_err());
        assert!(native_proxy_allowed_for(true,&[wifi.clone()]).is_ok());
        assert!(native_proxy_allowed_for(false,&[wifi,eth]).is_ok());
        assert!(record("GATEWAY_ROUTE","WIFI_PROXY_UNBOUND",None,None).is_some());
    }
    #[test]fn diagnostic_schema_and_closed_vocabulary(){
        for (stage,code,group) in [("ADAPTER","WIFI_UP","ADAPTER"),("ROUTE","WIFI_DIRECT_SELECTED","ROUTE"),("POLICY","WINDOWS_PAC_CONFIGURED","POLICY"),("PROXY","LOOPBACK_PROXY_SELECTED","PROXY"),("GATEWAY_TCP","DNS_ALLOWED_IPV4_COUNT","DNS"),("GATEWAY_TCP","WIFI_INTERFACE_AND_SOURCE_MATCH","TCP"),("GITHUB_API","TLS_VERIFIED_HTTP_RESPONSE","TLS"),("GATEWAY","BUSINESS_RESPONSE_OK","GATEWAY"),("FIREBASE_AUTH","HTTP_RESPONSE","FIREBASE"),("GITHUB_API","HTTP_RESPONSE","GITHUB"),("ROUTE","DIRECT_WIFI_ROUTE_SELECTED","ROUTE"),("ROUTE","FALLBACK_TO_DEFAULT_ROUTE","ROUTE"),("GATEWAY_TCP","WIFI_INTERFACE_BOUND","TCP"),("GATEWAY_TCP","DNS_RESOLVED","DNS"),("GITHUB_PROBE","WIFI_ROUTE_VERIFIED","GITHUB"),("GITHUB_API","TLS_HANDSHAKE_OK","TLS"),("GITHUB_API","PROXY_AUTH_REQUIRED","PROXY"),("GITHUB_API","PROXY_AUTH_NEGOTIATED","PROXY"),("FIREBASE_AUTH","FIREBASE_AUTH_VERIFIED","FIREBASE"),("FIREBASE_RTDB","FIREBASE_RTDB_READ_VERIFIED","FIREBASE"),("GATEWAY","TLS_CERTIFICATE_ERROR","TLS")]{
            let bytes=record(stage,code,Some(1),Some(12)).unwrap();let v:serde_json::Value=serde_json::from_slice(&bytes).unwrap();
            assert_eq!(v["group"],group);assert_eq!(v["stage"],stage);assert_eq!(v["code"],code);
            assert_eq!(v.as_object().unwrap().len(),7);
        }
        for bad in ["https://example.invalid/?token=synthetic","192.0.2.1","password=synthetic","REPORT_1234"]{assert!(record("GATEWAY",bad,None,None).is_none());assert!(record(bad,"HTTP_RESPONSE",None,None).is_none());}
    }
    #[cfg(windows)]
    #[test]fn diagnostic_rotation_exact_limit(){
        let d=tempfile::tempdir().unwrap();let p=d.path();let a=p.join("network-current.jsonl");let b=p.join("network-previous.jsonl");
        let bytes=record("GATEWAY","HTTP_RESPONSE",Some(200),Some(10)).unwrap();
        std::fs::write(&a,vec![b'x';LOG_SEGMENT as usize-1]).unwrap();
        std::fs::write(&b,vec![b'y';17]).unwrap();
        append_record(p,&bytes).unwrap();
        assert_eq!(std::fs::metadata(&b).unwrap().len(),LOG_SEGMENT-1);
        assert_eq!(std::fs::read(&a).unwrap(),bytes);
        assert!(std::fs::metadata(&a).unwrap().len()+std::fs::metadata(&b).unwrap().len()<=2*LOG_SEGMENT);
        std::fs::write(&a,vec![b'z';LOG_SEGMENT as usize]).unwrap();append_record(p,&bytes).unwrap();
        assert_eq!(std::fs::metadata(&b).unwrap().len(),LOG_SEGMENT);assert_eq!(std::fs::read(&a).unwrap(),bytes);
        assert_eq!(std::fs::read_dir(p).unwrap().filter_map(Result::ok).filter(|e|e.path().extension().and_then(|x|x.to_str())==Some("jsonl")).count(),2);
    }
    #[test]fn route_errors_keep_business_offline_contract(){
        for code in ["WIFI_UNAVAILABLE","PROXY_POLICY","PROXY_NOT_CONFIGURED","ADAPTER_ENUM_FAILED"]{let e=route_error(code.into());assert!(e.starts_with("NETWORK_UNAVAILABLE: "));assert!(e.ends_with(code));}
    }
    #[test]fn approved_proxy_is_strict_loopback(){
        assert_eq!(parse_proxy("http://127.0.0.1:12345").as_deref(),Some("http://127.0.0.1:12345"));
        for x in ["http://localhost:12345","https://127.0.0.1:12345","http://127.0.0.1:12345/path","http://127.0.0.1:12345?x=y","http://user:pass@127.0.0.1:12345","http://10.0.0.1:12345","http://127.0.0.1","http://127.0.0.1:0"]{assert!(parse_proxy(x).is_none(),"invalid proxy accepted");}
    }
    #[test]fn scoped_connect_and_auth(){
        let h=|target:&str,auth:&str|format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Authorization: {auth}\r\n\r\n");
        assert_eq!(parse_connect(h("script.google.com:443","Basic synthetic").as_bytes(),"Basic synthetic").as_deref(),Some("script.google.com"));
        for target in ["script.google.com:80","other.invalid:443","127.0.0.1:443","script.google.com.evil.invalid:443","script.google.com:443/x"]{
            assert!(parse_connect(h(target,"Basic synthetic").as_bytes(),"Basic synthetic").is_none());
        }
        assert!(parse_connect(h("script.google.com:443","Basic wrong").as_bytes(),"Basic synthetic").is_none());
        assert!(parse_connect(b"GET https://script.google.com HTTP/1.1\r\n\r\n","Basic synthetic").is_none());
        assert!(!destination(Ipv4Addr::new(127,0,0,1)));
        assert!(!destination(Ipv4Addr::new(10,0,0,1)));
        assert!(!destination(Ipv4Addr::new(100,64,0,1)));
        assert!(destination(Ipv4Addr::new(8,8,8,8)));
    }

    #[test]fn reqwest_connect_auth_contract(){
        use std::io::{Read,Write};
        let listener=std::net::TcpListener::bind((Ipv4Addr::LOCALHOST,0)).unwrap();
        let addr=listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let worker=std::thread::spawn(move||{
            let deadline=Instant::now()+Duration::from_secs(5);
            let mut stream=loop{
                match listener.accept(){
                    Ok((s,_))=>break s,
                    Err(e) if e.kind()==io::ErrorKind::WouldBlock&&Instant::now()<deadline=>std::thread::sleep(Duration::from_millis(10)),
                    Err(e)=>panic!("CONNECT test listener: {e}"),
                }
            };
            stream.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
            let mut header=Vec::new();
            while header.len()<8192{
                let mut b=[0u8];stream.read_exact(&mut b).unwrap();header.push(b[0]);
                if header.ends_with(b"\r\n\r\n"){break}
            }
            let auth=format!("Basic {}",base64::engine::general_purpose::STANDARD.encode("pfd:synthetic-only"));
            assert_eq!(parse_connect(&header,&auth).as_deref(),Some("script.google.com"));
            stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let c=Client::builder().no_proxy().proxy(reqwest::Proxy::https(format!("http://{addr}")).unwrap().basic_auth("pfd","synthetic-only"))
            .connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(6)).build().unwrap();
        assert!(c.get("https://script.google.com").send().is_err());
        worker.join().unwrap();
    }
    #[cfg(windows)]
    #[test]fn windows_adapter_enumeration_and_socket_option(){
        let adapters=interfaces().expect("Windows SDK adapter enumeration");
        if let Some(a)=adapters.iter().find(|a|a.index!=0&&!a.ips.is_empty()){
            let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async{
                let s=tokio::net::TcpSocket::new_v4().unwrap();
                let a=Adapter{index:a.index,identity:a.identity.clone(),ip:a.ips[0]};
                set_interface(&s,&a).expect("IP_UNICAST_IF set/readback");
                s.bind(SocketAddr::V4(SocketAddrV4::new(a.ip,0))).expect("bind source address");
            });
        }else{eprintln!("No active IPv4 adapter in CI; physical socket test NOT RUN")}
    }
}
