#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod live;
mod queue;
mod export;
mod cache;
mod local_store;
mod full_sync;
mod import;
mod migration;
mod updater;
mod secure;
mod selftest;
mod diagnostics;
mod storage;
mod network;
mod network_check;
mod device;
mod device_admin;
mod tray;
mod icon_art;
mod design;
#[cfg(all(windows,feature="webview"))]mod webview;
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
 if matches!(args.get(1).and_then(|x|x.to_str()),Some("--tray-self-test"|"--tray-eframe-test")){
  let Some(output)=args.get(2)else{std::process::exit(1)};let p=std::path::Path::new(output);
  let result=if args[1]=="--tray-eframe-test"{tray::eframe_lifecycle_test(p)}else{tray::lifecycle_test(p)};
  if let Err(e)=result{if !p.exists(){let _=std::fs::write(p,serde_json::to_vec_pretty(&serde_json::json!({"ok":false,"error":e,"live_writes":false})).unwrap_or_default());}std::process::exit(1)}return Ok(())
 }
 if args.get(1).and_then(|x|x.to_str())==Some("--network-check"){
  let result=args.get(2).ok_or("Thiếu thư mục kiểm tra".to_owned()).and_then(|p|network_check::run(std::path::Path::new(p)));
  if !matches!(result,Ok(true)){std::process::exit(1)}return Ok(())
 }
 #[cfg(all(windows,feature="webview"))]
 if args.get(1).and_then(|x|x.to_str())==Some("--webview-self-test"){let Some(p)=args.get(2)else{std::process::exit(1)};if let Err(e)=webview::run(false,Some(std::path::PathBuf::from(p))){eprintln!("{e}");std::process::exit(1)}return Ok(())}
 let _instance=match storage::instance_lock(){Ok(f)=>f,Err(e)=>{let _=rfd::MessageDialog::new().set_title("Không mở được phần mềm").set_description(&e).set_level(rfd::MessageLevel::Error).show();return Ok(())}};
 match storage::apply_pending(){Ok(Some(message))=>{let _=rfd::MessageDialog::new().set_title("Di chuyển dữ liệu").set_description(&message).show();},Ok(None)=>{},Err(e)=>{let _=rfd::MessageDialog::new().set_title("Không hoàn tất di chuyển dữ liệu").set_description(format!("{e}\nKiểm tra lại nơi lưu trước khi thao tác.")).set_level(rfd::MessageLevel::Error).show();}}
 if let Err(e)=storage::root(){let _=rfd::MessageDialog::new().set_title("Không mở được dữ liệu local").set_description(&e).set_level(rfd::MessageLevel::Error).show();return Ok(())}
 let auto=args.get(1).and_then(|v|v.to_str())==Some("--autostart");
 #[cfg(all(windows,feature="webview"))]
 {if let Err(e)=webview::run(auto,None){let _=rfd::MessageDialog::new().set_title("Không mở được Pickface Damage 1291").set_description(format!("Cần Microsoft Edge WebView2 Runtime và khay hệ thống Windows. {e}")).show();}return Ok(())}
 #[cfg(not(all(windows,feature="webview")))]
 {
 let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1408.,1006.]).with_min_inner_size([980.,680.]).with_icon(std::sync::Arc::new(egui::IconData{rgba:icon_art::rgba(64),width:64,height:64})),..Default::default()};
 eframe::run_native(concat!("PICKFACE DAMAGE 1291 | v",env!("CARGO_PKG_VERSION")),options,Box::new(move |cc|{
  configure_style(&cc.egui_ctx);
  let (tx,rx)=mpsc::channel();let ctx=cc.egui_ctx.clone();
  std::thread::spawn(move||{let _=tx.send(migration::inspect());ctx.request_repaint();});
  let (tray,tray_status)=match tray::hwnd(cc).and_then(|h|tray::Tray::new(&cc.egui_ctx,h)){Ok(v)=>(Some(v),String::new()),Err(e)=>(None,format!("Khay hệ thống không khả dụng: {e}"))};
  let hidden=auto&&tray.is_some();if hidden{if let Some(t)=&tray{t.hide();}}
  Ok(Box::new(App{tray,tray_status,hidden,allow_close:false,exit_confirm:false,autostart:tray::autostart().unwrap_or(false),owner:device_admin::Panel::new(),live:live::LiveUi::new(),dark:false,tab:false,legacy:None,legacy_rx:Some(rx),probe_status:"Chưa kiểm tra".into(),probe_rx:None,release:None,update_status:"Chưa kiểm tra cập nhật".into(),update_rx:None,update_confirm:false,install_rx:None,resource_rx:None,resources:None,move_rx:None,move_target:None,move_status:String::new(),was_logged_in:false}))
 }))
 }
}
fn configure_style(ctx:&egui::Context){  let mut fonts=egui::FontDefinitions::default();
  if let Ok(bytes)=std::fs::read(r"C:\Windows\Fonts\segoeui.ttf"){
   fonts.font_data.insert("segoe".into(),std::sync::Arc::new(egui::FontData::from_owned(bytes)));
   fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0,"segoe".into());
  }
  let mut bold=fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
  if let Ok(bytes)=std::fs::read(r"C:\Windows\Fonts\seguisb.ttf"){fonts.font_data.insert("segoe-semibold".into(),std::sync::Arc::new(egui::FontData::from_owned(bytes)));bold.insert(0,"segoe-semibold".into());}
  fonts.families.insert(egui::FontFamily::Name("pfd-semibold".into()),bold);
  ctx.set_fonts(fonts);
  let mut v=egui::Visuals::light();v.panel_fill=design::BG;v.window_fill=egui::Color32::WHITE;v.extreme_bg_color=egui::Color32::WHITE;v.faint_bg_color=egui::Color32::from_rgb(243,245,248);v.override_text_color=Some(design::TEXT);v.selection.bg_fill=egui::Color32::from_rgb(202,226,250);v.selection.stroke=egui::Stroke::new(1_f32,design::BLUE);v.window_corner_radius=egui::CornerRadius::same(7);v.window_stroke=egui::Stroke::new(1_f32,design::BORDER);v.window_shadow=egui::Shadow{offset:[0,5],blur:14,spread:1,color:egui::Color32::from_black_alpha(45)};v.clip_rect_margin=0.;
  for w in [&mut v.widgets.inactive,&mut v.widgets.hovered,&mut v.widgets.active,&mut v.widgets.noninteractive]{w.corner_radius=egui::CornerRadius::same(4);w.bg_stroke=egui::Stroke::new(1_f32,design::BORDER);w.fg_stroke=egui::Stroke::new(1_f32,design::TEXT);}
  v.widgets.inactive.weak_bg_fill=egui::Color32::from_rgb(248,249,251);v.widgets.hovered.weak_bg_fill=egui::Color32::from_rgb(229,241,251);v.widgets.active.weak_bg_fill=egui::Color32::from_rgb(212,231,252);ctx.set_visuals(v);
  let mut style=(*ctx.style()).clone();style.spacing.item_spacing=egui::vec2(12.,10.);style.spacing.button_padding=egui::vec2(14.,8.);style.spacing.interact_size=egui::vec2(40.,36.);style.spacing.text_edit_width=220.;style.spacing.window_margin=egui::Margin::same(12);style.text_styles.insert(egui::TextStyle::Body,egui::FontId::proportional(17.));style.text_styles.insert(egui::TextStyle::Button,egui::FontId::proportional(17.));style.text_styles.insert(egui::TextStyle::Heading,egui::FontId::proportional(21.));style.animation_time=0.;ctx.set_style(style);
}
#[cfg(test)]mod ui_evidence;
fn probe()->Result<String,String>{
 let describe=|name:&str,result:Result<serde_json::Value,String>|->String{
  match result{Ok(r)=>{let e=&r["connection"];let route=match e["route"].as_str(){Some("wifi_ipv4")=>"Wi-Fi IPv4 đã xác minh socket",Some("approved_proxy")=>"Proxy loopback (chưa xác minh card vật lý)",_=>"Mạng mặc định (chưa xác minh card)"};format!("{name}: OK · {} ms · {route}",r["elapsed_ms"].as_u64().unwrap_or(0))},Err(e)=>format!("{name}: {e}")}
 };
 let g=network_check::gateway();let h=network_check::github();let ok=g.is_ok()&&h.is_ok();let message=format!("{} | {}",describe("Gateway",g),describe("GitHub",h));if ok{Ok(message)}else{Err(message)}
}
struct App{tray:Option<tray::Tray>,tray_status:String,hidden:bool,allow_close:bool,exit_confirm:bool,autostart:bool,owner:device_admin::Panel,live:live::LiveUi,dark:bool,tab:bool,legacy:Option<Result<migration::LegacyState,String>>,legacy_rx:Option<mpsc::Receiver<Result<migration::LegacyState,String>>>,probe_status:String,probe_rx:Option<mpsc::Receiver<Result<String,String>>>,release:Option<updater::Release>,update_status:String,update_rx:Option<mpsc::Receiver<Result<Option<updater::Release>,String>>>,update_confirm:bool,install_rx:Option<mpsc::Receiver<Result<(),String>>>,resource_rx:Option<mpsc::Receiver<Result<serde_json::Value,String>>>,resources:Option<Result<serde_json::Value,String>>,move_rx:Option<mpsc::Receiver<Result<std::path::PathBuf,String>>>,move_target:Option<std::path::PathBuf>,move_status:String,was_logged_in:bool}
impl eframe::App for App{
 fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
  if ctx.input(|i|i.viewport().close_requested())&&!self.allow_close&&self.tray.is_some(){ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);self.owner.forget();self.hidden=true;if let Some(t)=&self.tray{t.hide();}}
  while let Some(command)=self.tray.as_ref().and_then(|t|t.next()){
   match command{
    tray::Command::Open=>{self.hidden=false;ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));ctx.send_viewport_cmd(egui::ViewportCommand::Focus);}
    tray::Command::Exit=>{self.hidden=false;ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
     if self.live.can_exit()&&self.install_rx.is_none()&&self.move_rx.is_none(){self.owner.forget();self.allow_close=true;ctx.send_viewport_cmd(egui::ViewportCommand::Close);return;}
     if self.live.idle_for_exit()&&self.install_rx.is_none()&&self.move_rx.is_none(){self.exit_confirm=true;}else{self.tray_status="Đang lưu hoặc đồng bộ. Chưa thể thoát an toàn; thử lại khi thao tác hoàn tất.".into();}
    }
   }
  }
  if let Some(rx)=&self.legacy_rx{match rx.try_recv(){Ok(r)=>{self.legacy=Some(r);self.legacy_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.legacy=Some(Err("Kiểm tra CSDL bị gián đoạn".into()));self.legacy_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.probe_rx{match rx.try_recv(){Ok(r)=>{self.probe_status=r.unwrap_or_else(|e|e);self.probe_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.probe_status="Kiểm tra bị gián đoạn".into();self.probe_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.update_rx{match rx.try_recv(){Ok(Ok(r))=>{self.update_status=if let Some(x)=&r{format!("Có bản {}",x.tag)}else{"Không có bản Stable mới hơn".into()};self.release=r;self.update_rx=None;},Ok(Err(e))=>{self.update_status=e;self.update_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.update_status="Kiểm tra cập nhật bị gián đoạn".into();self.update_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.install_rx{match rx.try_recv(){Ok(Ok(()))=>{self.install_rx=None;self.allow_close=true;self.owner.forget();ctx.send_viewport_cmd(egui::ViewportCommand::Close);},Ok(Err(e))=>{self.update_status=e;self.install_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.update_status="Tải cập nhật bị gián đoạn".into();self.install_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.resource_rx{match rx.try_recv(){Ok(r)=>{self.resources=Some(r);self.resource_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.resource_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if let Some(rx)=&self.move_rx{match rx.try_recv(){Ok(Ok(path))=>{self.move_status=format!("Đã lên lịch chuyển sang {}. Mở lại ứng dụng để sao chép và xác minh; dữ liệu cũ được giữ.",path.display());let _=rfd::MessageDialog::new().set_title("Đã thay đổi nơi lưu trữ").set_description(&self.move_status).show();self.allow_close=true;self.owner.forget();ctx.send_viewport_cmd(egui::ViewportCommand::Close);return;},Ok(Err(e))=>{self.move_status=e;self.move_rx=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.move_status="Sao chép gián đoạn; nơi cũ không đổi".into();self.move_rx=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}}
  if self.move_rx.is_some(){egui::CentralPanel::default().show(ctx,|ui|{ui.spinner();ui.label("Đang sao chép và xác minh nơi lưu trữ...");});return;}
  if self.install_rx.is_none()&&self.move_rx.is_none(){self.live.tick(ctx);}self.owner.tick(ctx);
  if self.hidden{ctx.request_repaint_after(Duration::from_secs(5));return;}
  if self.exit_confirm{let mut opened=true;egui::Window::new("Thoát phần mềm").open(&mut opened).anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO).collapsible(false).resizable(false).show(ctx,|ui|{ui.label("Có bản nháp chưa lưu. Thoát và bỏ bản nháp này? Dữ liệu đã lưu và hàng đợi đồng bộ vẫn được giữ nguyên.");ui.horizontal(|ui|{if ui.add_enabled(self.live.idle_for_exit()&&self.install_rx.is_none()&&self.move_rx.is_none(),design::primary("Thoát")).clicked(){self.exit_confirm=false;self.owner.forget();self.allow_close=true;ctx.send_viewport_cmd(egui::ViewportCommand::Close);}if ui.button("Hủy").clicked(){self.exit_confirm=false;}});});if !opened{self.exit_confirm=false;}}
  let logged=self.live.logged_in();if logged!=self.was_logged_in{self.was_logged_in=logged;self.tab=false;}
  if self.install_rx.is_some(){egui::CentralPanel::default().show(ctx,|ui|{ui.spinner();ui.label("Đang tải và xác minh gói cập nhật...");});return;}
  app_header(ctx,&mut self.live,&mut self.tab,&mut self.owner);
  egui::TopBottomPanel::bottom("status_strip").frame(egui::Frame::new().fill(design::HEADER).inner_margin(egui::Margin::symmetric(16,8))).show(ctx,|ui|{self.live.status_strip(ui);});
  if !self.tray_status.is_empty(){egui::TopBottomPanel::bottom("tray_warning").show(ctx,|ui|{ui.label(&self.tray_status);});}
  if let Some(r)=&self.legacy{match r{Ok(s) if !s.safe()=>{egui::TopBottomPanel::bottom("legacy_warning").show(ctx,|ui|{ui.colored_label(egui::Color32::from_rgb(185,110,35),s.text());});},Err(e)=>{egui::TopBottomPanel::bottom("legacy_warning").show(ctx,|ui|{ui.colored_label(egui::Color32::from_rgb(185,110,35),e);});},_=>{}}}
  egui::CentralPanel::default().frame(egui::Frame::new().fill(design::BG).inner_margin(egui::Margin::same(16))).show(ctx,|ui|{
   if self.owner.open{egui::ScrollArea::both().show(ui,|ui|self.owner.show(ui,ctx));}else if !self.tab{egui::ScrollArea::vertical().id_salt("legacy_body").show(ui,|ui|self.live.show(ui,ctx));}else{
    design::heading(ui,"settings","Cài đặt");
    design::panel(ui,|ui|{ui.strong("Khởi động và chạy nền");let mut enabled=self.autostart;
     if ui.checkbox(&mut enabled,"Tự khởi động cùng Windows (chạy dưới khay hệ thống)").changed(){match tray::set_autostart(enabled){Ok(())=>{self.autostart=enabled;self.tray_status="Đã lưu cài đặt khởi động.".into();},Err(e)=>self.tray_status=e}}
     ui.label("Nút X ẩn cửa sổ; nhấp đúp icon để mở lại; chuột phải → Thoát phần mềm.");ui.label(&self.tray_status);
    });design::panel(ui,|ui|{ui.strong("Google Drive / Google Sheet");ui.label("Kết nối Internet thông thường");
     let mut prefer=network::preferred();
     let can_change=self.live.network_change_allowed()&&self.probe_rx.is_none()&&self.update_rx.is_none()&&self.install_rx.is_none();
     if ui.add_enabled(can_change,egui::Checkbox::new(&mut prefer,"Ưu tiên Wi-Fi khi kết nối đồng thời mạng dây")).changed(){
      self.probe_status=match network::set_preferred(prefer){Ok(())=>{self.live.network_changed(ctx);if prefer{"Đã bật ưu tiên Wi-Fi cho kết nối mới".into()}else{"Đã chọn mạng mặc định của máy".into()}},Err(e)=>e};
     }
     ui.label("Chỉ bật với Wi-Fi và Internet được IT cho phép. Nếu Windows có proxy/PAC hoặc tự dò proxy, dùng mạng mặc định để giữ chính sách. Không đổi cấu hình Windows.");
    if ui.add_enabled(self.probe_rx.is_none(),egui::Button::new("Kiểm tra Gateway")).clicked(){let (tx,rx)=mpsc::channel();self.probe_rx=Some(rx);self.probe_status="Đang kiểm tra".into();let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(probe());ctx.request_repaint();});}
    ui.label(&self.probe_status);if ui.button("Mở thư mục Google Drive").clicked(){let _=diagnostics::open_url("https://drive.google.com/drive/folders/16jDCy5_Z1X5cKJyNPR1rn_ZqbExQSAeC");}});
    self.live.settings_session(ui,ctx);ui.separator();design::heading(ui,"box","Dữ liệu trên máy");
    match &self.legacy{Some(Ok(s))=>{ui.label(s.text());},Some(Err(e))=>{ui.label(e);},None=>{ui.spinner();}}
    if ui.add_enabled(self.legacy_rx.is_none(),egui::Button::new("Kiểm tra lại")).clicked(){let (tx,rx)=mpsc::channel();self.legacy_rx=Some(rx);let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(migration::inspect());ctx.request_repaint();});}
    ui.label("Chỉ đọc SQLite cũ; không sửa, di chuyển hoặc xóa dữ liệu.");
    if let Ok(path)=diagnostics::root(){ui.label(path.display().to_string());if ui.button("Mở thư mục dữ liệu local").clicked(){let _=diagnostics::open_dir(&path);}}
    if ui.add_enabled(self.live.ready_for_update()&&self.install_rx.is_none()&&self.resource_rx.is_none(),egui::Button::new("Thay đổi nơi lưu trữ")).clicked(){self.move_target=rfd::FileDialog::new().pick_folder();}
    if let Some(target)=self.move_target.clone(){ui.label(format!("Sao chép toàn bộ dữ liệu Rust sang {}? Giữ nguyên dữ liệu cũ; ứng dụng sẽ đóng sau khi xác minh.",target.display()));ui.horizontal(|ui|{if ui.add_enabled(self.live.ready_for_update(),egui::Button::new("Xác nhận chuyển")).clicked(){self.move_target=None;let(tx,rx)=mpsc::channel();self.move_rx=Some(rx);let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(storage::relocate(&target));ctx.request_repaint();});}if ui.button("Hủy").clicked(){self.move_target=None;}});}
    if !self.move_status.is_empty(){ui.label(&self.move_status);}
    design::panel(ui,|ui|{ui.strong("Dung lượng và tài nguyên phần mềm");if ui.add_enabled(self.resource_rx.is_none(),egui::Button::new("Làm mới dung lượng / RAM")).clicked(){let(tx,rx)=mpsc::channel();self.resource_rx=Some(rx);let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(diagnostics::resources());ctx.request_repaint();});}if let Some(r)=&self.resources{match r{Ok(v)=>{egui::Grid::new("resources").show(ui,|ui|{for (k,label) in [("total","Dung lượng phát sinh"),("database","Cơ sở dữ liệu"),("images","Ảnh"),("logs","Logs"),("ram","RAM đang sử dụng")]{ui.label(label);ui.label(v[k].as_u64().map(diagnostics::human).unwrap_or_else(||"-".into()));ui.end_row();}});},Err(e)=>{ui.label(e);}}}});
    ui.separator();design::heading(ui,"save","Cập nhật phần mềm");
    if ui.add_enabled(self.update_rx.is_none()&&self.install_rx.is_none(),egui::Button::new("Kiểm tra bản chính thức trên GitHub")).clicked(){let (tx,rx)=mpsc::channel();self.update_rx=Some(rx);self.update_status="Đang kiểm tra".into();self.release=None;let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(updater::check());ctx.request_repaint();});}
    ui.label(&self.update_status);if ui.button("Mở GitHub Releases").clicked(){let _=diagnostics::open_url("https://github.com/tamnv2/pickfacedamage1291/releases");}
    if let Some(r)=self.release.clone(){ui.label(&r.notes);let ready=self.live.can_exit()&&self.install_rx.is_none()&&self.owner.web_state()["busy"]!=true;
     if !ready{ui.label("Đồng bộ hết dữ liệu local và hoàn tất thao tác trước khi cập nhật.");}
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

fn app_header(ctx:&egui::Context,live:&mut live::LiveUi,settings:&mut bool,owner:&mut device_admin::Panel){
 egui::TopBottomPanel::top("header").frame(egui::Frame::new().fill(design::HEADER).inner_margin(egui::Margin::symmetric(16,9))).show(ctx,|ui|{
  ui.horizontal_wrapped(|ui|{let(r,_)=ui.allocate_exact_size(egui::vec2(24.,24.),egui::Sense::hover());design::icon(ui.painter(),r,"box",design::BLUE);ui.label(egui::RichText::new("CẬP NHẬT HƯ HỎNG PICKFACE 1291").font(design::bold_font(21.)));ui.separator();live.connection_header(ui);ui.separator();ui.label(concat!("v",env!("CARGO_PKG_VERSION")));});
 });
 egui::TopBottomPanel::top("navigation").frame(egui::Frame::new().fill(egui::Color32::WHITE).inner_margin(egui::Margin::symmetric(16,4))).show(ctx,|ui|{
  ui.horizontal_wrapped(|ui|{ui.spacing_mut().item_spacing.x=0.;
   if live.logged_in(){live.tabs(ui,ctx,settings,&mut owner.open);}else{
    if design::tab(ui,!*settings&&!owner.open,"device","Định danh máy",true).clicked(){*settings=false;owner.open=false;}
    if design::tab(ui,*settings&&!owner.open,"settings","Cài đặt",true).clicked(){*settings=true;owner.open=false;}
   }
   if design::tab(ui,owner.open,"key",if owner.active(){"Quản lý máy tính"}else{"Kích hoạt OWNER"},true).clicked(){owner.open=true;*settings=false;}
  });ui.separator();
 });
}
