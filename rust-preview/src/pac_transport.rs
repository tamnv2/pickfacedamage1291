//! Per-request policy transport. Resolve actual HTTPS URL, including redirects,
//! before choosing a client. No system modification or policy-bypassing retry.
use crate::network::{self,Route,Managed,Interface};
use reqwest::{Url,Method,IntoUrl,blocking::{Client as Http,Request,RequestBuilder,Response as HttpResponse,Body}};
use std::{sync::{Mutex,Arc},time::{Duration,Instant}};
use sha2::{Digest,Sha256};
type R<T>=Result<T,String>;
/// Streaming response from either TLS-validated reqwest or WinHTTP. Native
/// handles are owned until the caller finishes reading; no unbounded buffering.
pub enum Response{Http(HttpResponse),#[cfg(windows)] Native(crate::proxy_http::NativeResponse)}
impl Response{
    pub fn status(&self)->reqwest::StatusCode{match self{Self::Http(r)=>r.status(),#[cfg(windows)] Self::Native(r)=>r.status}}
    pub fn headers(&self)->&reqwest::header::HeaderMap{match self{Self::Http(r)=>r.headers(),#[cfg(windows)] Self::Native(r)=>&r.headers}}
    pub fn content_length(&self)->Option<u64>{match self{Self::Http(r)=>r.content_length(),#[cfg(windows)] Self::Native(r)=>r.headers.get("content-length").and_then(|v|v.to_str().ok()).and_then(|v|v.parse().ok())}}
    pub fn bytes(self)->R<Vec<u8>>{use std::io::Read;let mut out=Vec::new();self.take(80*1024*1024+1).read_to_end(&mut out).map_err(|_|"Không đọc được HTTPS response")?;if out.len()>80*1024*1024{return Err("HTTPS response exceeds limit".into())}Ok(out)}
    pub fn text(self)->R<String>{let bytes=self.bytes()?;Ok(String::from_utf8_lossy(&bytes).into_owned())}
    pub fn json<T:serde::de::DeserializeOwned>(self)->R<T>{serde_json::from_slice(&self.bytes()?).map_err(|_|"HTTPS JSON invalid".into())}
}
impl std::io::Read for Response{
    fn read(&mut self,b:&mut [u8])->std::io::Result<usize>{match self{Self::Http(r)=>std::io::Read::read(r,b),#[cfg(windows)] Self::Native(r)=>std::io::Read::read(r,b)}}
}
#[derive(Clone,PartialEq,Eq)]
enum Decision{Direct,Proxy(String)}
fn proxy_uri(host:&str,port:u16,scheme:&str)->R<String>{
    if port==0||host.is_empty()||host.len()>253||host.chars().any(|c|c.is_whitespace()||matches!(c,'/'|'@'|'?'|'#'|'\\'|';')){return Err("PAC proxy invalid".into())}
    let host=if host.contains(':')&&!host.starts_with('['){format!("[{host}]")}else{host.to_owned()};
    let u=Url::parse(&format!("{scheme}://{host}:{port}")).map_err(|_|"PAC proxy invalid")?;
    if u.host_str().is_none()||!u.username().is_empty()||u.password().is_some()||u.path()!="/"||u.query().is_some()||u.fragment().is_some(){return Err("PAC proxy invalid".into())}
    Ok(u.to_string())
}
fn stage(u:&Url)->(&'static str,&'static str,&'static str){
    match u.host_str(){
        Some("script.google.com"|"script.googleusercontent.com")=>("GATEWAY_PAC","GATEWAY_ROUTE","GATEWAY"),
        Some("securetoken.googleapis.com"|"identitytoolkit.googleapis.com")=>("FIREBASE_PAC","FIREBASE_ROUTE","FIREBASE_AUTH"),
        Some("pickface-damage-1291-default-rtdb.asia-southeast1.firebasedatabase.app")=>("FIREBASE_PAC","FIREBASE_ROUTE","FIREBASE_RTDB"),
        _=>("GITHUB_PAC","GITHUB_ROUTE","GITHUB_API")
    }
}
fn permitted(u:&Url)->bool{u.scheme()=="https"&&u.host_str().is_some_and(network::allowed)&&u.port().is_none()&&u.username().is_empty()&&u.password().is_none()&&u.fragment().is_none()}
fn redirect_ok(old:&Url,new:&Url)->bool{
    permitted(new)&&stage(old).1==stage(new).1&&matches!(stage(old).1,"GATEWAY_ROUTE"|"GITHUB_ROUTE")
}
#[cfg(windows)]
mod os{
    use super::*;
    use std::{ffi::c_void,ptr::{null,null_mut},sync::{OnceLock,atomic::{AtomicUsize,Ordering}},collections::BTreeMap};
    type HandleRaw=*mut c_void;
    #[repr(C)] struct Ie{auto:i32,pac:*mut u16,proxy:*mut u16,bypass:*mut u16}
    #[repr(C)] struct Info{access:u32,proxy:*mut u16,bypass:*mut u16}
    #[repr(C)] struct Options{flags:u32,detect:u32,pac:*const u16,reserved:*mut c_void,reserved_number:u32,auto_logon:i32}
    #[repr(C)] struct Entry{proxy:i32,bypass:i32,scheme:i32,host:*mut u16,port:u16}
    #[repr(C)] struct ResultList{count:u32,entries:*mut Entry}
    type Callback=unsafe extern "system" fn(HandleRaw,usize,u32,*mut c_void,u32);
    #[link(name="winhttp")]extern "system"{
        fn WinHttpGetIEProxyConfigForCurrentUser(config:*mut Ie)->i32;
        fn WinHttpGetDefaultProxyConfiguration(config:*mut Info)->i32;
        fn WinHttpOpen(agent:*const u16,access:u32,proxy:*const u16,bypass:*const u16,flags:u32)->HandleRaw;
        fn WinHttpSetStatusCallback(h:HandleRaw,cb:Option<Callback>,flags:u32,reserved:usize)->usize;
        fn WinHttpCreateProxyResolver(h:HandleRaw,resolver:*mut HandleRaw)->u32;
        fn WinHttpGetProxyForUrlEx(h:HandleRaw,url:*const u16,options:*mut Options,context:usize)->u32;
        fn WinHttpGetProxyResult(h:HandleRaw,result:*mut ResultList)->u32;
        fn WinHttpFreeProxyResult(result:*mut ResultList);
        fn WinHttpCloseHandle(h:HandleRaw)->i32;
    }
    #[link(name="kernel32")]extern "system"{fn GlobalFree(p:*mut c_void)->*mut c_void;}
    struct Handle(HandleRaw);impl Drop for Handle{fn drop(&mut self){if !self.0.is_null(){unsafe{WinHttpCloseHandle(self.0);}}}}
    impl Drop for Ie{fn drop(&mut self){for p in [self.pac,self.proxy,self.bypass]{if !p.is_null(){unsafe{GlobalFree(p.cast());}}}}}
    impl Drop for Info{fn drop(&mut self){for p in [self.proxy,self.bypass]{if !p.is_null(){unsafe{GlobalFree(p.cast());}}}}}
    struct List(ResultList);impl Drop for List{fn drop(&mut self){unsafe{WinHttpFreeProxyResult(&mut self.0);}}}
    // Callback context is an integer key, never a borrowed pointer. Removal on
    // timeout makes late callbacks harmless and bounds memory.
    type Completion=Result<(),u32>;
    static WAIT:OnceLock<Mutex<BTreeMap<usize,std::sync::mpsc::SyncSender<Completion>>>>=OnceLock::new();
    static ID:AtomicUsize=AtomicUsize::new(1);
    use windows_sys::Win32::Networking::WinHttp::{WINHTTP_ASYNC_RESULT,WINHTTP_CALLBACK_STATUS_GETPROXYFORURL_COMPLETE,WINHTTP_CALLBACK_STATUS_REQUEST_ERROR};
    fn waiters()->&'static Mutex<BTreeMap<usize,std::sync::mpsc::SyncSender<Completion>>>{WAIT.get_or_init(||Mutex::new(BTreeMap::new()))}
    fn callback_result(status:u32,info:*mut c_void,len:u32)->Option<Completion>{
        match status{
            WINHTTP_CALLBACK_STATUS_GETPROXYFORURL_COMPLETE=>Some(Ok(())),
            WINHTTP_CALLBACK_STATUS_REQUEST_ERROR=>{
                if info.is_null()||len<(std::mem::size_of::<WINHTTP_ASYNC_RESULT>() as u32){return Some(Err(0))}
                let error=unsafe{std::ptr::read_unaligned(info.cast::<WINHTTP_ASYNC_RESULT>())}.dwError;
                Some(Err(error))
            }
            _=>None
        }
    }
    unsafe extern "system" fn callback(_:HandleRaw,id:usize,status:u32,info:*mut c_void,len:u32){
        if let Some(result)=callback_result(status,info,len){if let Ok(mut m)=waiters().lock(){if let Some(tx)=m.remove(&id){let _=tx.try_send(result);}}}
    }
    fn os_error()->u32{std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32}
    fn native_error(stage:&'static str,code:&'static str,n:u32)->String{
        network::event(stage,code,Some(n),None);
        format!("PAC resolution unavailable (Windows error {n})")
    }
    fn transient(n:u32)->bool{matches!(n,12002|12029|12030|12167)}
    #[test]fn pac_callback_and_retry_are_bounded(){
        let mut result=WINHTTP_ASYNC_RESULT{dwResult:0,dwError:12167};
        assert_eq!(callback_result(WINHTTP_CALLBACK_STATUS_REQUEST_ERROR,(&mut result as *mut WINHTTP_ASYNC_RESULT).cast(),std::mem::size_of::<WINHTTP_ASYNC_RESULT>() as u32),Some(Err(12167)));
        assert_eq!(callback_result(WINHTTP_CALLBACK_STATUS_REQUEST_ERROR,null_mut(),0),Some(Err(0)));
        assert_eq!(callback_result(WINHTTP_CALLBACK_STATUS_GETPROXYFORURL_COMPLETE,null_mut(),0),Some(Ok(())));
        assert!(transient(12167));assert!(!transient(12166));assert!(!transient(0));assert!(!transient(12015));
    }
    fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(std::iter::once(0)).collect()}
    fn string(p:*const u16)->R<String>{
        if p.is_null(){return Ok(String::new())}
        let mut n=0usize;while n<32768&&unsafe{*p.add(n)}!=0{n+=1}
        if n==32768{return Err("PAC configuration too long".into())}
        String::from_utf16(unsafe{std::slice::from_raw_parts(p,n)}).map_err(|_|"PAC configuration invalid".into())
    }
    pub(super) struct Config{ie:Ie,http:Info,pub key:[u8;32]}
    pub(super) fn config()->R<Config>{
        // A launcher/environment override is not assumed to be IT policy.
        if ["HTTPS_PROXY","HTTP_PROXY","ALL_PROXY","https_proxy","http_proxy","all_proxy"].iter().any(|k|std::env::var_os(k).is_some_and(|v|!v.is_empty())){network::event("POLICY","ENV_PROXY_PRESENT",None,None);return Err("Proxy môi trường chưa được xác minh".into())}
        read_config()
    }
    // Read-only inspection for launcher diagnostics. Runtime config() above
    // still refuses environment overrides. This function never selects a route.
    pub(super) fn read_config()->R<Config>{
        let mut ie=Ie{auto:0,pac:null_mut(),proxy:null_mut(),bypass:null_mut()};
        let mut http=Info{access:0,proxy:null_mut(),bypass:null_mut()};
        if unsafe{WinHttpGetIEProxyConfigForCurrentUser(&mut ie)}==0||unsafe{WinHttpGetDefaultProxyConfiguration(&mut http)}==0{network::event("POLICY","WINDOWS_PROXY_UNKNOWN",None,None);return Err("Không đọc được cấu hình proxy Windows".into())}
        let mut h=Sha256::new();h.update(ie.auto.to_le_bytes());h.update(http.access.to_le_bytes());
        for p in [ie.pac,ie.proxy,ie.bypass,http.proxy,http.bypass]{let s=string(p)?;h.update((s.len() as u64).to_le_bytes());h.update(s.as_bytes());}
        network::event("POLICY","WINDOWS_AUTO_DETECT",Some((ie.auto!=0) as u32),None);
        network::event("POLICY","WINDOWS_PAC_CONFIGURED",Some((!ie.pac.is_null()) as u32),None);
        network::event("POLICY","WINDOWS_EXPLICIT_PROXY",Some((!ie.proxy.is_null()) as u32),None);
        network::event("POLICY","WINHTTP_PROXY_ACCESS_TYPE",Some(http.access),None);
        network::event("POLICY",if ie.auto!=0||!ie.pac.is_null()||!ie.proxy.is_null()||http.access!=1{"WINDOWS_PROXY_OR_PAC"}else{"DIRECT_POLICY_CLEAR"},None,None);
        Ok(Config{ie,http,key:h.finalize().into()})
    }
    fn proxy_scheme(s:i32)->R<&'static str>{use windows_sys::Win32::Networking::WinHttp::{WINHTTP_INTERNET_SCHEME_HTTP,WINHTTP_INTERNET_SCHEME_HTTPS};match s{WINHTTP_INTERNET_SCHEME_HTTP=>Ok("http"),WINHTTP_INTERNET_SCHEME_HTTPS=>Ok("https"),_=>Err("Unsupported PAC proxy scheme".into())}}
    fn static_proxy(raw:&str)->R<Decision>{
        // Only unambiguous HTTPS proxy configuration. Never infer DIRECT from
        // unsupported static lists or bypass syntax.
        let p=raw.trim();
        let target=if p.contains('='){p.split(';').find_map(|v|v.trim().strip_prefix("https=")).ok_or("No HTTPS proxy")?}else{p};
        let (host,port)=target.rsplit_once(':').ok_or("Proxy port missing")?;
        Ok(Decision::Proxy(proxy_uri(host,port.parse().map_err(|_|"Proxy port invalid")?,"http")?))
    }
    #[test]fn winhttp_sdk_proxy_schemes(){use windows_sys::Win32::Networking::WinHttp::*;assert_eq!(proxy_scheme(WINHTTP_INTERNET_SCHEME_HTTP).unwrap(),"http");assert_eq!(proxy_scheme(WINHTTP_INTERNET_SCHEME_HTTPS).unwrap(),"https");assert!(proxy_scheme(WINHTTP_INTERNET_SCHEME_FTP).is_err());assert!(proxy_scheme(WINHTTP_INTERNET_SCHEME_SOCKS).is_err());}
    pub(super) fn resolve(c:&Config,u:&Url)->R<Decision>{
        let ie=&c.ie;let http=&c.http;let static_ie=string(ie.proxy)?;let static_http=string(http.proxy)?;
        let has_pac=ie.auto!=0||!ie.pac.is_null();
        if !has_pac{
            if !string(ie.bypass)?.is_empty()||!string(http.bypass)?.is_empty(){return Err("Static bypass requires Windows policy evaluation".into())}
            if !static_ie.is_empty()&&!static_http.is_empty()&&static_ie!=static_http{return Err("Conflicting proxy configuration".into())}
            if !static_ie.is_empty(){return static_proxy(&static_ie)}
            if !static_http.is_empty(){return static_proxy(&static_http)}
            if http.access==1{return Ok(Decision::Direct)}
            return Err("Unknown WinHTTP policy".into())
        }
        let (pac_stage,_,_)=stage(u);
        if !static_ie.is_empty()||!static_http.is_empty()||http.access!=1{
            network::event(pac_stage,"PAC_POLICY_CONFLICT",Some(http.access),None);
            return Err("Combined static/PAC policy requires explicit evaluation".into())
        }
        // Retrying resolution is not replaying an HTTP request. Re-read policy
        // and adapter generation before one retry; never switch to DIRECT.
        let adapters=network::adapter_route()?.0;
        match resolve_async(ie,u){
            Err(n) if transient(n)=>{
                std::thread::sleep(Duration::from_millis(250));
                let fresh=config()?;
                if fresh.key!=c.key||network::adapter_route()?.0!=adapters{return Err("PAC policy or network changed during resolution".into())}
                network::event(pac_stage,"PAC_RESOLUTION_RETRY",Some(n),None);
                resolve_async(&fresh.ie,u).map_err(|e|format!("PAC resolution unavailable (Windows error {e})"))
            }
            Err(n)=>Err(format!("PAC resolution unavailable (Windows error {n})")),
            Ok(d)=>Ok(d)
        }
    }
    fn resolve_async(ie:&Ie,u:&Url)->Result<Decision,u32>{
        let (pac_stage,_,_)=stage(u);
        let fail=|code,n|{let _=native_error(pac_stage,code,n);n};
        let agent=wide("PickfaceDamage1291-Rust");let session=Handle(unsafe{WinHttpOpen(agent.as_ptr(),1,null(),null(),0x10000000)});
        if session.0.is_null(){return Err(fail("PAC_SESSION_ERROR",os_error()))}
        if unsafe{WinHttpSetStatusCallback(session.0,Some(callback),WINHTTP_CALLBACK_STATUS_GETPROXYFORURL_COMPLETE|WINHTTP_CALLBACK_STATUS_REQUEST_ERROR,0)}==usize::MAX{return Err(fail("PAC_CALLBACK_ERROR",os_error()))}
        let mut raw=null_mut();let rc=unsafe{WinHttpCreateProxyResolver(session.0,&mut raw)};if rc!=0{return Err(fail("PAC_RESOLVER_ERROR",rc))}
        let resolver=Handle(raw);
        let mut opts=Options{flags:0,detect:0,pac:ie.pac,reserved:null_mut(),reserved_number:0,auto_logon:0};
        if !ie.pac.is_null(){opts.flags|=2;}if ie.auto!=0{opts.flags|=1;opts.detect=3;}
        let url=wide(u.as_str());let id=ID.fetch_add(1,Ordering::Relaxed);let (tx,rx)=std::sync::mpsc::sync_channel(1);
        waiters().lock().map_err(|_|fail("PAC_CALLBACK_ERROR",0))?.insert(id,tx);
        let rc=unsafe{WinHttpGetProxyForUrlEx(resolver.0,url.as_ptr(),&mut opts,id)};
        let result=if rc==997{rx.recv_timeout(Duration::from_secs(10)).map_err(|_|fail("PAC_CALLBACK_TIMEOUT",0)).and_then(|v|v.map_err(|n|fail("PAC_ASYNC_ERROR",n)))}else{Err(fail("PAC_START_ERROR",rc))};
        if let Ok(mut m)=waiters().lock(){m.remove(&id);}
        result?;
        let mut result=List(ResultList{count:0,entries:null_mut()});
        let rc=unsafe{WinHttpGetProxyResult(resolver.0,&mut result.0)};
        if rc!=0||result.0.count==0||result.0.entries.is_null(){return Err(fail("PAC_RESULT_ERROR",rc))}
        // Honor FIRST ordered result only. Never try DIRECT after proxy error.
        let x=unsafe{&*result.0.entries};
        if x.proxy==0{return Ok(Decision::Direct)}
        let scheme=proxy_scheme(x.scheme).map_err(|_|fail("PAC_RESULT_UNKNOWN",0))?;
        let host=string(x.host).map_err(|_|fail("PAC_RESULT_UNKNOWN",0))?;
        Ok(Decision::Proxy(proxy_uri(&host,x.port,scheme).map_err(|_|fail("PAC_RESULT_UNKNOWN",0))?))
    }
}
#[cfg(not(windows))]
mod os{
    use super::*;pub(super) struct Config{pub key:[u8;32]}
    pub(super) fn config()->R<Config>{Err("Windows PAC required".into())}
    pub(super) fn read_config()->R<Config>{Err("Windows PAC required".into())}
    pub(super) fn resolve(_:&Config,_:&Url)->R<Decision>{Err("Windows PAC required".into())}
}
// The Switch v1.1.4 upstream is DIRECT, not an implementation of a PAC
// proxy. Only a read-only diagnostic may consider it, after the exact URL's
// first Windows policy result is DIRECT and Wi-Fi is present. Never use this
// function to authorize business clients or bypass a mandatory proxy.
pub(crate) fn diagnostic_direct_allowed(u:&Url)->R<bool>{
    if !permitted(u)||!network::preferred(){return Err("DIAGNOSTIC_SCOPE_OR_MODE".into())}
    let (before,wifi)=network::adapter_route()?;
    if !matches!(wifi,Some(Route::Wifi(_))){return Err("WIFI_UNAVAILABLE".into())}
    let cfg=os::read_config()?;
    let decision=os::resolve(&cfg,u)?;
    let (after,current)=network::adapter_route()?;
    let current_cfg=os::read_config()?;
    if before!=after||wifi!=current||cfg.key!=current_cfg.key{return Err("DIAGNOSTIC_POLICY_CHANGED".into())}
    Ok(matches!(decision,Decision::Direct))
}
#[derive(Clone,PartialEq,Eq)]
enum Path{Direct(Route),Proxy(String)}
#[derive(Default)]
struct State{generation:Option<(Vec<Interface>,[u8;32],bool)>,cache:Vec<([u8;32],Instant,R<Decision>)>,clients:Vec<(Path,Arc<Managed>)>,#[cfg(windows)] native:Vec<(String,Arc<crate::proxy_http::Session>)>}
pub struct Client{factory:Http,state:Mutex<State>,timeout:Duration,receipt:Mutex<serde_json::Value>}
impl Client{
    pub fn new(timeout:Duration)->R<Self>{
        let factory=Http::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().map_err(|_|"Không tạo được request builder")?;
        Ok(Self{factory,state:Mutex::new(State::default()),timeout,receipt:Mutex::new(serde_json::Value::Null)})
    }
    pub fn get(&self,u:impl IntoUrl)->Builder<'_>{self.request(Method::GET,u)}
    pub fn post(&self,u:impl IntoUrl)->Builder<'_>{self.request(Method::POST,u)}
    pub fn put(&self,u:impl IntoUrl)->Builder<'_>{self.request(Method::PUT,u)}
    fn request(&self,m:Method,u:impl IntoUrl)->Builder<'_>{Builder{owner:self,inner:self.factory.request(m,u),upload:None}}
    pub fn evidence(&self)->serde_json::Value{self.receipt.lock().map(|v|v.clone()).unwrap_or_default()}
    fn select(&self,u:&Url,redirect:bool,fresh:bool)->R<(Path,Arc<Managed>)>{
        if !permitted(u){return Err("URL outside project transport scope".into())}
        let (pac,route,_)=stage(u);
        let result=(||->R<(Path,Arc<Managed>)>{
            let (adapters,wifi)=network::adapter_route()?;let cfg=os::config()?;
            let generation=(adapters,cfg.key,network::preferred());
            let key:[u8;32]=Sha256::digest(u.as_str().as_bytes()).into();
            let mut state=self.state.lock().map_err(|_|"PAC cache unavailable")?;
            if state.generation.as_ref()!=Some(&generation){state.cache.clear();state.clients.clear();#[cfg(windows)] state.native.clear();state.generation=Some(generation);}
            state.cache.retain(|(k,t,v)|(!fresh||*k!=key)&&t.elapsed()<Duration::from_secs(if v.is_ok(){30}else{5}));
            let decision=if let Some((_,_,d))=state.cache.iter().find(|(k,_,_)|*k==key){d.clone()}else{
                network::event(pac,"PAC_RESOLUTION_STARTED",None,None);let now=Instant::now();let d=os::resolve(&cfg,u);
                network::event(pac,if d.is_ok(){"PAC_RESOLUTION_SUCCESS"}else{"PAC_RESOLUTION_FAILED"},None,Some(now.elapsed().as_millis() as u64));
                if state.cache.len()>=128{state.cache.remove(0);}state.cache.push((key,Instant::now(),d.clone()));d
            }?;
            network::event(pac,match &decision{Decision::Direct=>"PAC_RESULT_DIRECT",Decision::Proxy(_)=>"PAC_RESULT_PROXY"},None,None);
            if redirect{network::event(pac,"PAC_REDIRECT_URL_RESOLVED",None,None);}
            // Recheck adapter generation after potentially slow PAC resolution.
            // Never convert missing Wi-Fi to SystemDefault while mode is on.
            let (_,current_wifi)=network::adapter_route()?;
            if wifi!=current_wifi{return Err("NETWORK_UNAVAILABLE: Card Wi-Fi thay đổi trong khi xác định PAC".into())}
            let path=match decision{
                Decision::Proxy(p)=>{network::guard_native_proxy(route)?;Path::Proxy(p)},
                Decision::Direct=>Path::Direct(current_wifi.unwrap_or(Route::SystemDefault))
            };
            let c=self.pooled(&mut state,&path)?;Ok((path,c))
        })();
        if let Err(e)=&result{if !e.contains("WIFI_PROXY_UNBOUND"){network::event(route,"PAC_ROUTE_UNAVAILABLE",None,None);}}
        result
    }
    fn pooled(&self,state:&mut State,path:&Path)->R<Arc<Managed>>{
        if let Some((_,c))=state.clients.iter().find(|(p,_)|p==path){return Ok(c.clone())}
        let b=Http::builder().user_agent("PickfaceDamage1291-Rust").no_proxy().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(8)).timeout(self.timeout).pool_idle_timeout(Duration::from_secs(45)).pool_max_idle_per_host(2);
        let managed=match path{Path::Direct(r)=>network::build_pac_direct(b,r)?,Path::Proxy(p)=>{
            let proxy=reqwest::Proxy::https(p.as_str()).map_err(|_|"PAC proxy unsupported")?;
            Managed::policy_proxy(b.proxy(proxy).build().map_err(|_|"PAC proxy client failed")?)
        }};
        let c=Arc::new(managed);if state.clients.len()>=4{state.clients.remove(0);}state.clients.push((path.clone(),c.clone()));Ok(c)
    }
    #[cfg(windows)]
    fn native_session(&self,proxy:&str)->R<Arc<crate::proxy_http::Session>>{
        let mut s=self.state.lock().map_err(|_|"Proxy pool unavailable")?;
        if let Some((_,v))=s.native.iter().find(|(p,_)|p==proxy){return Ok(v.clone())}
        let v=Arc::new(crate::proxy_http::Session::new(proxy,self.timeout)?);if s.native.len()>=4{s.native.remove(0);}s.native.push((proxy.to_owned(),v.clone()));Ok(v)
    }
    fn execute(&self,mut req:Request,mut upload:Option<(Vec<u8>,&crate::diagnostics::TransferGuard)>)->R<Response>{
        if let Ok(mut r)=self.receipt.lock(){*r=serde_json::Value::Null;}
        let mut hops=Vec::new();
        loop{
            let u=req.url().clone();let (_,route,service)=stage(&u);
            let (path,c)=self.select(&u,!hops.is_empty(),false)?;
            let start=Instant::now();let before=c.verified_dials();
            let mut actual=match &path{Path::Proxy(_)=>"pac_proxy",Path::Direct(Route::Wifi(_))=>"wifi_selected_unverified",_=>"system_default"};
            let code=match actual{"pac_proxy"=>"PAC_PROXY_ROUTE_SELECTED","wifi_selected_unverified"=>"DIRECT_WIFI_ROUTE_SELECTED",_=>"PAC_DIRECT_DEFAULT_SELECTED"};
            network::event(route,code,None,None);
            let method=req.method().clone();let accept=req.headers().get(reqwest::header::ACCEPT).cloned();
            let safe_read=method==Method::GET||method==Method::HEAD;
            // WinHTTP handles all PAC-selected proxy requests (including Auth
            // and report writes). Keep the origin write single-attempt except
            // the explicitly verified pre-origin CONNECT authentication challenge.
            #[cfg(windows)]
            let native=match &path{
                Path::Proxy(proxy)=>{
                    let first=self.native_session(proxy)?.send_request(&req,upload.as_ref().map(|(v,_)|v.as_slice()),service);
                    let r=match first{
                        Err(e) if redirect_connect_retry(&method,!hops.is_empty(),u.host_str(),&e)=>{
                            // Only a verified CONNECT failure, before the redirect GET reaches the origin.
                            // Never replay the original Gateway POST; recheck exact PAC proxy first.
                            std::thread::sleep(Duration::from_millis(250));
                            let (current,_)=self.select(&u,true,true)?;
                            if current!=path{return Err("NETWORK_UNAVAILABLE: PAC đã thay đổi; không gửi lại yêu cầu".into())}
                            network::event(service,"PROXY_CONNECT_RETRY",None,None);
                            self.native_session(proxy)?.send_request(&req,None,service)?
                        },
                        other=>other?
                    };
                    if let Some((bytes,guard))=upload.take(){guard.uploaded(bytes.len() as u64);}
                    Some(r)
                },_=>None
            };
            #[cfg(not(windows))] let native:Option<Response>=None;
            let response=if let Some(r)=native{r}else{
                if let Some((raw,guard))=upload.take(){let len=raw.len() as u64;*req.body_mut()=Some(Body::sized(guard.reader(raw),len));}
                match c.execute(req){
                Ok(r)=>Response::Http(r),
                Err(err)=>{
                    network::http_error(service,&err);
                    // Strict Wi-Fi preference: do not replay onto a default or alternate route.
                    return Err("NETWORK_UNAVAILABLE: HTTPS không phản hồi; không tự chuyển mạng".into())
                }
            }};
            let status=response.status().as_u16();network::http_status(service,response.status(),start);
            if status==407{return Err("PROXY_AUTH_REQUIRED: Proxy yêu cầu xác thực".into())}
            if actual=="wifi_selected_unverified"&&status!=407&&c.evidence(before).is_ok(){
                actual="wifi_ipv4";if response.status().is_success(){network::event(route,"WIFI_ROUTE_VERIFIED",None,Some(start.elapsed().as_millis() as u64));}
            }
            hops.push(serde_json::json!({"route":actual,"http_status":status,"tls_verified":status!=407}));
            if !matches!(status,301|302|303|307|308){
                if let Ok(mut r)=self.receipt.lock(){*r=receipt(&hops);}
                return Ok(response)
            }
            if hops.len()>=5{return Err("Redirect limit".into())}
            let next=response.headers().get(reqwest::header::LOCATION).and_then(|v|v.to_str().ok()).and_then(|v|u.join(v).ok()).ok_or("Redirect invalid")?;
            if !redirect_ok(&u,&next){return Err("Redirect outside service scope".into())}
            // Only read-only methods or the existing Apps Script POST->GET
            // response retrieval are allowed. No replays of streamed writes.
            let next_method=if safe_read{method}else if method==Method::POST&&route=="GATEWAY_ROUTE"&&matches!(status,302|303){Method::GET}else{return Err("Redirect requires unsafe replay; refused".into())};
            drop(response);let mut b=self.factory.request(next_method,next);
            if let Some(a)=accept{b=b.header(reqwest::header::ACCEPT,a);}
            req=b.build().map_err(|_|"Redirect request invalid")?;
        }
    }
}
fn redirect_connect_retry(method:&Method,redirect:bool,host:Option<&str>,error:&str)->bool{
    *method==Method::GET&&redirect&&host==Some("script.googleusercontent.com")&&matches!(error,"PROXY_CONNECT_TRANSIENT: 502"|"PROXY_CONNECT_TRANSIENT: 503"|"PROXY_CONNECT_TRANSIENT: 504")
}
fn receipt(hops:&[serde_json::Value])->serde_json::Value{
    let first=hops.first().and_then(|x|x["route"].as_str()).unwrap_or("unverified");
    let route=if hops.iter().all(|x|x["route"]==first){first}else{"mixed"};
    serde_json::json!({"route":route,"hops":hops,"tls_verified":!hops.is_empty()&&hops.iter().all(|x|x["tls_verified"]==true)})
}
pub struct Builder<'a>{owner:&'a Client,inner:RequestBuilder,upload:Option<(Vec<u8>,&'a crate::diagnostics::TransferGuard)>}
impl<'a> Builder<'a>{
    pub fn header(mut self,k:&str,v:impl AsRef<str>)->Self{self.inner=self.inner.header(k,v.as_ref());self}
    pub fn query<T:serde::Serialize+?Sized>(mut self,v:&T)->Self{self.inner=self.inner.query(v);self}
    pub fn json<T:serde::Serialize+?Sized>(mut self,v:&T)->Self{self.inner=self.inner.json(v);self}
    pub fn form<T:serde::Serialize+?Sized>(mut self,v:&T)->Self{self.inner=self.inner.form(v);self}
    pub fn body(mut self,v:Body)->Self{self.inner=self.inner.body(v);self}
    pub fn gateway_body(mut self,raw:Vec<u8>,guard:&'a crate::diagnostics::TransferGuard)->Self{self.upload=Some((raw,guard));self}
    pub fn send(self)->R<Response>{let req=self.inner.build().map_err(|_|"Invalid HTTPS request")?;self.owner.execute(req,self.upload)}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn route_scope_and_redirect(){
        let u=Url::parse("https://script.google.com/macros/s/test/exec").unwrap();
        assert!(redirect_ok(&u,&Url::parse("https://script.googleusercontent.com/macros/echo?test=1").unwrap()));
        assert!(!redirect_ok(&u,&Url::parse("https://api.github.com/repos/tamnv2/pickfacedamage1291").unwrap()));
        assert!(!permitted(&Url::parse("https://example.invalid").unwrap()));
        assert!(!permitted(&Url::parse("https://user:pass@script.google.com").unwrap()));
        assert!(proxy_uri("proxy.example.invalid",8080,"http").is_ok());assert!(proxy_uri("user@host",80,"http").is_err());assert!(proxy_uri("host/path",80,"http").is_err());
    }
    #[test]fn mixed_and_unverified_receipts(){use serde_json::json;let w=json!({"route":"wifi_ipv4","tls_verified":true});let p=json!({"route":"pac_proxy","tls_verified":true});assert_eq!(receipt(&[w.clone(),p])["route"],"mixed");assert_eq!(receipt(&[w])["route"],"wifi_ipv4");assert_eq!(receipt(&[json!({"route":"wifi_selected_unverified","tls_verified":false})])["tls_verified"],false);}
    #[test]fn retry_only_verified_gateway_redirect_connect_failure(){
        let host=Some("script.googleusercontent.com");
        for status in [502,503,504]{let e=format!("PROXY_CONNECT_TRANSIENT: {status}");assert!(redirect_connect_retry(&Method::GET,true,host,&e));assert!(!redirect_connect_retry(&Method::POST,true,host,&e));assert!(!redirect_connect_retry(&Method::PUT,true,host,&e));assert!(!redirect_connect_retry(&Method::GET,false,host,&e));assert!(!redirect_connect_retry(&Method::GET,true,Some("script.google.com"),&e));}
        for e in ["PROXY_AUTH_REQUIRED: 407","PROXY_CONNECT_FAILED: 403","NETWORK_UNAVAILABLE: ambiguous","Gateway HTTP 502"]{assert!(!redirect_connect_retry(&Method::GET,true,host,e));}
    }
    #[test]fn url_cache_not_host_only(){let a=Sha256::digest(b"https://script.google.com/a");let b=Sha256::digest(b"https://script.google.com/b");assert_ne!(a,b);}
}
