use eframe::egui;
pub enum Command{Open,Exit}
#[cfg(windows)]
pub struct Tray{_icon:tray_icon::TrayIcon,rx:std::sync::mpsc::Receiver<Command>}
#[cfg(not(windows))]
pub struct Tray;
impl Tray{
 #[cfg(windows)]
 pub fn new(ctx:&egui::Context)->Result<Self,String>{
  use tray_icon::{Icon,TrayIconBuilder,TrayIconEvent,MouseButton,menu::{Menu,MenuItem,MenuEvent}};
  let menu=Menu::new();let open=MenuItem::new("Mở Pickface Damage 1291",true,None);let exit=MenuItem::new("Thoát phần mềm",true,None);
  menu.append(&open).map_err(|e|e.to_string())?;menu.append(&exit).map_err(|e|e.to_string())?;
  let open_id=open.id().clone();let exit_id=exit.id().clone();let(tx,rx)=std::sync::mpsc::channel();
  let icon=TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("Pickface Damage 1291").with_menu_on_left_click(false).with_icon(Icon::from_rgba(crate::icon_art::rgba(64),64,64).map_err(|e|e.to_string())?).build().map_err(|e|e.to_string())?;
  let c=ctx.clone();let t=tx.clone();MenuEvent::set_event_handler(Some(move|event:MenuEvent|{let command=if event.id==open_id{Some(Command::Open)}else if event.id==exit_id{Some(Command::Exit)}else{None};if let Some(v)=command{let _=t.send(v);c.request_repaint();}}));
  let c=ctx.clone();TrayIconEvent::set_event_handler(Some(move|event:TrayIconEvent|{if matches!(event,TrayIconEvent::DoubleClick{button:MouseButton::Left,..}){let _=tx.send(Command::Open);c.request_repaint();}}));
  Ok(Self{_icon:icon,rx})
 }
 #[cfg(not(windows))]pub fn new(_: &egui::Context)->Result<Self,String>{Err("Chỉ hỗ trợ khay Windows".into())}
 #[cfg(windows)]pub fn next(&self)->Option<Command>{self.rx.try_recv().ok()}
 #[cfg(not(windows))]pub fn next(&self)->Option<Command>{None}
}
const RUN_NAME:&str="PickfaceDamage1291";
#[cfg(windows)]
fn run_value()->Result<String,String>{let p=std::env::current_exe().map_err(|e|e.to_string())?;let s=p.to_str().ok_or("Đường dẫn EXE không hợp lệ")?;if s.contains('"'){return Err("Đường dẫn EXE không hợp lệ".into())}Ok(format!("\"{}\" --autostart",s))}
#[cfg(windows)]
pub fn autostart()->Result<bool,String>{use winreg::{RegKey,enums::HKEY_CURRENT_USER};let key=RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run").map_err(|e|e.to_string())?;match key.get_value::<String,_>(RUN_NAME){Ok(v)=>Ok(v==run_value()?),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(false),Err(e)=>Err(e.to_string())}}
#[cfg(not(windows))]pub fn autostart()->Result<bool,String>{Ok(false)}
#[cfg(windows)]
pub fn set_autostart(enable:bool)->Result<(),String>{use winreg::{RegKey,enums::HKEY_CURRENT_USER};let (key,_)=RegKey::predef(HKEY_CURRENT_USER).create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run").map_err(|e|e.to_string())?;
 if enable{key.set_value(RUN_NAME,&run_value()?).map_err(|e|e.to_string())?;}else if let Ok(v)=key.get_value::<String,_>(RUN_NAME){if v==run_value()?{key.delete_value(RUN_NAME).map_err(|e|e.to_string())?;}else{return Err("Mục khởi động thuộc vị trí EXE khác; không tự xóa.".into());}}Ok(())}
#[cfg(not(windows))]pub fn set_autostart(_:bool)->Result<(),String>{Err("Chỉ hỗ trợ Windows".into())}
