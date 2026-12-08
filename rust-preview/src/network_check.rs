//! Read-only evidence from the actual EXE. No login, token, business records,
//! changes to Windows networking, or new resources. The selected route is the
//! persisted user preference; this command never forces a different route.
use serde_json::{json,Value};
use std::{io::{Read,Write},path::Path,time::{Duration,Instant}};
type R<T>=Result<T,String>;
const CAPS:&[&str]=&["rust_create_report_v2","rust_commit_catalog_v2","rust_edit_report_v2","rust_delete_report_v2","rust_created_at_v2","rust_image_fallback_v2","rust_edit_retry_v2","rust_consistent_pull_v2","rust_base_override_v2","rust_sync_pages_v2","device_v210"];
fn body(r:reqwest::blocking::Response)->R<Value>{
    if !r.status().is_success(){return Err(format!("HTTP {}",r.status().as_u16()))}
    let mut bytes=Vec::new();
    r.take(256*1024+1).read_to_end(&mut bytes).map_err(|_|"Không đọc được phản hồi HTTPS")?;
    if bytes.len()>256*1024{return Err("Phản hồi vượt giới hạn".into())}
    serde_json::from_slice(&bytes).map_err(|_|"Phản hồi JSON không hợp lệ".into())
}
fn client()->R<crate::pac_transport::Client>{crate::pac_transport::Client::new(Duration::from_secs(20))}
fn evidence(key:&str)->Value{let s=crate::network::summary();let code=s[key]["code"].as_str().unwrap_or("");json!({"route":match code{"WIFI_ROUTE_VERIFIED"=>"wifi_ipv4","PAC_PROXY_ROUTE_SELECTED"=>"pac_proxy","PAC_DIRECT_DEFAULT_SELECTED"|"FALLBACK_TO_DEFAULT_ROUTE"=>"system_default",_=>"unverified"},"route_code":code,"tls_verified":true})}
pub fn gateway()->R<Value>{
    let cfg:Value=serde_json::from_str(include_str!("../../runtime-config.json")).map_err(|_|"Cấu hình sai")?;
    let u=reqwest::Url::parse(cfg["google_gateway_url"].as_str().ok_or("Thiếu URL Gateway")?).map_err(|_|"URL Gateway sai")?;
    if u.scheme()!="https"||u.host_str()!=Some("script.google.com")||!u.path().starts_with("/macros/s/")||!u.path().ends_with("/exec")||u.port().is_some()||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some(){return Err("Gateway ngoài phạm vi".into())}
    let c=client()?;let start=Instant::now();
    let r=c.post(u).json(&json!({"action":"gateway_info","payload":{}})).send().map_err(|e|{"Gateway không phản hồi qua HTTPS"})?;crate::network::http_status("GATEWAY_PROBE",r.status(),start);
    let j=body(r)?;
    if j["ok"]!=true{return Err("Gateway từ chối kiểm tra".into())}
    let caps=j["capabilities"].as_array().ok_or("Thiếu capability Gateway")?;
    if !CAPS.iter().all(|x|caps.iter().any(|v|v.as_str()==Some(*x))){return Err("Gateway thiếu capability Rust v2".into())}
    let evidence=evidence("gateway_route");
    Ok(json!({"ok":true,"gateway_version":j["version"].as_str().filter(|v|v.len()<=32&&v.bytes().all(|x|x.is_ascii_alphanumeric()||matches!(x,b'.'|b'-'|b'_'))).unwrap_or("?"),"elapsed_ms":start.elapsed().as_millis() as u64,"capabilities_ok":true,"connection":evidence}))
}
pub fn github()->R<Value>{
    let u=reqwest::Url::parse("https://api.github.com/repos/tamnv2/pickfacedamage1291").map_err(|_|"URL GitHub sai")?;
    let c=client()?;let start=Instant::now();
    let r=c.get(u).header("Accept","application/vnd.github+json").send().map_err(|e|{"GitHub không phản hồi qua HTTPS"})?;crate::network::http_status("GITHUB_PROBE",r.status(),start);
    let j=body(r)?;
    if j["full_name"]!="tamnv2/pickfacedamage1291"{return Err("Phản hồi repository không khớp".into())}
    let evidence=evidence("github_route");
    Ok(json!({"ok":true,"elapsed_ms":start.elapsed().as_millis() as u64,"connection":evidence}))
}
pub fn firebase()->R<Value>{
    // No credentials, no user rows, no mutation; a restricted endpoint's
    // 400/401/403 can prove only HTTPS reachability, never business success.
    let c=client()?;let mut receipts=vec![];
    for u in ["https://identitytoolkit.googleapis.com/","https://securetoken.googleapis.com/"]{
        let start=Instant::now();let r=c.get(u).send()?;let status=r.status().as_u16();
        receipts.push(json!({"https_response":true,"http_status":status,"elapsed_ms":start.elapsed().as_millis() as u64,"connection":evidence("firebase_route")}));
    }
    Ok(json!({"ok":true,"business_verified":false,"probes":receipts}))
}
fn result(r:R<Value>)->Value{match r{Ok(v)=>v,Err(e)=>json!({"ok":false,"error":e})}}
pub fn run(dir:&Path)->R<bool>{
    std::fs::create_dir(dir).map_err(|_|"Thư mục kiểm tra phải chưa tồn tại")?;
    let pref=crate::network::preferred();let before=crate::network::snapshot();
    let g=result(gateway());let f=result(firebase());let h=result(github());let after=crate::network::snapshot();
    let same=before==after;
    let dual=before["ethernet_up"].as_u64().unwrap_or(0)>0&&before["wifi_up"].as_u64().unwrap_or(0)>0;
    let wifi=dual&&pref&&same&&g["connection"]["route"]=="wifi_ipv4"&&g["ok"]==true;
    let services_ok=g["ok"]==true&&f["ok"]==true&&h["ok"]==true;
    let proxy_ok=crate::network::mode()==2&&g["connection"]["route"]=="approved_proxy"&&h["connection"]["route"]=="approved_proxy";
    let ok=services_ok&&same&&before["enumeration_ok"]==true;
    let out=json!({"ok":ok,"version":env!("CARGO_PKG_VERSION"),"timestamp_utc":chrono::Utc::now().to_rfc3339(),"prefer_wifi":pref,"network_mode":crate::network::mode(),"fallback_when_wifi_absent":crate::network::fallback(),"adapters_before":before,"adapters_after":after,"gateway":g,"firebase":f,"github":h,"dual_interface_wifi_evidence":wifi,"services_ok":services_ok,"external_proxy_interface_verified":false,"live_business_writes":false,"windows_network_changes":false,"field_acceptance":"NOT_ASSESSED","working_set_bytes":crate::diagnostics::ram()});
    let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(dir.join("network-result.json")).map_err(|_|"Không tạo được file kết quả")?;
    f.write_all(&serde_json::to_vec_pretty(&out).map_err(|_|"Không tạo được JSON")?).map_err(|_|"Không ghi được kết quả")?;
    f.sync_all().map_err(|_|"Không lưu được kết quả")?;
    Ok(ok)
}
