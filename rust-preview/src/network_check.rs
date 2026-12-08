//! Read-only evidence from the actual EXE. No login, token, business records,
//! changes to Windows networking, or new resources. The selected route is the
//! persisted user preference; this command never forces a different route.
use serde_json::{json,Value};
use std::{io::{Read,Write},path::Path,time::{Duration,Instant}};
type R<T>=Result<T,String>;
const CAPS:&[&str]=&["rust_create_report_v2","rust_commit_catalog_v2","rust_edit_report_v2","rust_delete_report_v2","rust_created_at_v2","rust_image_fallback_v2","rust_edit_retry_v2","rust_consistent_pull_v2","rust_base_override_v2","rust_sync_pages_v2","device_v210"];
fn body(r:crate::pac_transport::Response)->R<Value>{
    if !r.status().is_success(){return Err(format!("HTTP {}",r.status().as_u16()))}
    let mut bytes=Vec::new();
    r.take(256*1024+1).read_to_end(&mut bytes).map_err(|_|"Không đọc được phản hồi HTTPS")?;
    if bytes.len()>256*1024{return Err("Phản hồi vượt giới hạn".into())}
    serde_json::from_slice(&bytes).map_err(|_|"Phản hồi JSON không hợp lệ".into())
}
fn client()->R<crate::pac_transport::Client>{crate::pac_transport::Client::new(Duration::from_secs(20))}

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
    let evidence=c.evidence();
    Ok(json!({"ok":true,"gateway_version":j["version"].as_str().filter(|v|v.len()<=32&&v.bytes().all(|x|x.is_ascii_alphanumeric()||matches!(x,b'.'|b'-'|b'_'))).unwrap_or("?"),"elapsed_ms":start.elapsed().as_millis() as u64,"capabilities_ok":true,"connection":evidence}))
}
pub fn github()->R<Value>{
    let u=reqwest::Url::parse("https://api.github.com/repos/tamnv2/pickfacedamage1291").map_err(|_|"URL GitHub sai")?;
    let c=client()?;let start=Instant::now();
    let r=c.get(u).header("Accept","application/vnd.github+json").send().map_err(|e|{"GitHub không phản hồi qua HTTPS"})?;crate::network::http_status("GITHUB_PROBE",r.status(),start);
    let j=body(r)?;
    if j["full_name"]!="tamnv2/pickfacedamage1291"{return Err("Phản hồi repository không khớp".into())}
    let evidence=c.evidence();
    Ok(json!({"ok":true,"elapsed_ms":start.elapsed().as_millis() as u64,"connection":evidence}))
}
pub fn firebase()->R<Value>{
    // No credentials, no user rows, no mutation; a restricted endpoint's
    // 400/401/403 can prove only HTTPS reachability, never business success.
    let c=client()?;let mut receipts=vec![];
    for u in ["https://identitytoolkit.googleapis.com/v1/accounts:signInWithPassword","https://securetoken.googleapis.com/v1/token","https://pickface-damage-1291-default-rtdb.asia-southeast1.firebasedatabase.app/__pickface_network_probe__.json"]{
        let start=Instant::now();let r=c.get(u).send()?;let status=r.status().as_u16();if status==407{return Err("PROXY_AUTH_REQUIRED".into())}
        receipts.push(json!({"https_response":true,"http_status":status,"elapsed_ms":start.elapsed().as_millis() as u64,"connection":c.evidence()}));
    }
    Ok(json!({"ok":true,"business_verified":false,"probes":receipts}))
}
fn result(r:R<Value>)->Value{match r{Ok(v)=>v,Err(e)=>json!({"ok":false,"error":e})}}
// Explicit read-only launcher diagnostic. All report fields are fixed codes,
 // counts, status codes or timings. No raw URLs, errors, proxy ports, bodies,
 // auth headers or credentials are written. No fallback or automatic redirect.
fn launcher_redirect(old:&reqwest::Url,next:&reqwest::Url,status:u16,post:bool)->bool{
    old.host_str()==Some("script.google.com")&&next.scheme()=="https"&&
    next.host_str()==Some("script.googleusercontent.com")&&next.path()=="/macros/echo"&&
    next.port().is_none()&&next.username().is_empty()&&next.password().is_none()&&next.fragment().is_none()&&
    (!post||matches!(status,302|303))
}
fn diagnostic_failure(code:&str,classification:&str,hops:Vec<Value>,start:Instant)->Value{
    json!({"ok":false,"classification":classification,"code":code,"hops":hops,"elapsed_ms":start.elapsed().as_millis() as u64})
}
fn launcher_probe(c:&reqwest::blocking::Client,mut u:reqwest::Url,kind:&str)->Value{
    let start=Instant::now();
    let mut hops=Vec::new();
    let mut post=kind=="gateway_post";
    loop{
        match crate::pac_transport::diagnostic_direct_allowed(&u){
            Ok(true)=>{},
            Ok(false)=>return diagnostic_failure("PAC_FIRST_PROXY_REQUIRED","BLOCKED BY NETWORK POLICY",hops,start),
            Err(_)=>return diagnostic_failure("POLICY_OR_WIFI_UNVERIFIED","INSUFFICIENT EVIDENCE",hops,start)
        }
        let request=if post{c.post(u.clone()).json(&json!({"action":"gateway_info","payload":{}}))}else{c.get(u.clone())};
        let response=match request.send(){
            Ok(r)=>r,
            Err(e)=>return diagnostic_failure(if e.is_timeout(){"TIMEOUT"}else if e.is_connect(){"CONNECT_OR_TLS_FAILED"}else{"HTTPS_REQUEST_FAILED"},"FAIL",hops,start)
        };
        let status=response.status().as_u16();
        // A 407 or CONNECT failure is not evidence that origin TLS succeeded.
        if status==407{return diagnostic_failure("PROXY_AUTH_REQUIRED","FAIL",hops,start)}
        hops.push(json!({"http_status":status,"tls_verified":true,"pac_first":"DIRECT","external_proxy_interface_verified":false}));
        if matches!(status,301|302|303|307|308){
            let next=response.headers().get(reqwest::header::LOCATION).and_then(|v|v.to_str().ok()).and_then(|v|u.join(v).ok());
            let Some(next)=next else{return diagnostic_failure("REDIRECT_INVALID","FAIL",hops,start)};
            if hops.len()>=2||!launcher_redirect(&u,&next,status,post){return diagnostic_failure("REDIRECT_OUTSIDE_DIAGNOSTIC_SCOPE","FAIL",hops,start)}
            u=next;post=false;continue
        }
        let classification=match kind{
            "gateway_get"=>if (200..300).contains(&status){"PARTIAL PASS"}else{"FAIL"},
            "firebase_auth"|"firebase_token"|"firebase_rtdb"=>if matches!(status,200..=299|400|401|403|404|405){"PARTIAL PASS"}else{"FAIL"},
            "gateway_post"|"github"=>{
                if !response.status().is_success(){return diagnostic_failure("HTTP_FAILURE","FAIL",hops,start)}
                let mut bytes=Vec::new();
                if response.take(256*1024+1).read_to_end(&mut bytes).is_err()||bytes.len()>256*1024{return diagnostic_failure("RESPONSE_LIMIT_OR_READ_FAILED","FAIL",hops,start)}
                let Ok(j)=serde_json::from_slice::<Value>(&bytes)else{return diagnostic_failure("JSON_INVALID","FAIL",hops,start)};
                let ok=if kind=="github"{j["full_name"]=="tamnv2/pickfacedamage1291"}else{j["ok"]==true&&j["capabilities"].as_array().is_some_and(|caps|CAPS.iter().all(|x|caps.iter().any(|v|v.as_str()==Some(*x))))};
                if ok{"PASS"}else{"FAIL"}
            },
            _=>"FAIL"
        };
        return json!({"ok":classification=="PASS","classification":classification,"hops":hops,"elapsed_ms":start.elapsed().as_millis() as u64})
    }
}
fn launcher_report()->Value{
    let proxy=match crate::network::diagnostic_launcher_proxy(){
        Ok(p)=>p,Err(_)=>return json!({"classification":"INSUFFICIENT EVIDENCE","code":"LAUNCHER_CONTRACT_INVALID","contract_valid":false,"business_transport_enabled":false})
    };
    let client=reqwest::Proxy::all(proxy.as_str()).and_then(|p|reqwest::blocking::Client::builder().no_proxy().proxy(p).user_agent("PickfaceDamage1291-Rust").redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(8)).timeout(Duration::from_secs(15)).pool_max_idle_per_host(0).build());
    let Ok(c)=client else{return json!({"classification":"INSUFFICIENT EVIDENCE","code":"DIAGNOSTIC_CLIENT_FAILED","contract_valid":true,"business_transport_enabled":false})};
    let config:Value=serde_json::from_str(include_str!("../../runtime-config.json")).unwrap_or_default();
    let gateway=config["google_gateway_url"].as_str().and_then(|u|reqwest::Url::parse(u).ok()).filter(|u|u.scheme()=="https"&&u.host_str()==Some("script.google.com")&&u.path().starts_with("/macros/s/")&&u.path().ends_with("/exec")&&u.port().is_none()&&u.username().is_empty()&&u.password().is_none()&&u.query().is_none()&&u.fragment().is_none());
    let Some(g)=gateway else{return json!({"classification":"INSUFFICIENT EVIDENCE","code":"GATEWAY_CONFIG_INVALID","contract_valid":true,"business_transport_enabled":false})};
    let mut results=serde_json::Map::new();
    results.insert("gateway_get".into(),launcher_probe(&c,g.clone(),"gateway_get"));
    results.insert("gateway_post".into(),launcher_probe(&c,g,"gateway_post"));
    for (kind,u) in [
        ("firebase_auth","https://identitytoolkit.googleapis.com/v1/accounts:signInWithPassword"),
        ("firebase_token","https://securetoken.googleapis.com/v1/token"),
        ("firebase_rtdb","https://pickface-damage-1291-default-rtdb.asia-southeast1.firebasedatabase.app/__pickface_network_probe__.json"),
        ("github","https://api.github.com/repos/tamnv2/pickfacedamage1291")
    ]{
        if let Ok(u)=reqwest::Url::parse(u){results.insert(kind.into(),launcher_probe(&c,u,kind));}
    }
    json!({"classification":"INSUFFICIENT EVIDENCE","contract_valid":true,"launcher_mode":"NOT_ATTESTED","shared_listener_with_chrome_verified":false,"external_proxy_interface_verified":false,"business_transport_enabled":false,"dns_and_connect_substage":"NOT_INDEPENDENTLY_VERIFIED","firebase_business_verified":false,"results":results})
}
#[test]
fn launcher_diagnostic_redirect_is_scoped(){
    let old=reqwest::Url::parse("https://script.google.com/macros/s/test/exec").unwrap();
    let next=reqwest::Url::parse("https://script.googleusercontent.com/macros/echo?token=fixture").unwrap();
    assert!(launcher_redirect(&old,&next,302,true));
    assert!(!launcher_redirect(&old,&next,307,true));
    assert!(!launcher_redirect(&old,&reqwest::Url::parse("https://example.invalid/").unwrap(),302,true));
    assert!(!launcher_redirect(&old,&reqwest::Url::parse("https://script.googleusercontent.com/other").unwrap(),302,true));
    assert!(!launcher_redirect(&old,&reqwest::Url::parse("https://script.googleusercontent.com/macros/echo-other").unwrap(),302,true));
}
pub fn run(dir:&Path)->R<bool>{
    std::fs::create_dir(dir).map_err(|_|"Thư mục kiểm tra phải chưa tồn tại")?;
    let pref=crate::network::preferred();let before=crate::network::snapshot();
    let inherited=crate::network::inherited_proxy_present();
    let launcher=if inherited{launcher_report()}else{Value::Null};
    let skipped=||json!({"ok":false,"error":"RUNTIME_ENV_PROXY_UNVERIFIED"});
    let (g,f,h)=if inherited{(skipped(),skipped(),skipped())}else{(result(gateway()),result(firebase()),result(github()))};
    let after=crate::network::snapshot();
    let same=before==after;
    let dual=before["ethernet_up"].as_u64().unwrap_or(0)>0&&before["wifi_up"].as_u64().unwrap_or(0)>0;
    let wifi=dual&&pref&&same&&g["connection"]["route"]=="wifi_ipv4"&&g["ok"]==true;
    let services_ok=g["ok"]==true&&f["ok"]==true&&h["ok"]==true;
    let ok=services_ok&&same&&before["enumeration_ok"]==true;
    let out=json!({"ok":ok,"version":env!("CARGO_PKG_VERSION"),"timestamp_utc":chrono::Utc::now().to_rfc3339(),"prefer_wifi":pref,"network_mode":crate::network::mode(),"fallback_when_wifi_absent":crate::network::fallback(),"adapters_before":before,"adapters_after":after,"gateway":g,"firebase":f,"github":h,"dual_interface_wifi_evidence":wifi,"services_ok":services_ok,"firebase_business_verified":false,"external_proxy_interface_verified":false,"live_business_writes":false,"windows_network_changes":false,"field_acceptance":"NOT_ASSESSED","launcher_proxy_inherited":inherited,"launcher_diagnostic":launcher,"working_set_bytes":crate::diagnostics::ram()});
    let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(dir.join("network-result.json")).map_err(|_|"Không tạo được file kết quả")?;
    f.write_all(&serde_json::to_vec_pretty(&out).map_err(|_|"Không tạo được JSON")?).map_err(|_|"Không ghi được kết quả")?;
    f.sync_all().map_err(|_|"Không lưu được kết quả")?;
    Ok(ok)
}
