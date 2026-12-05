use eframe::egui;
use serde_json::{json,Value};
use std::{sync::mpsc,time::{Duration,Instant}};
type R<T>=Result<T,String>;
enum Action{Start,Load,Set,End}
pub struct Panel{pub open:bool,username:String,password:String,nonce:Option<String>,expires:Option<Instant>,rows:Vec<Value>,status:String,confirm:Option<(String,String)>,pending:Option<(Action,mpsc::Receiver<R<Value>>)>}
impl Panel{
 pub fn new()->Self{Self{open:false,username:"tamnv2".into(),password:String::new(),nonce:None,expires:None,rows:vec![],status:String::new(),confirm:None,pending:None}}
 pub fn active(&self)->bool{self.nonce.is_some()&&self.expires.is_some_and(|v|v>Instant::now())}
 fn send(&mut self,ctx:&egui::Context,action:Action,op:&'static str,p:Value){if self.pending.is_some(){return}let(tx,rx)=mpsc::channel();let c=ctx.clone();self.pending=Some((action,rx));std::thread::spawn(move||{let _=tx.send(crate::device::request(op,p));c.request_repaint();});}
 fn list(&mut self,ctx:&egui::Context){if let Some(n)=self.nonce.clone(){self.send(ctx,Action::Load,"devices_list",json!({"owner_nonce":n}));}}
 pub fn forget(&mut self){self.nonce=None;self.expires=None;self.password.clear();self.rows.clear();self.confirm=None;}
 pub fn tick(&mut self,ctx:&egui::Context){
  if self.expires.is_some_and(|v|v<=Instant::now()){self.forget();self.status="Phiên OWNER đã hết hạn.".into();}
  let result=self.pending.as_ref().and_then(|(_,r)|match r.try_recv(){Ok(v)=>Some(v),Err(mpsc::TryRecvError::Disconnected)=>Some(Err("Yêu cầu gián đoạn".into())),_=>None});
  if let Some(result)=result{let(action,_)=self.pending.take().unwrap();match result{
   Ok(v)=>match action{
    Action::Start=>{if self.nonce.is_some()&&v["expires_at"].as_i64().is_some(){self.expires=Some(Instant::now()+Duration::from_secs(15*60));self.status="OWNER đã kích hoạt trong 15 phút".into();self.list(ctx);}else{self.forget();}},
    Action::Load=>{if self.active(){self.rows=v["devices"].as_array().cloned().unwrap_or_default();self.status="Đã tải danh sách thiết bị".into();}},
    Action::Set=>{self.status="Đã cập nhật trạng thái thiết bị".into();self.list(ctx);},
    Action::End=>{self.forget();self.status="Đã kết thúc phiên OWNER".into();}
   },Err(e)=>{if matches!(action,Action::Start|Action::End)||e.starts_with("OWNER_"){self.forget();}self.status=e;}
  }}
  if let Some(t)=self.expires{ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));}
 }
 pub fn show(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
  ui.heading("Quản lý máy tính");
  if !self.active(){
   ui.label("Chỉ OWNER xác minh quyền quản lý từng phiên. Máy nghiệp vụ không cần đăng nhập.");
   ui.add_enabled_ui(self.pending.is_none(),|ui|{ui.label("Tài khoản OWNER");ui.text_edit_singleline(&mut self.username);ui.label("Mật khẩu OWNER");ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
    if ui.add_enabled(!self.password.is_empty()&&!self.username.trim().is_empty(),egui::Button::new("Kích hoạt OWNER")).clicked(){let nonce=crate::device::nonce();self.nonce=Some(nonce.clone());let password=std::mem::take(&mut self.password);let username=self.username.trim().to_owned();self.send(ctx,Action::Start,"owner_start",json!({"username":username,"password":password,"session_nonce":nonce}));}});
  }else{
   let remaining=self.expires.unwrap().saturating_duration_since(Instant::now()).as_secs();ui.label(format!("OWNER tạm thời — còn {} phút {} giây",remaining/60,remaining%60));
   ui.horizontal(|ui|{if ui.add_enabled(self.pending.is_none(),egui::Button::new("Làm mới")).clicked(){self.list(ctx);}if ui.add_enabled(self.pending.is_none(),egui::Button::new("Kết thúc quyền OWNER")).clicked(){if let Some(n)=self.nonce.clone(){self.send(ctx,Action::End,"owner_end",json!({"owner_nonce":n}));}}});
   let mut chosen=None;egui::Grid::new("devices").striped(true).show(ui,|ui|{for h in ["ID máy","Trạng thái","Ngày đăng ký","Ngày duyệt","Thao tác"]{ui.strong(h);}ui.end_row();for r in &self.rows{for k in ["device_id","status","registered_at","approved_at"]{ui.label(r[k].as_str().unwrap_or("-"));}let approve=r["status"]!="approved";if ui.add_enabled(self.pending.is_none(),egui::Button::new(if approve{"Duyệt"}else{"Thu hồi"})).clicked(){chosen=Some((r["device_id"].as_str().unwrap_or("").to_owned(),if approve{"approved".into()}else{"revoked".into()}));}ui.end_row();}});
   if chosen.is_some(){self.confirm=chosen;}
   if let Some((id,status))=self.confirm.clone(){ui.horizontal(|ui|{ui.label(format!("Xác nhận {} máy {}?",if status=="approved"{"duyệt"}else{"thu hồi"},id));if ui.add_enabled(self.pending.is_none(),egui::Button::new("Xác nhận")).clicked(){if let Some(n)=self.nonce.clone(){self.confirm=None;self.send(ctx,Action::Set,"device_set_status",json!({"owner_nonce":n,"target_id":id,"status":status,"confirmed":true}));}}if ui.button("Hủy").clicked(){self.confirm=None;}});}
  }ui.label(&self.status);if self.pending.is_some(){ui.spinner();}
 }
}
