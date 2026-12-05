//! Optional, application-scoped routing for approved direct Internet traffic.
//! Reqwest 0.12 does not expose the connected socket. Keep its TLS and HTTP
//! contracts unchanged: an authenticated, HTTPS CONNECT-only loopback relay
//! supplies a verified Windows socket. No OS route, DNS, adapter or proxy changes.
use base64::Engine;
use reqwest::blocking::{Client, ClientBuilder};
use std::{
    io, net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    ops::Deref,
    sync::{Arc, Mutex, OnceLock, Weak, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::{Duration, Instant},
};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::{TcpListener,TcpStream}, sync::{oneshot,Semaphore}};

type R<T> = Result<T,String>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter { index:u32, identity:String, ip:Ipv4Addr }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route { SystemDefault, Wifi(Adapter) }
#[derive(Clone, Debug)]
struct Interface { index:u32, identity:String, kind:u32, ips:Vec<Ipv4Addr> }

fn usable(ip:Ipv4Addr)->bool{
    !ip.is_unspecified()&&!ip.is_loopback()&&!ip.is_link_local()&&!ip.is_multicast()&&!ip.is_broadcast()
}
fn choose(enabled:bool, interfaces:&[Interface])->R<Route>{
    if !enabled{return Ok(Route::SystemDefault)}
    let wifi:Vec<_>=interfaces.iter().filter(|a|a.kind==71).collect();
    if wifi.is_empty()||!interfaces.iter().any(|a|a.kind==6){return Ok(Route::SystemDefault)}
    if wifi.len()!=1{return Err("WIFI_AMBIGUOUS: Có nhiều card Wi-Fi đang hoạt động".into())}
    let a=wifi[0];
    if a.ips.is_empty(){return Err("WIFI_UNAVAILABLE: Wi-Fi chưa có IPv4 sử dụng được".into())}
    if a.ips.len()!=1||a.index==0||a.identity.is_empty(){return Err("WIFI_AMBIGUOUS: Không xác định duy nhất địa chỉ Wi-Fi".into())}
    Ok(Route::Wifi(Adapter{index:a.index,identity:a.identity.clone(),ip:a.ips[0]}))
}
#[cfg(windows)]
fn interfaces()->R<Vec<Interface>>{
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
        return Ok(output)
    }
    Err("ADAPTER_ENUM_FAILED: Danh sách card thay đổi liên tục".into())
}
#[cfg(not(windows))]
fn interfaces()->R<Vec<Interface>>{Err("Chọn card Wi-Fi chỉ hỗ trợ Windows".into())}

static PREFERRED:OnceLock<AtomicBool>=OnceLock::new();
fn preference()->&'static AtomicBool{
    PREFERRED.get_or_init(||{
        let on=crate::storage::root().ok().and_then(|p|std::fs::read(p.join("network-prefs.json")).ok())
            .filter(|b|b.len()<=1024).and_then(|b|serde_json::from_slice::<serde_json::Value>(&b).ok())
            .is_some_and(|v|v["prefer_wifi"]==true);
        AtomicBool::new(on)
    })
}
pub fn preferred()->bool{preference().load(Ordering::Acquire)}
pub fn set_preferred(on:bool)->R<()>{
    use std::io::Write;
    let p=crate::storage::root()?.join("network-prefs.json");
    let tmp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));
    let result=(||{
        let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp).map_err(|_|"Không ghi được cấu hình mạng".to_owned())?;
        f.write_all(if on{br#"{"prefer_wifi":true}"#}else{br#"{"prefer_wifi":false}"#}).map_err(|_|"Không ghi được cấu hình mạng".to_owned())?;
        f.sync_all().map_err(|_|"Không lưu được cấu hình mạng".to_owned())?;drop(f);
        crate::secure::replace(&tmp,&p)
    })();
    if result.is_err(){let _=std::fs::remove_file(&tmp);}result?;
    preference().store(on,Ordering::Release);Ok(())
}
// Respect configured corporate proxies rather than replacing them with the
// application's direct transport. An explicit proxy/PAC or uncertain proxy
// discovery is a fail-closed condition for the optional Wi-Fi route.
#[cfg(windows)]
fn direct_policy()->R<()>{
    use std::{ffi::c_void,ptr::null_mut};
    if ["HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"].iter().any(|k|std::env::var_os(k).is_some_and(|v|!v.is_empty())){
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
    for p in [ie.pac,ie.proxy,ie.bypass]{if !p.is_null(){unsafe{GlobalFree(p.cast());}}}
    let mut http=WinHttpProxy{access_type:0,proxy:null_mut(),bypass:null_mut()};
    let http_ok=unsafe{WinHttpGetDefaultProxyConfiguration(&mut http)}!=0;
    let http_proxy=http.access_type!=1||!http.proxy.is_null();
    for p in [http.proxy,http.bypass]{if !p.is_null(){unsafe{GlobalFree(p.cast());}}}
    if !ie_ok||!http_ok||ie_proxy||http_proxy{
        return Err("PROXY_POLICY: Windows có proxy/PAC hoặc tự dò proxy, hoặc chưa xác minh được tuyến trực tiếp. Giữ chế độ mạng mặc định và chính sách IT.".into())
    }
    Ok(())
}
#[cfg(not(windows))]
fn direct_policy()->R<()>{Err("Windows only".into())}
pub fn route_now()->R<Route>{
    if !preferred(){return Ok(Route::SystemDefault)}
    let route=choose(true,&interfaces()?)?;
    if matches!(route,Route::Wifi(_)){direct_policy()?;}
    Ok(route)
}
pub fn snapshot()->serde_json::Value{
    match interfaces(){
        Ok(a)=>serde_json::json!({"enumeration_ok":true,"ethernet_up":a.iter().filter(|v|v.kind==6).count(),"wifi_up":a.iter().filter(|v|v.kind==71).count(),"wifi_with_ipv4":a.iter().filter(|v|v.kind==71&&!v.ips.is_empty()).count()}),
        Err(_)=>serde_json::json!({"enumeration_ok":false})
    }
}
pub struct Resolver { cached:Option<(Instant,bool,R<Route>)> }
impl Resolver{
    pub fn new()->Self{Self{cached:None}}
    pub fn route(&mut self)->R<Route>{
        let on=preferred();
        if !on{self.cached=None;return Ok(Route::SystemDefault)}
        if let Some((when,old,result))=&self.cached{
            if *old==on&&when.elapsed()<Duration::from_secs(2){return result.clone()}
        }
        let result=route_now();self.cached=Some((Instant::now(),on,result.clone()));result
    }
}
// Fixed project endpoints only, including the existing approved redirect hosts.
// No arbitrary URLs, ports, public listener, HTTP forward proxy, or TLS interception.
fn allowed(host:&str)->bool{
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
async fn bound(a:&Adapter,dst:SocketAddrV4)->io::Result<TcpStream>{
    use std::os::windows::io::AsRawSocket;
    let socket=tokio::net::TcpSocket::new_v4()?;
    set_interface(&socket,a)?;
    socket.bind(SocketAddr::V4(SocketAddrV4::new(a.ip,0)))?;
    let stream=socket.connect(SocketAddr::V4(dst)).await?;
    verify_interface(stream.as_raw_socket() as usize,a.index)?;
    if stream.local_addr()?.ip()!=std::net::IpAddr::V4(a.ip){return Err(io::Error::other("SOURCE_IP_MISMATCH"))}
    Ok(stream)
}
#[cfg(not(windows))]
async fn bound(_: &Adapter,_:SocketAddrV4)->io::Result<TcpStream>{Err(io::Error::other("Windows only"))}

async fn connect(a:&Adapter,host:&str)->io::Result<TcpStream>{
    // Revalidate the generation at every actual TCP dial. Never silently route
    // through Ethernet after a Wi-Fi-selected connection fails.
    if route_now().ok()!=Some(Route::Wifi(a.clone())){return Err(io::Error::other("NETWORK_CHANGED"))}
    let ips=tokio::net::lookup_host((host,443)).await?;
    if route_now().ok()!=Some(Route::Wifi(a.clone())){return Err(io::Error::other("NETWORK_CHANGED"))}
    let mut last=io::Error::other("DNS_FAILED");
    for addr in ips.filter_map(|x|match x{SocketAddr::V4(v) if destination(*v.ip())=>Some(v),_=>None}).take(8){
        match tokio::time::timeout(Duration::from_secs(3),bound(a,addr)).await{
            Ok(Ok(s))=>return Ok(s),
            Ok(Err(e))=>last=e,
            Err(_)=>last=io::Error::new(io::ErrorKind::TimedOut,"TCP_TIMEOUT"),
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
        downstream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;return Ok(())
    };
    let mut upstream=match tokio::time::timeout(Duration::from_secs(7),connect(&a,&host)).await{
        Ok(Ok(s))=>s,
        _=>{downstream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;return Ok(())}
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
pub struct Managed { client:Client, _relay:Option<Arc<Relay>> }
impl Managed{
    pub fn verified_dials(&self)->Option<u64>{self._relay.as_ref().map(|r|r.verified.load(Ordering::Relaxed))}
    pub fn evidence(&self,before:Option<u64>)->R<serde_json::Value>{
        match (before,self.verified_dials()){
            (Some(a),Some(b)) if b>a=>Ok(serde_json::json!({"route":"wifi_ipv4","verified_new_tcp_dials":b-a,"interface_readback":"MATCH","source_ipv4":"MATCH","tls_verified":true})),
            (None,None)=>Ok(serde_json::json!({"route":"system_default","verified_new_tcp_dials":null,"interface_readback":"NOT_APPLICABLE","source_ipv4":"NOT_CHECKED","tls_verified":true})),
            _=>Err("Không có bằng chứng socket Wi-Fi mới đã xác minh".into())
        }
    }
}
impl Deref for Managed{type Target=Client;fn deref(&self)->&Client{&self.client}}
pub fn build(builder:ClientBuilder,route:&Route)->R<Managed>{build_inner(builder,route,true)}
// A manual/CLI check gets an isolated relay counter so unrelated background
// traffic can never count as proof of its own socket.
pub fn build_probe(builder:ClientBuilder,route:&Route)->R<Managed>{build_inner(builder,route,false)}
fn build_inner(builder:ClientBuilder,route:&Route,share:bool)->R<Managed>{
    let (builder,relay)=match route{
        Route::SystemDefault=>(builder,None),
        Route::Wifi(a)=>{
            let r=if share{relay(a)?}else{Relay::start(a)?};
            let proxy=reqwest::Proxy::https(format!("http://127.0.0.1:{}",r.port)).map_err(|_|"Không tạo được transport Wi-Fi".to_owned())?.basic_auth("pfd",&r.password);
            (builder.no_proxy().proxy(proxy),Some(r))
        }
    };
    let client=builder.build().map_err(|_|"Không tạo được HTTP client".to_owned())?;
    Ok(Managed{client,_relay:relay})
}
#[cfg(test)]
mod tests{
    use super::*;
    fn iface(kind:u32,ips:&[Ipv4Addr])->Interface{Interface{index:7,identity:"synthetic".into(),kind,ips:ips.to_vec()}}
    #[test]fn dual_only_and_no_guess(){
        let wifi=iface(71,&[Ipv4Addr::new(192,168,1,23)]);
        let eth=iface(6,&[Ipv4Addr::new(10,1,2,3)]);
        assert_eq!(choose(false,&[wifi.clone(),eth.clone()]).unwrap(),Route::SystemDefault);
        assert_eq!(choose(true,&[wifi.clone()]).unwrap(),Route::SystemDefault);
        assert_eq!(choose(true,&[eth.clone()]).unwrap(),Route::SystemDefault);
        assert!(matches!(choose(true,&[wifi.clone(),eth.clone()]).unwrap(),Route::Wifi(_)));
        assert!(choose(true,&[wifi.clone(),wifi,eth.clone()]).is_err());
        assert!(choose(true,&[iface(71,&[]),eth.clone()]).is_err());
        assert!(choose(true,&[iface(71,&[Ipv4Addr::new(192,168,1,1),Ipv4Addr::new(192,168,1,2)]),eth]).is_err());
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
