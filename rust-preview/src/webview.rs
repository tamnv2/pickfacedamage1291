//! Candidate WebView2 shell. The Rust worker owns all domain and authentication state.
use eframe::egui;
use serde_json::{Value,json};
use std::{path::{Path,PathBuf},time::{Duration,Instant},sync::mpsc,io::{Cursor,Read}};
use base64::{Engine,engine::general_purpose::STANDARD};
use tao::{event::{Event,WindowEvent},event_loop::{ControlFlow,EventLoopBuilder},window::{WindowBuilder,Icon},dpi::LogicalSize};
use raw_window_handle::{HasWindowHandle,RawWindowHandle};
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
fn html()->String{include_str!("../ui/runtime-shell.html").replace("/*PFD_RUNTIME_SCRIPT*/",include_str!("../ui/runtime.js"))}
fn encoded(img:image::DynamicImage)->R<String>{let mut buf=Cursor::new(Vec::new());img.thumbnail(1000,1000).write_to(&mut buf,image::ImageFormat::Png).map_err(err)?;Ok(format!("data:image/png;base64,{}",STANDARD.encode(buf.into_inner())))}
pub fn color_image(img:&egui::ColorImage)->R<String>{let bytes:Vec<u8>=img.pixels.iter().flat_map(|p|p.to_array()).collect();let rgba=image::RgbaImage::from_raw(img.size[0] as u32,img.size[1] as u32,bytes).ok_or("Ảnh không hợp lệ")?;encoded(image::DynamicImage::ImageRgba8(rgba))}
fn photo(path:PathBuf)->R<Photo>{if path.metadata().map_err(err)?.len()>80*1024*1024{return Err("Ảnh vượt quá 80 MB".into())}let mut r=image::ImageReader::open(&path).map_err(err)?.with_guessed_format().map_err(err)?;let mut limits=image::Limits::default();limits.max_image_width=Some(12000);limits.max_image_height=Some(12000);limits.max_alloc=Some(256*1024*1024);r.limits(limits);let url=encoded(r.decode().map_err(err)?)?;Ok(Photo{path,url})}
struct Photo{path:PathBuf,url:String}
fn paste()->R<Photo>{let mut cb=arboard::Clipboard::new().map_err(err)?;let i=cb.get_image().map_err(err)?;if i.width>12000||i.height>12000||i.bytes.len()>256*1024*1024{return Err("Ảnh clipboard quá lớn".into())}let rgba=image::RgbaImage::from_raw(i.width as u32,i.height as u32,i.bytes.into_owned()).ok_or("Ảnh clipboard không hợp lệ")?;let dir=crate::storage::root()?.join("drafts");std::fs::create_dir_all(&dir).map_err(err)?;let path=dir.join(format!("paste-{}.png",uuid::Uuid::new_v4()));rgba.save(&path).map_err(err)?;photo(path)}
fn preview(v:&[Photo])->Value{json!(v.iter().map(|p|json!({"url":p.url})).collect::<Vec<_>>())}
fn logs(uid:&str)->R<Vec<Value>>{let files=crate::diagnostics::files(uid,false)?;let mut rows=Vec::new();for path in files.iter().rev().take(10){let mut text=String::new();std::fs::File::open(path).map_err(err)?.take(512*1024).read_to_string(&mut text).map_err(err)?;for line in text.lines().rev().take(100){if let Ok(v)=serde_json::from_str::<Value>(line){let op=v["operation"].as_str().unwrap_or("");if op.len()<=64&&op.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'){rows.push(json!({"time":v["time"],"operation":op,"ok":v["ok"],"duration_ms":v["duration_ms"]}));}}}if rows.len()>=300{break}}Ok(rows)}
fn literal(v:&Value)->String{v.to_string().replace('\u{2028}',"\\u2028").replace('\u{2029}',"\\u2029")}
fn state_patch(old:&Value,new:&Value)->Value{let Some(m)=new.as_object()else{return new.clone()};Value::Object(m.iter().filter(|(k,v)|old.get(k.as_str())!=Some(*v)).map(|(k,v)|(k.clone(),v.clone())).collect())}
fn result(view:&wry::WebView,res:R<String>){let v=match res{Ok(s)=>json!({"message":s}),Err(e)=>json!({"error":e})};let _=view.evaluate_script(&format!("window.pfdResult({})",literal(&v)));}
enum UserEvent{Ipc(String),Wake,Task(Task)}
enum Task{Message(R<String>),Release(R<Option<crate::updater::Release>>),Install(R<()>),Move(R<PathBuf>),Logs(R<Vec<Value>>),Photos(R<Vec<Photo>>,bool)}
struct Shell{live:crate::live::LiveUi,owner:crate::device_admin::Panel,photos:Vec<Photo>,edit_photos:Vec<Photo>,logs:Vec<Value>,release:Option<crate::updater::Release>,dirty:bool,save_counter:u64,edit_counter:u64,task:bool,ready:bool,refresh:bool,last_revision:u64,last_owner:String,last:Value,report_focus:bool}
impl Shell{
 fn new()->Self{Self{live:crate::live::LiveUi::new(),owner:crate::device_admin::Panel::new(),photos:vec![],edit_photos:vec![],logs:vec![],release:None,dirty:false,save_counter:0,edit_counter:0,task:false,ready:false,refresh:true,last_revision:u64::MAX,last_owner:String::new(),last:Value::Null,report_focus:false}}
 fn state(&mut self)->Value{let mut v=self.live.web_snapshot();let count=v["save_counter"].as_u64().unwrap_or(0);if count!=self.save_counter{self.photos.clear();self.dirty=false;self.save_counter=count;}let edit=v["edit_counter"].as_u64().unwrap_or(0);if edit!=self.edit_counter{self.edit_photos.clear();self.edit_counter=edit;}if v["device_id"]==""{if let Ok(id)=crate::device::identity(){v["device_id"]=json!(id.id);}}if !v["ever_owner"].as_bool().unwrap_or(false){self.logs.clear()}v["owner"]=self.owner.web_state();v["photos"]=preview(&self.photos);v["edit_photos"]=preview(&self.edit_photos);v["logs"]=json!(self.logs);v["version"]=json!(env!("CARGO_PKG_VERSION"));v["local_path"]=json!(crate::storage::root().ok().map(|p|p.display().to_string()).unwrap_or_default());v["local_usage"]=if v["ever_owner"]==true{crate::diagnostics::usage()}else{Value::Null};v["autostart"]=json!(crate::tray::autostart().unwrap_or(false));v["wifi"]=json!(crate::network::preferred());v["update"]=self.release.as_ref().map(|r|json!({"tag":r.tag})).unwrap_or(Value::Null);v["busy"]=json!(v["busy"]==true||self.task);v}
 fn safe(&self)->bool{!self.task&&!self.dirty&&self.photos.is_empty()&&self.edit_photos.is_empty()&&self.live.ready_for_update()}
 fn task(&mut self,p:&tao::event_loop::EventLoopProxy<UserEvent>,f:impl FnOnce()->Task+Send+'static){self.task=true;let p=p.clone();std::thread::spawn(move||{let _=p.send_event(UserEvent::Task(f()));});}
 fn action(&mut self,ctx:&egui::Context,p:&tao::event_loop::EventLoopProxy<UserEvent>,v:Value)->R<String>{
  let op=v["op"].as_str().ok_or("Thiếu thao tác")?;let a=&v["p"];
  if op=="ready"{self.ready=true;self.refresh=true;self.last=Value::Null;return Ok(String::new())}if op=="report_focus"{self.report_focus=a["value"]==true;self.live.set_report_focus(self.report_focus);return Ok(String::new())}if op=="draft_dirty"{self.dirty=true;return Ok(String::new())}self.refresh=true;
  if self.task{return Err("Đang xử lý tác vụ trước".into())}
  if op.starts_with("owner_"){self.owner.web_action(ctx,op,a)?;return Ok(String::new())}
  let state=self.live.web_snapshot();let ready=state["ready"]==true;let owner=state["ever_owner"]==true;
  match op{
   "photo_add"|"edit_photo_add"|"photo_paste"|"edit_photo_paste"=>{if !ready||state["saving"]==true{return Err("Máy chưa được duyệt hoặc đang lưu".into())}let edit=op.starts_with("edit");let n=if edit{self.edit_photos.len()+a["retained"].as_u64().unwrap_or(5) as usize}else{self.photos.len()};if n>=5{return Err("Tối đa 5 ảnh".into())}if op.ends_with("paste"){self.task(p,move||Task::Photos(paste().map(|v|vec![v]),edit));}else{let Some(paths)=rfd::FileDialog::new().add_filter("Ảnh",&["jpg","jpeg","png","webp"]).pick_files()else{return Ok(String::new())};if paths.len()>5-n{return Err("Tối đa 5 ảnh".into())}self.task(p,move||Task::Photos(paths.into_iter().map(photo).collect(),edit));}}
   "photo_remove"|"edit_photo_remove"=>{if state["saving"]==true{return Err("Đang lưu".into())}let i=a["index"].as_u64().ok_or("Thiếu vị trí ảnh")? as usize;let list=if op=="photo_remove"{&mut self.photos}else{&mut self.edit_photos};if i>=list.len(){return Err("Ảnh không tồn tại".into())}list.remove(i);self.dirty=true;}
   "edit_photo_clear"=>{self.edit_photos.clear();}
   "autostart"=>{crate::tray::set_autostart(a["value"].as_bool().ok_or("Thiếu giá trị")?)?;}
   "wifi"=>{if !self.live.network_change_allowed(){return Err("Đang đồng bộ".into())}crate::network::set_preferred(a["value"].as_bool().ok_or("Thiếu giá trị")?)?;self.live.network_changed(ctx);}
   "probe"=>self.task(p,||Task::Message(crate::probe())),
   "drive"=>crate::diagnostics::open_url("https://drive.google.com/drive/folders/16jDCy5_Z1X5cKJyNPR1rn_ZqbExQSAeC")?,
   "local"=>crate::diagnostics::open_dir(&crate::storage::root()?)?,
   "resources"=>self.task(p,||Task::Message(crate::diagnostics::resources().map(|x|x.to_string()))),
   "relocate"=>{if !self.safe(){return Err("Hoàn tất bản nháp và đồng bộ trước khi đổi nơi lưu".into())}let Some(dir)=rfd::FileDialog::new().pick_folder()else{return Ok(String::new())};if rfd::MessageDialog::new().set_title("Xác nhận sao chép").set_description("Sao chép dữ liệu Rust, giữ nguyên dữ liệu cũ và đóng ứng dụng?").set_buttons(rfd::MessageButtons::YesNo).show()==rfd::MessageDialogResult::Yes{self.task(p,move||Task::Move(crate::storage::relocate(&dir)));}}
   "update"=>self.task(p,||Task::Release(crate::updater::check())),
   "install"=>{if !self.safe()||a["confirmed"]!=true||!crate::migration::inspect().is_ok_and(|s|s.safe()){return Err("Hoàn tất đồng bộ Rust và hàng đợi C# trước khi cập nhật".into())}let release=self.release.clone().ok_or("Chưa có bản cập nhật")?;self.task(p,move||Task::Install(crate::updater::stage(&release)));}
   "logs_drive"=>{if !owner{return Err("Không có quyền nhật ký".into())}crate::diagnostics::open_url("https://drive.google.com/drive/folders/1Z19VgAAmCN1u7z_xSSztx9IVuq3kFSlK")?;}
   "logs"=>{if !owner{return Err("Không có quyền nhật ký".into())}let uid=state["device_id"].as_str().ok_or("Thiếu ID")?.to_owned();self.task(p,move||Task::Logs(logs(&uid)));}
   "sku_export"=>{if !ready{return Err("Máy chưa được duyệt".into())}let Some(path)=rfd::FileDialog::new().add_filter("Excel",&["xlsx"]).set_file_name("Danh-muc-SKU.xlsx").save_file()else{return Ok(String::new())};let items=state["products"].as_array().cloned().unwrap_or_default();self.task(p,move||Task::Message((||->R<String>{let mut w=rust_xlsxwriter::Workbook::new();let s=w.add_worksheet();for (c,h) in ["SKU","Tên sản phẩm","Base Units","Lần gần nhất thấy","File nguồn"].iter().enumerate(){s.write_string(0,c as u16,*h).map_err(err)?;}for (i,v) in items.iter().enumerate(){for (c,k) in ["sku","product_name","base_unit","last_seen_at","source_file"].iter().enumerate(){s.write_string(i as u32+1,c as u16,v[*k].as_str().unwrap_or("")).map_err(err)?;}}w.save(path).map_err(err)?;Ok("Đã xuất danh mục".into())})()));}
   _=>{let paths=match op{"save"=>self.photos.iter().map(|v|v.path.clone()).collect(),"edit"=>self.edit_photos.iter().map(|v|v.path.clone()).collect(),_=>vec![]};self.live.web_action(ctx,op,a,paths)?;}
  }Ok(String::new())
 }
}
pub fn run(auto:bool,test:Option<PathBuf>)->R<()>{
 let event_loop=EventLoopBuilder::<UserEvent>::with_user_event().build();let proxy=event_loop.create_proxy();
 let window=WindowBuilder::new().with_title(concat!("PICKFACE DAMAGE 1291 | v",env!("CARGO_PKG_VERSION"))).with_inner_size(LogicalSize::new(1440.,900.)).with_min_inner_size(LogicalSize::new(980.,680.)).with_window_icon(Icon::from_rgba(crate::icon_art::rgba(64),64,64).ok()).build(&event_loop).map_err(err)?;
 let ipc=proxy.clone();let view=wry::WebViewBuilder::new().with_html(html()).with_ipc_handler(move|r:wry::http::Request<String>|{if r.body().len()<=256*1024{let _=ipc.send_event(UserEvent::Ipc(r.body().clone()));}}).with_navigation_handler(|u|u=="about:blank"||u.starts_with("data:text/html")).with_new_window_req_handler(|_|false).build(&window).map_err(err)?;
 let ctx=egui::Context::default();let wake=proxy.clone();ctx.set_request_repaint_callback(move|r|{if r.delay.is_zero(){let _=wake.send_event(UserEvent::Wake);}});
 let hwnd=match window.window_handle().map_err(err)?.as_raw(){RawWindowHandle::Win32(w)=>w.hwnd.get(),_=>return Err("Thiếu HWND".into())};
 let tray=if test.is_some(){None}else{Some(crate::tray::Tray::new(&ctx,hwnd)?)};let mut hidden=auto&&tray.is_some();if hidden{window.set_visible(false)}
 let mut shell=Shell::new();let started=Instant::now();let mut test_sent=false;
 event_loop.run(move|event,_,control|{*control=ControlFlow::WaitUntil(Instant::now()+Duration::from_millis(if hidden{1000}else{400}));match event{
  Event::WindowEvent{event:WindowEvent::CloseRequested,..}=>{if tray.is_some(){shell.owner.forget();shell.live.set_report_focus(false);window.set_visible(false);hidden=true;}else if shell.safe(){*control=ControlFlow::Exit;}},
  Event::UserEvent(UserEvent::Ipc(s))=>{if let Ok(v)=serde_json::from_str::<Value>(&s){if let Some(path)=&test{if v["op"]=="ready"&&!test_sent{test_sent=true;let fixture=json!({"ready":true,"entry_allowed":true,"read_allowed":true,"import_allowed":true,"busy":false,"saving":false,"ever_owner":false,"offline":false,"machine_name":"TEST-PC","device_id":"test","reports":[{"report_id":"test-report","sku":"10000001","product_name":"TEST SKU","quantity":3,"base_unit":"HỘP","location":"LTA 01.02","shift":"Ca 1","occurred_date":"2026-12-06","hour":9,"minute":31,"created_at":chrono::Utc::now().to_rfc3339(),"created_by":"test","version":1,"_images":[]}],"products":[{"sku":"10000001","product_name":"TEST SKU","base_unit":"HỘP"}],"pending":[],"edits":[],"trash":[],"history":[],"logs":[],"photos":[],"owner":{"devices":[]},"version":env!("CARGO_PKG_VERSION"),"save_counter":0,"edit_counter":0,"status":"TEST"});
 let script=format!("window.pfdApply({});{}",literal(&fixture),r#"
 const checks={visible:document.body.style.visibility==='visible',tabs:document.querySelectorAll('.tab:not([hidden])').length,version:document.querySelector('.version').textContent};
 document.querySelector('#sku').value='10000001';document.querySelector('#sku').dispatchEvent(new Event('input',{bubbles:true}));checks.sku=document.querySelector('#entry input[readonly]').value==='TEST SKU';
 document.querySelector('[data-tab=reports]').click();checks.reports=document.querySelector('#reportsRows').textContent.includes('TEST SKU');document.querySelector('[data-action=select_all]').click();checks.selection=document.querySelector('#selection').textContent.includes('1');
 document.querySelector('[data-action=delete_selected]').click();checks.confirm=document.querySelector('#modal').classList.contains('open');document.querySelector('[data-action=close]').click();
 document.querySelector('[data-tab=skuTab]').click();checks.catalog=document.querySelector('#skuRows').textContent.includes('TEST SKU');
 document.querySelector('[data-tab=settings]').click();checks.settings=document.querySelectorAll('#settings .card').length===7;
 document.querySelector('[data-tab=owner]').click();checks.owner_locked=document.querySelector('#ownerEmpty').hidden===false;
 window.ipc.postMessage(JSON.stringify({op:'test_dom',p:checks}));"#);
 if view.evaluate_script(&script).is_err(){std::process::exit(3);}
 }else if v["op"]=="test_dom"{let ok=v["p"]["tabs"]==6&&v["p"]["version"]==concat!("v",env!("CARGO_PKG_VERSION"))&&["visible","sku","reports","selection","confirm","catalog","settings","owner_locked"].iter().all(|k|v["p"][*k]==true);let _=std::fs::write(path,json!({"ok":ok,"dom":v["p"],"live_writes":false}).to_string());std::process::exit(if ok{0}else{1});}}else{result(&view,shell.action(&ctx,&proxy,v));}}},
  Event::UserEvent(UserEvent::Task(t))=>{shell.task=false;shell.refresh=true;match t{Task::Message(r)=>result(&view,r),Task::Release(r)=>match r{Ok(v)=>{shell.release=v;result(&view,Ok(if shell.release.is_some(){"Có bản cập nhật".into()}else{"Đang ở bản mới nhất".into()}));},Err(e)=>result(&view,Err(e))},Task::Install(r)=>match r{Ok(())=>{shell.owner.forget();*control=ControlFlow::Exit;},Err(e)=>result(&view,Err(e))},Task::Move(r)=>match r{Ok(_)=>{shell.owner.forget();*control=ControlFlow::Exit;},Err(e)=>result(&view,Err(e))},Task::Logs(r)=>match r{Ok(v)=>shell.logs=v,Err(e)=>result(&view,Err(e))},Task::Photos(r,edit)=>match r{Ok(v)=>{if edit{shell.edit_photos.extend(v)}else{shell.photos.extend(v)}shell.dirty=true;},Err(e)=>result(&view,Err(e))}}},
  Event::MainEventsCleared=>{if test.is_some(){if started.elapsed()>Duration::from_secs(30){std::process::exit(2)}return}
   while let Some(cmd)=tray.as_ref().and_then(|v|v.next()){match cmd{crate::tray::Command::Open=>{hidden=false;shell.refresh=true;shell.live.set_report_focus(shell.report_focus);window.set_visible(true);window.set_focus();},crate::tray::Command::Exit=>{if !shell.task&&shell.live.idle_for_exit(){if shell.safe()||rfd::MessageDialog::new().set_title("Thoát").set_description("Thoát ứng dụng? Dữ liệu đã lưu được giữ, bản nháp chưa lưu có thể mất.").set_buttons(rfd::MessageButtons::YesNo).show()==rfd::MessageDialogResult::Yes{shell.owner.forget();*control=ControlFlow::Exit;return;}}else{result(&view,Err("Đang xử lý, chưa thể thoát".into()));}}}}
   let _=ctx.run(egui::RawInput::default(),|ctx|{if !shell.task{shell.live.tick(ctx);}let old=shell.owner.web_state()["trash_revision"].clone();shell.owner.tick(ctx);if shell.owner.web_state()["trash_revision"]!=old{shell.live.refresh_after_owner_trash();}});
   if shell.ready&&!hidden{
    let owner=shell.owner.web_state();let mut signature=owner.clone();signature["remaining"]=Value::Null;let signature=signature.to_string();let rev=shell.live.web_revision();
    if shell.refresh||rev!=shell.last_revision||signature!=shell.last_owner{let v=shell.state();let patch=state_patch(&shell.last,&v);if patch.as_object().is_some_and(|m|m.is_empty())||view.evaluate_script(&format!("window.pfdApply({})",literal(&patch))).is_ok(){shell.last=v;shell.refresh=false;shell.last_revision=rev;shell.last_owner=signature;}}
    if let Some(img)=shell.live.web_take_image(){let _=view.evaluate_script(&format!("window.pfdImage({})",literal(&json!(img))));}
   }
  },_=>{}
 }});
}
