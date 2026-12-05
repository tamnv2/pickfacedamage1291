#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod live;
mod queue;
mod export;
mod cache;
mod import;
mod migration;
mod updater;
mod secure;
mod selftest;
mod diagnostics;
mod storage;
mod network;
use eframe::egui;
use std::{sync::mpsc,time::{Duration,Instant}};
fn main() -> eframe::Result<()> {
 let args:Vec<_>=std::env::args_os().collect();
 if args.get(1).and_then(|x|x.to_str())==Some("--apply-update"){
  if let Err(e)=updater::apply(&args){let _=rfd::MessageDialog::new().set_title("Không cập nhật được").set_description(&e).set_level(rfd::MessageLevel::Error).show();}
  return Ok(())
 }
 if args.get(1).and_then(|x|x.to_str())==Some("--self-test"){
  let result=args.get(2).ok_or("Thiếu thư mục kiểm tra".to_owned()).and_then(|p|selftest::run(std::path::Path::new(p)));
  if let Err(e)=result{eprintln!("{e}");std::process::exit(1)}return Ok(())
 }
 let _instance=match storage::instance_lock(){Ok(f)=>f,Err(e)=>{let _=rfd::MessageDialog::new().set_title("Không mở được phần mềm").set_description(&e).set_level(rfd::MessageLevel::Error).show();return Ok(())}};
 if let Err(e)=storage::root(){let _=rfd::MessageDialog::new().set_title("Không mở được dữ liệu local").set_description(&e).set_level(rfd::MessageLevel::Error).show();return Ok(())}
 let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([540.,520.]).with_min_inner_size([520.,500.]),..Default::default()};
 eframe::run_native(concat!("PICKFACE DAMAGE 1291 | v",env!("CARGO_PKG_VERSION")),options,Box::new(|cc|{
  configure_style(&cc.egui_ctx);
  let (tx,rx)=mpsc::channel();let ctx=cc.egui_ctx.clone();
  std::thread::spawn(move||{let _=tx.send(migration::inspect());ctx.request_repaint();});
  Ok(Box::new(App{live:live::LiveUi::new(),dark:false,tab:false,legacy:None,legacy_rx:Some(rx),probe_status:"Chưa kiểm tra".into(),probe_rx:None,release:None,update_status:"Chưa kiểm tra cập nhật".into(),update_rx:None,update_confirm:false,install_rx:None,resource_rx:None,resources:None,move_rx:None,move_target:None,move_status:String::new(),was_logged_in:false}))
 }))
}
fn configure_style(ctx:&egui::Context){  let mut fonts=egui::FontDefinitions::default();
  if let Ok(bytes)=std::fs::read(r"C:\Windows\Fonts\segoeui.ttf"){
   fonts.font_data.insert("segoe".into(),std::sync::Arc::new(egui::FontData::from_owned(bytes)));
   fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0,"segoe".into());
  }
  ctx.set_fonts(fonts);let mut visuals=egui::Visuals::light();visuals.panel_fill=egui::Color32::from_rgb(245,245,245);visuals.window_fill=egui::Color32::from_rgb(245,245,245);visuals.extreme_bg_color=egui::Color32::WHITE;visuals.selection.bg_fill=egui::Color32::from_rgb(190,220,249);ctx.set_visuals(visuals);let mut style=(*ctx.style()).clone();style.spacing.item_spacing=egui::vec2(10.,8.);style.spacing.button_padding=egui::vec2(12.,7.);style.spacing.interact_size=egui::vec2(40.,30.);style.text_styles.insert(egui::TextStyle::Body,egui::FontId::proportional(14.));style.text_styles.insert(egui::TextStyle::Button,egui::FontId::proportional(14.));style.text_styles.insert(egui::TextStyle::Heading,egui::FontId::proportional(21.));ctx.set_style(style);
}
#[cfg(test)]mod ui_evidence;
fn probe()->Result<String,String>{
 let cfg:serde_json::Value=serde_json::from_str(include_str!("../../runtime-config.json")).map_err(|_|"Cấu hình sai")?;
 let u=reqwest::Url::parse(cfg["google_gateway_url"].as_str().ok_or("Thiếu URL")?).map_err(|_|"URL sai")?;
 if u.scheme()!="https"||u.host_str()!=Some("script.google.com")||!u.path().starts_with("/macros/s/")||!u.path().ends_with("/exec")||u.port().is_some()||!u.username().is_empty()||u.password().is_some()||u.query().is_some()||u.fragment().is_some(){return Err("Gateway ngoài phạm vi".into())}
 let route=network::route_now()?;
 let builder=reqwest::blocking::Client::builder().connect_timeout(Duration::from_secs(8)).timeout(Duration::from_secs(15)).redirect(reqwest::redirect::Policy::custom(|a|{
  if a.previous().len()<4&&a.url().scheme()=="https"&&matches!(a.url().host_str(),Some("script.google.com"|"script.googleusercontent.com"))&&a.url().port().is_none(){a.follow()}else{a.stop()}
 }));
 let c=network::build(builder,&route)?;
 let start=Instant::now();let r=c.post(u).json(&serde_json::json!({"action":"gateway_info","payload":{}})).send().map_err(|_|"Gateway không phản hồi")?;
 if !r.status().is_success(){return Err(format!("HTTP {}",r.status().as_u16()));}
 let j:serde_json::Value=r.json().map_err(|_|"Phản hồi Gateway không hợp lệ")?;if j["ok"]!=true{return Err("Gateway trả lỗi".into())}
 Ok(format!("Gateway {} | {} ms | {}",j["version"].as_str().unwrap_or("?"),start.elapsed().as_millis(),c.route_label()))
}
struct App{live:live::LiveUi,dark:bool,tab:bool,legacy:Option<Result<migration::LegacyState,String>>,legacy_rx:Option<mpsc::Receiver<Result<migration::LegacyState,String>>>,probe_status:String,probe_rx:Option<mpsc::Receiver<Result<String,String>>>,release:Option<updater::Release>,update_status:String,update_rx:Option<mpsc::Receiver<Result<Option<updater::Release>,String>>>,update_confirm:bool,install_rx:Option<mpsc::Receiver<Result<(),String>>>,resource_rx:Option<mpsc::Receiver<Result<serde_json::Value,String>>>,resources:Option<Result<serde_json::Value,String>>,move_rx:Option<mpsc::Receiver<Result<std::path::PathBuf,String>>>,move_target:Option<std::path::PathBuf>,move_status:String,was_logged_in:bool}
impl eframe::App for App{
 fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
  if let Some(rx)=&self.legacy_rx{match rx.try_recv(){Ok(r)=>{self.legacy=Some(r);self.legacy_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.legacy=Some(Err("Kiểm tra CSDL bị gián đoạn".into()));self.legacy_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.probe_rx{match rx.try_recv(){Ok(r)=>{self.probe_status=r.unwrap_or_else(|e|e);self.probe_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.probe_status="Kiểm tra bị gián đoạn".into();self.probe_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.update_rx{match rx.try_recv(){Ok(Ok(r))=>{self.update_status=if let Some(x)=&r{format!("Có bản {}",x.tag)}else{"Không có bản Stable mới hơn".into()};self.release=r;self.update_rx=None;},Ok(Err(e))=>{self.update_status=e;self.update_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.update_status="Kiểm tra cập nhật bị gián đoạn".into();self.update_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.install_rx{match rx.try_recv(){Ok(Ok(()))=>{self.install_rx=None;ctx.send_viewport_cmd(egui::ViewportCommand::Close);},Ok(Err(e))=>{self.update_status=e;self.install_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.update_status="Tải cập nhật bị gián đoạn".into();self.install_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.resource_rx{match rx.try_recv(){Ok(r)=>{self.resources=Some(r);self.resource_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.resource_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.move_rx{match rx.try_recv(){Ok(Ok(path))=>{self.move_status=format!("Đã sao chép và xác minh dữ liệu tại {}. Mở lại ứng dụng để sử dụng nơi mới; dữ liệu cũ vẫn giữ nguyên.",path.display());let _=rfd::MessageDialog::new().set_title("Đã thay đổi nơi lưu trữ").set_description(&self.move_status).show();ctx.send_viewport_cmd(egui::ViewportCommand::Close);return;},Ok(Err(e))=>{self.move_status=e;self.move_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.move_status="Sao chép gián đoạn; nơi cũ không đổi".into();self.move_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if self.move_rx.is_some(){egui::CentralPanel::default().show(ctx,|ui|{ui.spinner();ui.label("Đang sao chép và xác minh nơi lưu trữ...");});return;}
  self.live.tick(ctx);
  let logged=self.live.logged_in();if logged!=self.was_logged_in{self.was_logged_in=logged;self.tab=false;if logged{ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(980.,680.)));ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1280.,860.)));}else{ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::vec2(520.,500.)));ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(540.,520.)));}}
  if self.install_rx.is_some(){egui::CentralPanel::default().show(ctx,|ui|{ui.spinner();ui.label("Đang tải và xác minh gói cập nhật...");});return;}
  egui::TopBottomPanel::top("header").show(ctx,|ui|{
   if self.live.logged_in(){
    ui.horizontal_wrapped(|ui|{ui.heading("CẬP NHẬT HƯ HỎNG PICKFACE 1291");ui.label(self.live.header_status());ui.label(concat!("v",env!("CARGO_PKG_VERSION")));});
    if ctx.input(|i|i.viewport().maximized.unwrap_or(false)){ui.label("Thiết kế và phát triển bởi: tamnv2 - Chuyên viên Pick Pack 1291");}
    self.live.tabs(ui,ctx,&mut self.tab);
   }else{ui.horizontal(|ui|{if ui.selectable_label(!self.tab,"Đăng nhập").clicked(){self.tab=false;}if ui.selectable_label(self.tab,"Cài đặt / cập nhật").clicked(){self.tab=true;}ui.label(concat!("v",env!("CARGO_PKG_VERSION")));});}
   if let Some(r)=&self.legacy{match r{Ok(s) if !s.safe()=>{ui.colored_label(egui::Color32::from_rgb(185,110,35),s.text());},Err(e)=>{ui.colored_label(egui::Color32::from_rgb(185,110,35),e);},_=>{}}}
  });
  egui::CentralPanel::default().show(ctx,|ui|{
   if !self.tab{egui::ScrollArea::vertical().id_salt("legacy_body").show(ui,|ui|self.live.show(ui,ctx));}else{
    ui.heading("Cài đặt");ui.group(|ui|{ui.strong("Google Drive / Google Sheet");ui.label("Kết nối Internet thông thường");
     let mut prefer=network::preferred();
     let can_change=self.live.network_change_allowed()&&self.probe_rx.is_none()&&self.update_rx.is_none()&&self.install_rx.is_none();
     if ui.add_enabled(can_change,egui::Checkbox::new(&mut prefer,"Ưu tiên Wi-Fi khi kết nối đồng thời mạng dây")).changed(){
      self.probe_status=match network::set_preferred(prefer){Ok(())=>if prefer{"Đã bật ưu tiên Wi-Fi cho kết nối mới".into()}else{"Đã chọn mạng mặc định của máy".into()},Err(e)=>e};
     }
     ui.label("Chỉ bật với Wi-Fi và Internet được IT cho phép. Nếu Windows có proxy/PAC hoặc tự dò proxy, dùng mạng mặc định để giữ chính sách. Không đổi cấu hình Windows.");
    if ui.add_enabled(self.probe_rx.is_none(),egui::Button::new("Kiểm tra Gateway")).clicked(){let (tx,rx)=mpsc::channel();self.probe_rx=Some(rx);self.probe_status="Đang kiểm tra".into();let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(probe());ctx.request_repaint();});}
    ui.label(&self.probe_status);if ui.button("Mở thư mục Google Drive").clicked(){let _=diagnostics::open_url("https://drive.google.com/drive/folders/16jDCy5_Z1X5cKJyNPR1rn_ZqbExQSAeC");}});
    self.live.settings_session(ui,ctx);ui.separator();ui.heading("Dữ liệu trên máy");
    match &self.legacy{Some(Ok(s))=>{ui.label(s.text());},Some(Err(e))=>{ui.label(e);},None=>{ui.spinner();}}
    if ui.add_enabled(self.legacy_rx.is_none(),egui::Button::new("Kiểm tra lại")).clicked(){let (tx,rx)=mpsc::channel();self.legacy_rx=Some(rx);let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(migration::inspect());ctx.request_repaint();});}
    ui.label("Chỉ đọc SQLite cũ; không sửa, di chuyển hoặc xóa dữ liệu.");
    if let Ok(path)=diagnostics::root(){ui.label(path.display().to_string());if ui.button("Mở thư mục dữ liệu local").clicked(){let _=diagnostics::open_dir(&path);}}
    if ui.add_enabled(self.live.ready_for_update()&&self.install_rx.is_none()&&self.resource_rx.is_none(),egui::Button::new("Thay đổi nơi lưu trữ")).clicked(){self.move_target=rfd::FileDialog::new().pick_folder();}
    if let Some(target)=self.move_target.clone(){ui.label(format!("Sao chép toàn bộ dữ liệu Rust sang {}? Giữ nguyên dữ liệu cũ; ứng dụng sẽ đóng sau khi xác minh.",target.display()));ui.horizontal(|ui|{if ui.add_enabled(self.live.ready_for_update(),egui::Button::new("Xác nhận chuyển")).clicked(){self.move_target=None;let(tx,rx)=mpsc::channel();self.move_rx=Some(rx);let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(storage::relocate(&target));ctx.request_repaint();});}if ui.button("Hủy").clicked(){self.move_target=None;}});}
    if !self.move_status.is_empty(){ui.label(&self.move_status);}
    ui.group(|ui|{ui.strong("Dung lượng và tài nguyên phần mềm");if ui.add_enabled(self.resource_rx.is_none(),egui::Button::new("Làm mới dung lượng / RAM")).clicked(){let(tx,rx)=mpsc::channel();self.resource_rx=Some(rx);let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(diagnostics::resources());ctx.request_repaint();});}if let Some(r)=&self.resources{match r{Ok(v)=>{egui::Grid::new("resources").show(ui,|ui|{for (k,label) in [("total","Dung lượng phát sinh"),("database","Cơ sở dữ liệu"),("images","Ảnh"),("logs","Logs"),("ram","RAM đang sử dụng")]{ui.label(label);ui.label(v[k].as_u64().map(diagnostics::human).unwrap_or_else(||"-".into()));ui.end_row();}});},Err(e)=>{ui.label(e);}}}});
    ui.separator();ui.heading("Cập nhật phần mềm");
    if ui.add_enabled(self.update_rx.is_none()&&self.install_rx.is_none(),egui::Button::new("Kiểm tra bản chính thức trên GitHub")).clicked(){let (tx,rx)=mpsc::channel();self.update_rx=Some(rx);self.update_status="Đang kiểm tra".into();self.release=None;let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(updater::check());ctx.request_repaint();});}
    ui.label(&self.update_status);if ui.button("Mở GitHub Releases").clicked(){let _=diagnostics::open_url("https://github.com/tamnv2/pickfacedamage1291/releases");}
    if let Some(r)=self.release.clone(){ui.label(&r.notes);let ready=self.live.ready_for_update()&&self.legacy.as_ref().is_some_and(|x|x.as_ref().is_ok_and(|s|s.safe()))&&self.install_rx.is_none();
     if !ready{ui.label("Đăng xuất và đồng bộ hết dữ liệu local trước khi cập nhật.");}
     if ui.add_enabled(ready,egui::Button::new(format!("Cập nhật {}",r.tag))).clicked(){self.update_confirm=true;}
     if self.update_confirm{ui.horizontal(|ui|{ui.label("Tải trực tiếp GitHub, kiểm tra SHA-256, giữ bản sao EXE cũ và khởi động lại?");
      if ui.add_enabled(ready,egui::Button::new("Xác nhận")).clicked(){self.update_confirm=false;let (tx,rx)=mpsc::channel();self.install_rx=Some(rx);self.update_status="Đang tải và xác minh".into();let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(updater::stage(&r));ctx.request_repaint();});}
      if ui.button("Hủy").clicked(){self.update_confirm=false;}
     });}
    }
   }
  });
 }
}
