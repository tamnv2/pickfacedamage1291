//! Windows-native, PAC-selected HTTP proxy read transport. No OS mutation,
//! credentials in source/logs, origin authentication prompt or alternate route.
#![cfg(windows)]
use std::{ffi::c_void,io::{self,Read},ptr::{null,null_mut},sync::Arc,time::{Duration,Instant}};
use reqwest::{Url,StatusCode,header::{HeaderMap,HeaderName,HeaderValue},blocking::Request};
use crate::{network,pac_transport::Response};
use windows_sys::Win32::Networking::WinHttp::*;
type R<T>=Result<T,String>;
struct Handle(*mut c_void);
impl Drop for Handle{fn drop(&mut self){if !self.0.is_null(){unsafe{WinHttpCloseHandle(self.0);}}}}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(std::iter::once(0)).collect()}
fn handle(p:*mut c_void)->R<Handle>{if p.is_null(){Err("WinHTTP handle unavailable".into())}else{Ok(Handle(p))}}
fn code()->u32{io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32}
fn error(stage:&'static str,n:u32)->String{
    let event=match n{12015=>"PROXY_AUTH_REQUIRED",12002=>"HTTP_TIMEOUT",12037|12038|12045|12057=>"TLS_CERTIFICATE_ERROR",12175=>"TLS_FAILED",_=>"CONNECT_OR_TLS_FAILED"};
    network::event(stage,event,Some(n),None);
    if event=="PROXY_AUTH_REQUIRED"{"PROXY_AUTH_REQUIRED: Proxy Windows từ chối xác thực".into()}else{"NETWORK_UNAVAILABLE: WinHTTP không phản hồi".into()}
}
fn option(h:&Handle,key:u32,value:u32)->bool{(unsafe{WinHttpSetOption(h.0,key,(&value as *const u32).cast(),4)})!=0}
fn proxy_connect_response(h:&Handle)->R<bool>{let mut n=0u32;let mut size=4u32;if unsafe{WinHttpQueryOption(h.0,WINHTTP_OPTION_IS_PROXY_CONNECT_RESPONSE,(&mut n as *mut u32).cast(),&mut size)}==0{return Err("WinHTTP proxy response status unavailable".into())}Ok(n!=0)}
fn status(h:&Handle)->R<StatusCode>{
    let mut n=0u32;let mut size=4u32;
    if unsafe{WinHttpQueryHeaders(h.0,WINHTTP_QUERY_STATUS_CODE|WINHTTP_QUERY_FLAG_NUMBER,null(),(&mut n as *mut u32).cast(),&mut size,null_mut())}==0{return Err("WinHTTP status unavailable".into())}
    StatusCode::from_u16(n.try_into().map_err(|_|"Invalid HTTP status")?).map_err(|_|"Invalid HTTP status".into())
}
fn headers(h:&Handle)->R<HeaderMap>{
    let mut size=0u32;
    unsafe{WinHttpQueryHeaders(h.0,WINHTTP_QUERY_RAW_HEADERS_CRLF,null(),null_mut(),&mut size,null_mut());}
    if size==0||size>128*1024{return Err("WinHTTP headers invalid".into())}
    let mut buf=vec![0u16;(size as usize+1)/2];
    if unsafe{WinHttpQueryHeaders(h.0,WINHTTP_QUERY_RAW_HEADERS_CRLF,null(),buf.as_mut_ptr().cast(),&mut size,null_mut())}==0{return Err("WinHTTP headers unavailable".into())}
    let raw=String::from_utf16(&buf[..size as usize/2]).map_err(|_|"WinHTTP headers invalid")?;
    let mut map=HeaderMap::new();
    for line in raw.trim_end_matches('\0').split("\r\n").skip(1){
        if let Some((k,v))=line.split_once(':'){
            if let (Ok(k),Ok(v))=(HeaderName::from_bytes(k.as_bytes()),HeaderValue::from_str(v.trim())){map.append(k,v);}
        }
    }Ok(map)
}
pub struct Session{h:Handle,timeout:Duration}
// WinHTTP synchronous session handles support concurrent requests on separate
// request handles. A response retains its session and connection until read.
unsafe impl Send for Session{}
unsafe impl Sync for Session{}
impl Session{
    pub fn new(proxy:&str,timeout:Duration)->R<Self>{
        let p=Url::parse(proxy).map_err(|_|"Invalid PAC proxy")?;
        if p.scheme()!="http"||!p.username().is_empty()||p.password().is_some()||p.path()!="/"||p.query().is_some()||p.fragment().is_some(){return Err("Unsupported PAC proxy".into())}
        let host=p.host_str().ok_or("Proxy host missing")?;let port=p.port_or_known_default().ok_or("Proxy port missing")?;
        let authority=wide(&format!("{host}:{port}"));let agent=wide("PickfaceDamage1291-Rust");
        let h=handle(unsafe{WinHttpOpen(agent.as_ptr(),WINHTTP_ACCESS_TYPE_NAMED_PROXY,authority.as_ptr(),null(),0)})?;
        let ms=timeout.as_millis().min(i32::MAX as u128) as i32;
        if unsafe{WinHttpSetTimeouts(h.0,8000,8000,ms,ms)}==0{return Err("WinHTTP timeout setup failed".into())}
        Ok(Self{h,timeout})
    }
    pub fn read_request(self:&Arc<Self>,req:&Request,stage:&'static str)->R<Response>{
        if !matches!(*req.method(),reqwest::Method::GET|reqwest::Method::HEAD)||req.body().is_some(){return Err("Proxy read requires bodyless GET/HEAD".into())}
        let u=req.url();if u.scheme()!="https"||u.port().is_some()||u.host_str().is_none_or(|v|!network::allowed(v)){return Err("Proxy URL outside scope".into())}
        let host=wide(u.host_str().ok_or("Missing host")?);
        let conn=handle(unsafe{WinHttpConnect(self.h.0,host.as_ptr(),443,0)})?;
        let path=wide(&format!("{}{}",u.path(),u.query().map(|q|format!("?{q}")).unwrap_or_default()));
        let method=wide(req.method().as_str());
        let h=handle(unsafe{WinHttpOpenRequest(conn.0,method.as_ptr(),path.as_ptr(),null(),null(),null(),WINHTTP_FLAG_SECURE|WINHTTP_FLAG_ESCAPE_DISABLE)})?;
        // Keep Windows' default MEDIUM automatic logon security policy. Disable
        // cookies and redirects; every redirect is resolved by the caller.
        if !option(&h,WINHTTP_OPTION_DISABLE_FEATURE,WINHTTP_DISABLE_COOKIES|WINHTTP_DISABLE_REDIRECTS){return Err("WinHTTP request policy setup failed".into())}
        if !option(&h,WINHTTP_OPTION_RECEIVE_PROXY_CONNECT_RESPONSE,1){return Err("WinHTTP proxy response diagnostics unavailable".into())}
        let mut hdr=String::new();
        for (k,v) in req.headers(){if !matches!(k.as_str(),"accept"|"x-firebase-etag"){return Err("Unexpected native read header".into())}let v=v.to_str().map_err(|_|"Invalid header")?;if v.contains(['\r','\n']){return Err("Invalid header".into())}hdr.push_str(k.as_str());hdr.push_str(": ");hdr.push_str(v);hdr.push_str("\r\n");}
        let hdr=wide(&hdr);
        let start=Instant::now();let mut attempted=false;let mut resend_count=0;
        loop{
            if start.elapsed()>self.timeout{return Err(error(stage,12002))}
            let sent=unsafe{WinHttpSendRequest(h.0,hdr.as_ptr(),(hdr.len()-1) as u32,null(),0,0,0)};
            if sent==0{let n=code();if n==12032&&resend_count<2{resend_count+=1;continue}return Err(error(stage,n))}
            if unsafe{WinHttpReceiveResponse(h.0,null_mut())}==0{let n=code();if n==12032&&resend_count<2{resend_count+=1;continue}return Err(error(stage,n))}
            let st=status(&h)?;
            let connect_response=proxy_connect_response(&h)?;
            if st.as_u16()==407{
                network::event(stage,"PROXY_AUTH_REQUIRED",Some(407),None);
                if !connect_response||attempted{return Err("PROXY_AUTH_REQUIRED: Proxy từ chối xác thực Windows".into())}
                let mut supported=0u32;let mut first=0u32;let mut target=0u32;
                if unsafe{WinHttpQueryAuthSchemes(h.0,&mut supported,&mut first,&mut target)}==0||target!=WINHTTP_AUTH_TARGET_PROXY{return Err("PROXY_AUTH_REQUIRED: Không xác định được xác thực proxy".into())}
                let scheme=if supported&WINHTTP_AUTH_SCHEME_NEGOTIATE!=0{WINHTTP_AUTH_SCHEME_NEGOTIATE}else if supported&WINHTTP_AUTH_SCHEME_NTLM!=0{WINHTTP_AUTH_SCHEME_NTLM}else{return Err("PROXY_AUTH_REQUIRED: Proxy không hỗ trợ Negotiate/NTLM".into())};
                // Default credentials only, no Basic or supplied password, no
                // server-target credentials. Windows retains autologon policy.
                if unsafe{WinHttpSetCredentials(h.0,WINHTTP_AUTH_TARGET_PROXY,scheme,null(),null(),null_mut())}==0{return Err("PROXY_AUTH_REQUIRED: Windows không cấp thông tin xác thực".into())}
                attempted=true;continue
            }
            if connect_response{network::event(stage,"SERVICE_ACCESS_DENIED",Some(st.as_u16() as u32),None);return Err("Proxy CONNECT không thành công; không có phản hồi TLS từ dịch vụ".into())}
            if attempted{network::event(stage,"PROXY_AUTH_NEGOTIATED",None,None);}
            let headers=headers(&h)?;
            return Ok(Response::Native(NativeResponse{status:st,headers,h,_conn:conn,_session:self.clone()}))
        }
    }
}
pub struct NativeResponse{pub status:StatusCode,pub headers:HeaderMap,h:Handle,_conn:Handle,_session:Arc<Session>}
impl Read for NativeResponse{
    fn read(&mut self,b:&mut [u8])->io::Result<usize>{if b.is_empty(){return Ok(0)}let mut n=0u32;let max=b.len().min(u32::MAX as usize) as u32;if unsafe{WinHttpReadData(self.h.0,b.as_mut_ptr().cast(),max,&mut n)}==0{return Err(io::Error::last_os_error())}Ok(n as usize)}
}

#[cfg(test)]mod tests{
 use super::*;
 #[test]fn named_proxy_rejects_credentials_and_non_http(){for p in ["https://proxy.invalid:8080/","http://user:pass@proxy.invalid:8080/","http://proxy.invalid:8080/path","http://proxy.invalid:8080/?q=x"]{assert!(Session::new(p,Duration::from_secs(1)).is_err());}}
}
