#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod live;
mod queue;
mod export;
mod cache;
mod import;
use eframe::egui;
use pickface_damage_preview::{open, recent, save, Report};
use rusqlite::Connection;
use std::{path::PathBuf, sync::mpsc, time::{Duration,Instant}};
use chrono::Local;

fn main() -> eframe::Result<()> {
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1100.0,700.0]).with_min_inner_size([760.0,500.0]),..Default::default()};
    eframe::run_native("PICKFACE DAMAGE 1291 | 2.0.0-alpha.4",options,Box::new(|cc|{
        let mut fonts=egui::FontDefinitions::default();
        if let Ok(bytes)=std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
            fonts.font_data.insert("segoe".into(),std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0,"segoe".into());
        }
        cc.egui_ctx.set_fonts(fonts);
        cc.egui_ctx.set_visuals(egui::Visuals::light());
        Ok(Box::new(App::new()))
    }))
}
fn probe() -> Result<String,String> {
    let cfg:serde_json::Value=serde_json::from_str(include_str!("../../runtime-config.json")).map_err(|_|"Cấu hình không hợp lệ")?;
    let url=cfg["google_gateway_url"].as_str().ok_or("Thiếu URL Gateway")?;
    let parsed=reqwest::Url::parse(url).map_err(|_|"URL Gateway sai")?;
    if parsed.scheme()!="https" || parsed.host_str()!=Some("script.google.com") || !parsed.path().starts_with("/macros/s/") || !parsed.path().ends_with("/exec") {return Err("Gateway không hợp lệ".into());}
    let client=reqwest::blocking::Client::builder().no_proxy().timeout(Duration::from_secs(15))
      .redirect(reqwest::redirect::Policy::custom(|a| {
        if a.previous().len()<4 && a.url().scheme()=="https" && matches!(a.url().host_str(),Some("script.google.com"|"script.googleusercontent.com")) {a.follow()} else {a.stop()}
      })).build().map_err(|_|"Không tạo được HTTP client")?;
    let start=Instant::now();
    let r=client.post(parsed).json(&serde_json::json!({"action":"gateway_info","payload":{}})).send().map_err(|_|"Gateway không phản hồi qua Internet trực tiếp")?;
    let status=r.status();
    if !status.is_success(){return Err(format!("HTTP {}",status.as_u16()));}
    let j:serde_json::Value=r.json().map_err(|_|"Gateway không trả JSON")?;
    if j["ok"]!=true{return Err("Gateway trả lỗi".into());}
    Ok(format!("Gateway {} | {} ms | Direct HTTPS",j["version"].as_str().unwrap_or("?"),start.elapsed().as_millis()))
}
struct App{
    db:Option<Connection>, data:Vec<Report>, user:String, sku:String, product:String, location:String, quantity:String, shift:String,
    tab:u8, status:String, probe_status:String, receiver:Option<mpsc::Receiver<Result<String,String>>>, dark:bool, filter:String, path:PathBuf, live:live::LiveUi
}
impl App {
    fn new()->Self{
        let base=std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("PickfaceDamage1291-RustPreview");
        let path=base.join("preview.db");
        let db=std::fs::create_dir_all(&base).map_err(|e|e.to_string()).and_then(|_|open(&path).map_err(|e|e.to_string()));
        let (db,status)=match db{Ok(c)=>(Some(c),"Sẵn sàng kiểm thử local".into()),Err(e)=>(None,e)};
        let data=db.as_ref().and_then(|c|recent(c).ok()).unwrap_or_default();
        Self{db,data,user:"TEST-01".into(),sku:String::new(),product:String::new(),location:String::new(),quantity:"1".into(),shift:"Ca 1".into(),tab:3,status,probe_status:"Chưa kiểm tra".into(),receiver:None,dark:false,filter:String::new(),path,live:live::LiveUi::new()}
    }
    fn submit(&mut self){
        let r=Report{id:uuid::Uuid::new_v4().to_string(),user:self.user.trim().into(),sku:self.sku.trim().into(),product:self.product.trim().into(),location:self.location.trim().into(),quantity:self.quantity.parse().unwrap_or(0),shift:self.shift.clone(),occurred:Local::now().format("%Y-%m-%d %H:%M:%S").to_string()};
        let Some(db)=self.db.as_mut() else {self.status="CSDL không khả dụng".into();return;};
        match save(db,&r){Ok(())=>{self.data.insert(0,r);self.data.truncate(500);self.sku.clear();self.product.clear();self.location.clear();self.quantity="1".into();self.status="Đã lưu phiếu TEST — chỉ local".into();},Err(e)=>self.status=e}
    }
}
impl eframe::App for App{
 fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
    if let Some(rx)=&self.receiver{
        match rx.try_recv(){Ok(res)=>{self.probe_status=res.unwrap_or_else(|e|e);self.receiver=None;},Err(mpsc::TryRecvError::Disconnected)=>{self.probe_status="Kiểm tra bị gián đoạn".into();self.receiver=None;},_=>ctx.request_repaint_after(Duration::from_millis(100))}
    }
    egui::TopBottomPanel::top("top").show(ctx,|ui|{
        ui.horizontal(|ui|{ui.heading("PICKFACE DAMAGE 1291");ui.label("2.0.0-alpha.4");ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{if ui.checkbox(&mut self.dark,"Tối").changed(){ctx.set_visuals(if self.dark{egui::Visuals::dark()}else{egui::Visuals::light()});}});});
        ui.colored_label(egui::Color32::from_rgb(190,115,20),"BẢN THỬ NGHIỆM — gửi Google cần xác nhận và Gateway v2");
    });
    egui::SidePanel::left("nav").resizable(false).default_width(190.0).show(ctx,|ui|{
      ui.add_space(12.0);for (i,t) in ["Nhập hư hỏng","Danh sách phiếu TEST","Kết nối","Dữ liệu Google"].iter().enumerate(){ui.selectable_value(&mut self.tab,i as u8,*t);}
      ui.separator();ui.label(format!("{} phiếu local (tối đa 500)",self.data.len()));
    });
    egui::TopBottomPanel::bottom("status").show(ctx,|ui|{ui.label(&self.status);});
    egui::CentralPanel::default().show(ctx,|ui|{ui.add_space(12.0);match self.tab{
      0=>{ui.heading("Nhập thông tin hư hỏng");ui.add_space(12.0);
        egui::Grid::new("form").num_columns(2).spacing([18.0,12.0]).show(ui,|ui|{
          ui.label("Người nhập TEST");ui.text_edit_singleline(&mut self.user);ui.end_row();
          ui.label("SKU (8 số)");ui.text_edit_singleline(&mut self.sku);ui.end_row();
          ui.label("Tên sản phẩm TEST");ui.text_edit_singleline(&mut self.product);ui.end_row();
          ui.label("Vị trí");ui.text_edit_singleline(&mut self.location);ui.end_row();
          ui.label("Số lượng");ui.text_edit_singleline(&mut self.quantity);ui.end_row();
          ui.label("Ca");ui.horizontal(|ui|{ui.selectable_value(&mut self.shift,"Ca 1".into(),"Ca 1");ui.selectable_value(&mut self.shift,"Ca 2".into(),"Ca 2");});ui.end_row();
        });
        ui.add_space(16.0);if ui.add_sized([180.0,36.0],egui::Button::new("Lưu phiếu TEST")).clicked(){self.submit();}
      },
      1=>{ui.heading("Danh sách phiếu TEST");ui.text_edit_singleline(&mut self.filter);ui.add_space(8.0);
        egui::ScrollArea::both().show(ui,|ui|{
          egui::Grid::new("reports").striped(true).show(ui,|ui|{
            for h in ["Thời gian","Người nhập","SKU","Sản phẩm","Vị trí","SL","Ca"]{ui.strong(h);}ui.end_row();
            for r in &self.data{if !self.filter.is_empty() && !format!("{} {} {} {}",r.user,r.sku,r.product,r.location).to_lowercase().contains(&self.filter.to_lowercase()){continue;}
              ui.label(&r.occurred);ui.label(&r.user);ui.label(&r.sku);ui.label(&r.product);ui.label(&r.location);ui.label(r.quantity.to_string());ui.label(&r.shift);ui.end_row();
            }
          });
        });
      },
      3=>self.live.show(ui,ctx),
      _=>{ui.heading("Kiểm tra kết nối Internet");ui.label("Một request gateway_info, không relay Office, không đăng nhập, không ghi dữ liệu.");
        ui.add_space(8.0);
        if ui.add_enabled(self.receiver.is_none(),egui::Button::new("Kiểm tra Gateway")).clicked(){
          let (tx,rx)=mpsc::channel();self.receiver=Some(rx);self.probe_status="Đang kiểm tra...".into();let ctx=ctx.clone();std::thread::spawn(move||{let _=tx.send(probe());ctx.request_repaint();});
        }
        ui.label(&self.probe_status);ui.separator();ui.label("CSDL thử nghiệm riêng:");ui.label(self.path.display().to_string());
      }
    }});
 }
}
