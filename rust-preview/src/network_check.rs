//! Minimal read-only HTTPS availability check; no network-route diagnostics.
use serde_json::{json,Value};
use std::{io::Read,time::{Duration,Instant}};
type R<T>=Result<T,String>;
const CAPS:&[&str]=&["rust_create_report_v2","rust_commit_catalog_v2","rust_edit_report_v2","rust_delete_report_v2","rust_created_at_v2","rust_image_fallback_v2","rust_edit_retry_v2","rust_consistent_pull_v2","rust_base_override_v2","rust_sync_pages_v2","device_v210"];
fn body(r:reqwest::blocking::Response)->R<Value>{
    if !r.status().is_success(){return Err(format!("HTTP {}",r.status().as_u16()))}
    let mut bytes=Vec::new();
    r.take(256*1024+1).read_to_end(&mut bytes).map_err(|_|"Không đọc được phản hồi HTTPS")?;
    if bytes.len()>256*1024{return Err("Phản hồi vượt giới hạn".into())}
    serde_json::from_slice(&bytes).map_err(|_|"Phản hồi JSON không hợp lệ".into())
}
fn builder()->reqwest::blocking::ClientBuilder{
    reqwest::blocking::Client::builder().user_agent("PickfaceDamage1291-Rust").connect_timeout(Duration::from_secs(8)).timeout(Duration::from_secs(20))
}
pub fn gateway()->R<Value>{
    let cfg:Value=serde_json::from_str(include_str!("../../runtime-config.json")).map_err(|_|"Cấu hình sai")?;
    let u=reqwest::Url::parse(cfg["google_gateway_url"].as_str().ok_or("Thiếu URL Gateway")?).map_err(|_|"URL Gateway sai")?;
    if u.scheme()!="https"||u.host_str()!=Some("script.google.com")||!u.path().starts_with("/macros/s/")||!u.path().ends_with("/exec")||u.port().is_some()||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some(){return Err("Gateway ngoài phạm vi".into())}
    let b=builder().redirect(reqwest::redirect::Policy::custom(|a|{
        if a.previous().len()<4&&a.url().scheme()=="https"&&matches!(a.url().host_str(),Some("script.google.com"|"script.googleusercontent.com"))&&a.url().port().is_none()&&a.url().username().is_empty()&&a.url().password().is_none(){a.follow()}else{a.stop()}
    }));
    let c=b.build().map_err(|_|"Không tạo được HTTP client")?;
    let start=Instant::now();
    let r=c.post(u).json(&json!({"action":"gateway_info","payload":{}})).send().map_err(|_|"Gateway không phản hồi qua HTTPS")?;
    let j=body(r)?;
    if j["ok"]!=true{return Err("Gateway từ chối kiểm tra".into())}
    let caps=j["capabilities"].as_array().ok_or("Thiếu capability Gateway")?;
    if !CAPS.iter().all(|x|caps.iter().any(|v|v.as_str()==Some(*x))){return Err("Gateway thiếu capability Rust v2".into())}
    Ok(json!({"ok":true,"gateway_version":j["version"].as_str().filter(|v|v.len()<=32&&v.bytes().all(|x|x.is_ascii_alphanumeric()||matches!(x,b'.'|b'-'|b'_'))).unwrap_or("?"),"elapsed_ms":start.elapsed().as_millis() as u64,"capabilities_ok":true}))
}
