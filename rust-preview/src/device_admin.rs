use eframe::egui;
use serde_json::{json,Value};
use std::{sync::mpsc,time::{Duration,Instant}};
type R<T>=Result<T,String>;
enum Action{Start,Load,Set,End}
pub struct Panel{pub open:bool,password:String,clock_code:String,search:String,filter:String,nonce:Option<String>,expires:Option<Instant>,rows:Vec<Value>,status:String,confirm:Option<(String,String)>,pending:Option<(Action,mpsc::Receiver<R<Value>>)>}
impl Panel{
 pub fn new()->Self{Self{open:false,password:String::new(),clock_code:String::new(),search:String::new(),filter:"Tất cả trạng thái".into(),nonce:None,expires:None,rows:vec![],status:String::new(),confirm:None,pending:None}}
 pub fn active(&self)->bool{self.nonce.is_some()&&self.expires.is_some_and(|v|v>Instant::now())}
 fn send(&mut self,ctx:&egui::Context,action:Action,op:&'static str,p:Value){if self.pending.is_some(){return}let(tx,rx)=mpsc::channel();let c=ctx.clone();self.pending=Some((action,rx));std::thread::spawn(move||{let _=tx.send(crate::device::request(op,p));c.request_repaint();});}
 fn list(&mut self,ctx:&egui::Context){if let Some(n)=self.nonce.clone(){self.send(ctx,Action::Load,"devices_list",json!({"owner_nonce":n}));}}
 pub fn forget(&mut self){self.nonce=None;self.expires=None;self.password.clear();self.clock_code.clear();self.rows.clear();self.confirm=None;}
 pub fn tick(&mut self,ctx:&egui::Context){
  if self.expires.is_some_and(|v|v<=Instant::now()){self.forget();self.status="Phiên OWNER đã hết hạn.".into();}
  let result=self.pending.as_ref().and_then(|(_,r)|match r.try_recv(){Ok(v)=>Some(v),Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Yêu cầu gián đoạn".into())),_=>None});
  if let Some(result)=result{let(action,_)=self.pending.take().unwrap();match result{
   Ok(v)=>match action{
    Action::Start=>{if self.nonce.is_some()&&v["expires_at"].as_i64().is_some(){self.expires=Some(Instant::now()+Duration::from_secs(15*60));self.status="OWNER đã kích hoạt trong 15 phút".into();self.list(ctx);}else{self.forget();}},
    Action::Load=>{if self.active(){self.rows=v["devices"].as_array().cloned().unwrap_or_default();self.status="Đã tải danh sách thiết bị".into();}},
    Action::Set=>{self.status="Đã cập nhật trạng thái thiết bị".into();self.list(ctx);},
    Action::End=>{self.forget();self.status="Đã kết thúc phiên OWNER".into();}
   },Err(e)=>{if matches!(action,Action::Start|Action::End)||e.starts_with("OWNER_"){self.forget();}self.status=if e=="OWNER_CLOCK_INVALID"{"Mã giờ chưa hợp lệ hoặc nằm ngoài khoảng ±10 phút.".into()}else{e};}
  }}
  if let Some(t)=self.expires{ctx.request_repaint_after(t.saturating_duration_since(Instant::now()).min(if self.open{Duration::from_secs(1)}else{Duration::from_secs(900)}));}
 }
 pub fn show(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  use crate::design;
  let width=ui.available_width();let left=(width*0.35-4.).max(300.);let right=(width-left-12.).max(400.);
  ui.horizontal_top(|ui|{
   ui.allocate_ui_with_layout(egui::vec2(left,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
    ui.set_width(left);ui.set_max_width(left);
    design::panel(ui,|ui|{ui.set_width(left-26.);ui.set_min_height((ctx.screen_rect().height()-165.).max(420.));design::heading(ui,"key","Kích hoạt OWNER");
     egui::Frame::new().fill(egui::Color32::from_rgb(232,243,255)).stroke(egui::Stroke::new(1.,egui::Color32::from_rgb(197,221,249))).corner_radius(5).inner_margin(egui::Margin::same(12)).show(ui,|ui|{ui.strong("Xác thực OWNER để phê duyệt máy tính");ui.label("Máy nghiệp vụ không cần tài khoản. Quyền quản lý chỉ có hiệu lực trong từng phiên 15 phút.");});
     ui.add_space(12.);
     ui.label("Tài khoản OWNER");ui.add_enabled(false,egui::TextEdit::singleline(&mut "admin".to_owned()).desired_width(f32::INFINITY));
     if !self.active(){
      ui.add_enabled_ui(self.pending.is_none(),|ui|{
       ui.label("Mật khẩu OWNER *");ui.add(egui::TextEdit::singleline(&mut self.password).password(true).desired_width(f32::INFINITY));
       ui.label("Mã giờ *");ui.add(egui::TextEdit::singleline(&mut self.clock_code).password(true).char_limit(128).desired_width(f32::INFINITY));
       ui.label("Tối thiểu 8 chữ số; có cụm HHmm trong ±10 phút theo giờ Việt Nam. Mã giờ không thay thế xác thực OWNER.");
       ui.add_space(12.);
       let valid=!self.password.is_empty()&&self.clock_code.len()>=8&&self.clock_code.bytes().all(|b|b.is_ascii_digit());
       if ui.add_enabled(valid,design::primary("Kích hoạt OWNER").min_size(egui::vec2(ui.available_width(),42.))).clicked(){let nonce=crate::device::nonce();self.nonce=Some(nonce.clone());let password=std::mem::take(&mut self.password);let clock=std::mem::take(&mut self.clock_code);self.send(ctx,Action::Start,"owner_start_clock",json!({"username":"admin","password":password,"clock_code":clock,"session_nonce":nonce}));}
      });
     }else{
      design::status(ui,true,"Đã kích hoạt OWNER");let remaining=self.expires.unwrap().saturating_duration_since(Instant::now()).as_secs();ui.label(format!("Thời gian còn lại: {:02}:{:02}",remaining/60,remaining%60));
      if ui.add_enabled(self.pending.is_none(),egui::Button::new("Kết thúc quyền OWNER")).clicked(){if let Some(n)=self.nonce.clone(){self.send(ctx,Action::End,"owner_end",json!({"owner_nonce":n}));}}
     }
     ui.add_space(8.);ui.label(&self.status);if self.pending.is_some(){ui.spinner();}
    });
   });
   ui.allocate_ui_with_layout(egui::vec2(right,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
    ui.set_width(right);ui.set_max_width(right);
    design::panel(ui,|ui|{ui.set_width(right-26.);ui.set_min_height((ctx.screen_rect().height()-165.).max(420.));design::heading(ui,"device","Quản lý máy tính");
     egui::Frame::new().fill(egui::Color32::from_rgb(232,243,255)).corner_radius(5).inner_margin(egui::Margin::same(12)).show(ui,|ui|{ui.strong("Máy tính tự đăng ký và cần OWNER duyệt một lần");ui.label("Sau khi duyệt, máy được sử dụng nghiệp vụ bình thường. Thu hồi sẽ chặn quyền truy cập.");});
     if !self.active(){ui.add_space(15.);ui.label("Xác thực OWNER để xem danh sách và quản lý thiết bị.");return;}
     ui.horizontal_wrapped(|ui|{
      ui.add(egui::TextEdit::singleline(&mut self.search).desired_width(190.).hint_text("Tìm theo ID máy..."));
      egui::ComboBox::from_id_salt("device_filter").selected_text(&self.filter).show_ui(ui,|ui|{for name in ["Tất cả trạng thái","Chờ duyệt","Đã duyệt","Đã thu hồi"]{ui.selectable_value(&mut self.filter,name.to_owned(),name);}});
      if ui.add_enabled(self.pending.is_none(),egui::Button::new("Làm mới")).clicked(){self.list(ctx);}
     });
     let status=|v:&Value|match v["status"].as_str(){Some("approved")=>"Đã duyệt",Some("revoked")=>"Đã thu hồi",_=>"Chờ duyệt"};
     let rows:Vec<_>=self.rows.iter().filter(|v|v["device_id"].as_str().unwrap_or("").to_lowercase().contains(&self.search.to_lowercase())&&(self.filter=="Tất cả trạng thái"||self.filter==status(v))).collect();
     let mut chosen=None;
     egui::ScrollArea::horizontal().id_salt("owner_table_scroll").show(ui,|ui|{
      egui_extras::TableBuilder::new(ui).striped(true).resizable(true).max_scroll_height((ctx.screen_rect().height()-365.).max(180.)).cell_layout(egui::Layout::left_to_right(egui::Align::Center))
       .column(egui_extras::Column::initial(155.).at_least(100.)).column(egui_extras::Column::initial(92.)).column(egui_extras::Column::initial(128.)).column(egui_extras::Column::initial(128.)).column(egui_extras::Column::initial(85.))
       .header(34.,|mut header|{for text in ["ID máy","Trạng thái","Đăng ký lúc","Phê duyệt lúc","Thao tác"]{header.col(|ui|{ui.strong(text);});}})
       .body(|body|{body.rows(36.,rows.len(),|mut row|{let v=rows[row.index()];let id=v["device_id"].as_str().unwrap_or("");let approved=v["status"]=="approved";
        row.col(|ui|{ui.add(egui::Label::new(id).truncate()).on_hover_text(id);});
        row.col(|ui|{ui.colored_label(if approved{egui::Color32::from_rgb(22,125,56)}else if v["status"]=="revoked"{egui::Color32::from_rgb(170,35,35)}else{egui::Color32::from_rgb(172,96,15)},status(v));});
        for k in ["registered_at","approved_at"]{row.col(|ui|{let text=v[k].as_str().and_then(|s|chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d|d.with_timezone(&chrono::FixedOffset::east_opt(7*3600).unwrap()).format("%d/%m/%Y %H:%M").to_string()).unwrap_or("-".into());ui.label(text);});}
        row.col(|ui|{let btn=if approved{egui::Button::new("Thu hồi")}else{design::primary("Duyệt").min_size(egui::vec2(60.,28.))};if ui.add_enabled(self.pending.is_none(),btn).clicked(){chosen=Some((id.to_owned(),if approved{"revoked".into()}else{"approved".into()}));}});
       });});
     });
     ui.label(format!("{} / {} máy",rows.len(),self.rows.len()));
     if chosen.is_some(){self.confirm=chosen;}
     if let Some((id,status))=self.confirm.clone(){ui.separator();ui.label(format!("Xác nhận {} máy {}?",if status=="approved"{"duyệt"}else{"thu hồi"},id));ui.horizontal(|ui|{if ui.add_enabled(self.pending.is_none(),design::primary("Xác nhận")).clicked(){if let Some(n)=self.nonce.clone(){self.confirm=None;self.send(ctx,Action::Set,"device_set_status",json!({"owner_nonce":n,"target_id":id,"status":status,"confirmed":true}));}}if ui.button("Hủy").clicked(){self.confirm=None;}});}
    });
   });
  });
 }
 #[cfg(test)]pub fn synthetic(active:bool)->Self{let mut p=Self::new();p.open=true;if active{p.nonce=Some("synthetic".into());p.expires=Some(Instant::now()+Duration::from_secs(897));p.rows=(1..=5).map(|i|json!({"device_id":format!("pc-minh-hoa-{i:02}"),"status":if i==4{"revoked"}else if i%2==0{"pending"}else{"approved"},"registered_at":"2026-12-04T07:01:00Z","approved_at":if i%2==1{"2026-12-04T07:05:00Z"}else{""}})).collect();}p}
}
