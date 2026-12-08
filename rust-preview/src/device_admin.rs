use eframe::egui;
use serde_json::{json,Value};
use std::{sync::mpsc,time::{Duration,Instant}};
type R<T>=Result<T,String>;
enum Action{Prepare,Start,Load,Set,End,Forget,CancelVerification,TrashPolicy,TrashPurge}
pub struct Panel{pub open:bool,password:String,clock_code:String,verify_dialog:bool,lease:Option<String>,lease_expires:Option<Instant>,search:String,filter:String,nonce:Option<String>,expires:Option<Instant>,rows:Vec<Value>,status:String,trash_revision:u64,confirm:Option<(String,String)>,pending:Option<(Action,mpsc::Receiver<R<Value>>)>}
impl Panel{
 pub fn new()->Self{Self{open:false,password:String::new(),clock_code:String::new(),verify_dialog:false,lease:crate::device::load_owner_lease().ok().flatten(),lease_expires:None,search:String::new(),filter:"Tất cả trạng thái".into(),nonce:None,expires:None,rows:vec![],status:String::new(),trash_revision:0,confirm:None,pending:None}}
 fn verified(&self)->bool{self.lease.is_some()&&self.lease_expires.is_none_or(|v|v>Instant::now())}
 pub fn lock_offline(&mut self){self.nonce=None;self.expires=None;self.rows.clear();self.confirm=None;self.verify_dialog=false;self.password.clear();self.clock_code.clear();}
 pub fn active(&self)->bool{self.nonce.is_some()&&self.expires.is_some_and(|v|v>Instant::now())}
 fn send(&mut self,ctx:&egui::Context,action:Action,op:&'static str,p:Value){if self.pending.is_some(){return}let(tx,rx)=mpsc::channel();let c=ctx.clone();self.status=match &action{Action::Prepare=>"Đang xác minh thiết bị OWNER",Action::Start=>"Đang kích hoạt OWNER",Action::Load=>"Đang tải danh sách thiết bị",Action::Set=>"Đang cập nhật trạng thái thiết bị",Action::End=>"Đang kết thúc phiên OWNER",Action::Forget|Action::CancelVerification=>"Đang hủy xác minh OWNER",Action::TrashPolicy=>"Đang cập nhật thời hạn thùng rác",Action::TrashPurge=>"Đang xử lý xóa phiếu"}.into();self.pending=Some((action,rx));std::thread::spawn(move||{let _=tx.send(crate::device::request(op,p));c.request_repaint();});}
 fn list(&mut self,ctx:&egui::Context){if let Some(n)=self.nonce.clone(){self.send(ctx,Action::Load,"devices_list",json!({"owner_nonce":n}));}}
 pub fn forget(&mut self){self.lease=crate::device::load_owner_lease().ok().flatten();self.lease_expires=None;self.verify_dialog=false;self.nonce=None;self.expires=None;self.password.clear();self.clock_code.clear();self.rows.clear();self.confirm=None;}
 pub fn tick(&mut self,ctx:&egui::Context){
  if self.pending.is_none()&&self.lease.is_some()&&self.lease_expires.is_none()&&!crate::device::ever_owner()&&crate::device::load_owner_lease().ok().flatten().is_none(){self.forget();self.status="Xác minh OWNER đã bị hủy hoặc thu hồi.".into();}
  if self.lease_expires.is_some_and(|v|v<=Instant::now()){self.forget();self.status="Cần xác minh lại thiết bị OWNER.".into();}else if self.expires.is_some_and(|v|v<=Instant::now()){self.nonce=None;self.expires=None;self.rows.clear();self.confirm=None;self.status="Phiên OWNER đã hết hạn.".into();}
  let result=self.pending.as_ref().and_then(|(_,r)|match r.try_recv(){Ok(v)=>Some(v),Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Yêu cầu gián đoạn".into())),_=>None});
  if let Some(result)=result{let(action,_)=self.pending.take().unwrap();match result{
   Ok(v)=>match action{
    Action::Prepare=>{if self.lease.is_some()&&v["verified"]==true{if v["persistent"]==true{if let Some(lease)=self.lease.as_deref(){if let Err(e)=crate::device::save_owner_lease(lease){crate::network::event("OWNER_VERIFY","OWNER_LOCAL_SAVE_FAILED",None,None);self.lease=None;self.status=e;return;}crate::network::event("OWNER_VERIFY","OWNER_LOCAL_VERIFIED",None,None);}self.lease_expires=None;crate::device::set_ever_owner(true);}else{self.lease_expires=Some(Instant::now()+Duration::from_secs(60*60));}self.verify_dialog=false;self.status="Thiết bị đã xác minh.".into();}else{self.forget();}},
    Action::Start=>{if self.nonce.is_some()&&v["expires_at"].as_i64().is_some(){let ttl=v["ttl_ms"].as_u64().unwrap_or(0).min(15*60*1000);self.expires=Some(Instant::now()+Duration::from_millis(ttl));self.status="OWNER đã kích hoạt trong 15 phút".into();if v["ever_owner"]==true{crate::device::set_ever_owner(true);}self.list(ctx);}else{self.forget();}},
    Action::Load=>{if self.active(){self.rows=v["devices"].as_array().cloned().unwrap_or_default();self.status="Đã tải danh sách thiết bị".into();}},
    Action::Set=>{self.status="Đã cập nhật trạng thái thiết bị".into();self.list(ctx);},
    Action::End=>{self.nonce=None;self.expires=None;self.rows.clear();self.confirm=None;self.status="Đã kết thúc phiên OWNER".into();}
    Action::Forget=>{crate::device::clear_owner_lease();self.forget();self.status="Đã hủy xác minh thiết bị".into();},
    Action::TrashPolicy=>{if v["retention_days"].as_u64().is_some(){self.trash_revision=self.trash_revision.wrapping_add(1);self.status="Đã lưu thời hạn thùng rác".into();}else{self.status="Chưa xác nhận thời hạn".into();}},
    Action::TrashPurge=>{self.trash_revision=self.trash_revision.wrapping_add(1);self.status=if v["deleted"]==true||v["already_deleted"]==true{"Đã xóa vĩnh viễn phiếu".into()}else{"Chưa xóa hết dữ liệu; kiểm tra và thử lại".into()};},
    Action::CancelVerification=>{if v["ended"]==true&&v["ever_owner"]==false{crate::device::clear_owner_lease();self.forget();crate::device::set_ever_owner(false);self.status="Đã hủy xác minh phiên".into();}else{self.status="Chưa xác nhận hủy xác minh".into();}}
   },Err(e)=>{if matches!(action,Action::Start)&&matches!(e.as_str(),"OWNER_REQUIRED"|"OWNER_EXPIRED"|"OWNER_DENIED"){crate::device::clear_owner_lease();self.forget();}else if matches!(action,Action::Prepare){self.forget();}else if matches!(action,Action::Start|Action::End){self.nonce=None;self.expires=None;self.rows.clear();}self.status=match e.as_str(){"OWNER_INVALID"=>"Thông tin xác minh OWNER không hợp lệ.".into(),"OWNER_CLOCK_INVALID"=>"Mã thời gian OWNER không hợp lệ.".into(),"OWNER_REQUIRED"|"OWNER_EXPIRED"=>"Phiên OWNER chưa được xác minh hoặc đã hết hạn.".into(),"OWNER_DENIED"=>"Gateway từ chối quyền OWNER.".into(),_ if e.starts_with("OWNER_")=>"Gateway chưa xác nhận quyền OWNER.".into(),_=>e};}
  }}
  if let Some(t)=self.expires{ctx.request_repaint_after(t.saturating_duration_since(Instant::now()).min(if self.open{Duration::from_secs(1)}else{Duration::from_secs(900)}));}
 }
 pub fn show(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  use crate::design;
  let width=ui.available_width();let left=(width*0.36-8.).max(300.);let right=(width-left-16.).max(400.);
  ui.horizontal_top(|ui|{
   ui.allocate_ui_with_layout(egui::vec2(left,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
    ui.set_width(left);ui.set_max_width(left);
    design::section(ui,"key","Kích hoạt OWNER",|ui|{ui.set_width(left-34.);ui.set_min_height((ctx.screen_rect().height()-235.).max(420.));
     design::info(ui,"Xác thực OWNER để phê duyệt máy tính","Sau khi kích hoạt, bạn có thể quản lý danh sách máy tính đã đăng ký. Quyền quản lý chỉ có hiệu lực trong từng phiên.");
     ui.add_space(12.);
     if !self.active(){
      ui.add_enabled_ui(self.pending.is_none(),|ui|{
       ui.label("Mã kích hoạt *");
       let w=ui.available_width();ui.add_sized([w,42.],egui::TextEdit::singleline(&mut self.clock_code).password(true).char_limit(128));
       ui.add_space(12.);
       let valid=self.verified()&&self.clock_code.len()>=8&&self.clock_code.bytes().all(|b|b.is_ascii_digit());
       if design::icon_button(ui,"key","Kích hoạt OWNER",valid,true,egui::vec2(ui.available_width(),48.)).clicked(){let nonce=crate::device::nonce();self.nonce=Some(nonce.clone());let clock=std::mem::take(&mut self.clock_code);let lease=self.lease.clone().unwrap_or_default();self.send(ctx,Action::Start,"owner_start_code",json!({"clock_code":clock,"session_nonce":nonce,"lease_nonce":lease}));}
       if !self.verified(){if ui.button("Xác minh thiết bị OWNER").clicked(){self.verify_dialog=true;}}else{
        design::status(ui,true,"Thiết bị OWNER đã xác minh");
        if ui.button("Hủy xác minh thiết bị").clicked(){self.send(ctx,Action::CancelVerification,"owner_cancel_verification",json!({"confirmed":true}));}
       }
      });
     }else{
      design::panel(ui,|ui|{ui.set_width(ui.available_width());design::status(ui,true,"Đã kích hoạt OWNER");let remaining=self.expires.unwrap().saturating_duration_since(Instant::now()).as_secs();ui.label(format!("Thời gian còn lại: {:02}:{:02}",remaining/60,remaining%60));
      if ui.add_enabled(self.pending.is_none(),egui::Button::new("Kết thúc quyền OWNER")).clicked(){if let Some(n)=self.nonce.clone(){self.send(ctx,Action::End,"owner_end",json!({"owner_nonce":n}));}}});
     }
     ui.add_space(8.);ui.label(&self.status);if self.pending.is_some(){ui.spinner();}
    });
   });
   ui.allocate_ui_with_layout(egui::vec2(right,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
    ui.set_width(right);ui.set_max_width(right);
    design::section(ui,"device","Quản lý máy tính",|ui|{ui.set_width(right-34.);ui.set_min_height((ctx.screen_rect().height()-235.).max(420.));
     design::info(ui,"Máy tính tự đăng ký và cần được OWNER phê duyệt một lần","Khi cài đặt ứng dụng, máy tính sẽ tự động đăng ký vào hệ thống. Sau khi phê duyệt, máy có thể sử dụng bình thường.");
     if !self.active(){ui.add_space(15.);ui.label("Xác thực OWNER để xem danh sách và quản lý thiết bị.");egui::Frame::new().fill(egui::Color32::WHITE).stroke(egui::Stroke::new(1_f32,design::BORDER)).corner_radius(5).inner_margin(egui::Margin::same(16)).show(ui,|ui|{ui.set_width(ui.available_width());ui.set_min_height((ctx.screen_rect().height()-420.).max(180.));ui.horizontal_wrapped(|ui|{for title in ["ID máy","Trạng thái","Đăng ký lúc","Phê duyệt lúc","Thao tác"]{ui.strong(title);ui.separator();}});ui.separator();});return;}
     ui.horizontal_wrapped(|ui|{
      ui.add(egui::TextEdit::singleline(&mut self.search).desired_width((right*0.40-35.).max(150.)).hint_text("Tìm theo ID máy..."));
      egui::ComboBox::from_id_salt("device_filter").width((right*0.28-25.).max(115.)).selected_text(&self.filter).show_ui(ui,|ui|{for name in ["Tất cả trạng thái","Chờ duyệt","Đã duyệt","Đã thu hồi"]{ui.selectable_value(&mut self.filter,name.to_owned(),name);}});
      if ui.add_enabled(self.pending.is_none(),egui::Button::new("Làm mới")).clicked(){self.list(ctx);}
     });
     let status=|v:&Value|match v["status"].as_str(){Some("approved")=>"Đã duyệt",Some("revoked")=>"Đã thu hồi",_=>"Chờ duyệt"};
     let rows:Vec<_>=self.rows.iter().filter(|v|v["device_id"].as_str().unwrap_or("").to_lowercase().contains(&self.search.to_lowercase())&&(self.filter=="Tất cả trạng thái"||self.filter==status(v))).collect();
     let mut chosen=None;
     egui::Frame::new().fill(egui::Color32::WHITE).stroke(egui::Stroke::new(1_f32,design::BORDER)).corner_radius(5).show(ui,|ui|{egui::ScrollArea::horizontal().id_salt("owner_table_scroll").show(ui,|ui|{
      egui_extras::TableBuilder::new(ui).striped(true).resizable(true).min_scrolled_height((ctx.screen_rect().height()-420.).max(180.)).max_scroll_height((ctx.screen_rect().height()-420.).max(180.)).cell_layout(egui::Layout::left_to_right(egui::Align::Center))
       .column(egui_extras::Column::initial((right*0.19).max(115.))).column(egui_extras::Column::initial(125.)).column(egui_extras::Column::initial(150.)).column(egui_extras::Column::initial(150.)).column(egui_extras::Column::remainder().at_least(100.))
       .header(34.,|mut header|{for text in ["ID máy","Trạng thái","Đăng ký lúc","Phê duyệt lúc","Thao tác"]{header.col(|ui|{design::header_cell(ui,text);});}})
       .body(|body|{body.rows(50.,rows.len(),|mut row|{let v=rows[row.index()];let id=v["device_id"].as_str().unwrap_or("");let approved=v["status"]=="approved";
        row.col(|ui|{ui.add(egui::Label::new(id).truncate()).on_hover_text(id);});
        row.col(|ui|{design::pill(ui,status(v));});
        for k in ["registered_at","approved_at"]{row.col(|ui|{let text=v[k].as_str().and_then(|s|chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d|d.with_timezone(&chrono::FixedOffset::east_opt(7*3600).unwrap()).format("%d/%m/%Y %H:%M").to_string()).unwrap_or("-".into());ui.label(text);});}
        row.col(|ui|{let btn=if approved{egui::Button::new("Thu hồi")}else{design::primary("Duyệt").min_size(egui::vec2(60.,28.))};if ui.add_enabled(self.pending.is_none(),btn).clicked(){chosen=Some((id.to_owned(),if approved{"revoked".into()}else{"approved".into()}));}});
       });});
     });
     });
     ui.label(format!("{} / {} máy",rows.len(),self.rows.len()));
     if chosen.is_some(){self.confirm=chosen;}
     if let Some((id,status))=self.confirm.clone(){ui.separator();ui.label(format!("Xác nhận {} máy {}?",if status=="approved"{"duyệt"}else{"thu hồi"},id));ui.horizontal(|ui|{if ui.add_enabled(self.pending.is_none(),design::primary("Xác nhận")).clicked(){if let Some(n)=self.nonce.clone(){self.confirm=None;self.send(ctx,Action::Set,"device_set_status",json!({"owner_nonce":n,"target_id":id,"status":status,"confirmed":true}));}}if ui.button("Hủy").clicked(){self.confirm=None;}});}
    });
   });
  });
  if self.verify_dialog{let mut open=true;egui::Window::new("Xác minh thiết bị OWNER").open(&mut open).anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO).collapsible(false).resizable(false).default_width(380.).show(ctx,|ui|{ui.label("Xác minh một lần cho thiết bị. Không lưu mật khẩu.");ui.label("Tài khoản: admin");ui.label("Mật khẩu");ui.add(egui::TextEdit::singleline(&mut self.password).password(true).desired_width(340.));if ui.add_enabled(self.pending.is_none()&&!self.password.is_empty(),design::primary("Xác minh")).clicked(){let lease=crate::device::nonce();self.lease=Some(lease.clone());let password=std::mem::take(&mut self.password);self.send(ctx,Action::Prepare,"owner_prepare",json!({"password":password,"lease_nonce":lease,"persistent":true}));}});if !open{self.verify_dialog=false;self.password.clear();}}
 }
 #[cfg(test)]pub fn synthetic(active:bool)->Self{let mut p=Self::new();p.open=true;if active{p.lease=Some("synthetic".into());p.lease_expires=Some(Instant::now()+Duration::from_secs(3500));p.nonce=Some("synthetic".into());p.expires=Some(Instant::now()+Duration::from_secs(897));p.rows=(1..=5).map(|i|json!({"device_id":format!("pc-minh-hoa-{i:02}"),"status":if i==4{"revoked"}else if i%2==0{"pending"}else{"approved"},"registered_at":"2026-12-04T07:01:00Z","approved_at":if i%2==1{"2026-12-04T07:05:00Z"}else{""}})).collect();}p}
}

impl Panel{
 pub fn web_state(&self)->Value{json!({"verified":self.verified(),"active":self.active(),"busy":self.pending.is_some(),"remaining":self.expires.map(|x|x.saturating_duration_since(Instant::now()).as_secs()).unwrap_or(0),"status":self.status,"trash_revision":self.trash_revision,"devices":if self.active(){self.rows.clone()}else{vec![]}})}
 pub fn web_action(&mut self,ctx:&egui::Context,op:&str,p:&Value)->R<()>{
  if self.pending.is_some(){return Err("Đang xử lý xác thực".into())}
  match op{
   "owner_prepare"=>{let password=p["password"].as_str().filter(|x|!x.is_empty()&&x.len()<=512).ok_or("Thiếu thông tin xác thực")?;let lease=crate::device::nonce();self.lease=Some(lease.clone());self.send(ctx,Action::Prepare,"owner_prepare",json!({"password":password,"lease_nonce":lease,"persistent":true}));}
   "owner_activate"=>{if !self.verified(){return Err("Cần xác minh thiết bị OWNER".into())}let clock=p["code"].as_str().filter(|x|x.len()>=8&&x.len()<=128&&x.bytes().all(|b|b.is_ascii_digit())).ok_or("Mã kích hoạt không hợp lệ")?;let nonce=crate::device::nonce();self.nonce=Some(nonce.clone());self.send(ctx,Action::Start,"owner_start_code",json!({"clock_code":clock,"session_nonce":nonce,"lease_nonce":self.lease.clone().unwrap_or_default()}));}
   "owner_end"|"owner_list"|"owner_set"=>{if !self.active(){return Err("Phiên OWNER không hoạt động".into())}let n=self.nonce.clone().unwrap_or_default();match op{"owner_end"=>self.send(ctx,Action::End,"owner_end",json!({"owner_nonce":n})),"owner_list"=>self.list(ctx),_=>{let id=p["id"].as_str().ok_or("Thiếu ID")?;let status=p["status"].as_str().filter(|x|matches!(*x,"approved"|"revoked")).ok_or("Trạng thái không hợp lệ")?;if p["confirmed"]!=true||!self.rows.iter().any(|v|v["device_id"]==id){return Err("Cần xác nhận đúng thiết bị".into())}self.send(ctx,Action::Set,"device_set_status",json!({"owner_nonce":n,"target_id":id,"status":status,"confirmed":true}));}}}
   "owner_trash_policy_set"|"owner_trash_purge"=>{if !self.active()||p["confirmed"]!=true{return Err("Cần phiên OWNER và xác nhận".into())}let nonce=self.nonce.clone().unwrap_or_default();if op=="owner_trash_policy_set"{let days=p["days"].as_u64().filter(|d|matches!(*d,7|14|21|30)).ok_or("Thời hạn không hợp lệ")?;self.send(ctx,Action::TrashPolicy,"owner_trash_policy_set",json!({"owner_nonce":nonce,"days":days,"confirmed":true}));}else{let id=p["id"].as_str().ok_or("Thiếu ID phiếu")?;let version=p["version"].as_u64().ok_or("Thiếu phiên bản")?;self.send(ctx,Action::TrashPurge,"owner_trash_purge",json!({"owner_nonce":nonce,"report_id":id,"expected_version":version,"confirmed":true}));}}
   "owner_cancel_verification"=>{if p["confirmed"]!=true{return Err("Cần xác nhận hủy xác minh".into())}self.send(ctx,Action::CancelVerification,"owner_cancel_verification",json!({"confirmed":true}));}
   "owner_forget"=>{if let Some(l)=self.lease.clone(){self.send(ctx,Action::Forget,"owner_forget",json!({"lease_nonce":l}));}else{self.forget();}}
   _=>return Err("Nghiệp vụ OWNER không hỗ trợ".into())
  }Ok(())
 }
}
