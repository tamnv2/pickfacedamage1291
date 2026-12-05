use eframe::egui;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum Command{Open,Exit}
#[cfg(windows)]
pub struct Tray{thread_id:u32,hwnd:isize,rx:std::sync::mpsc::Receiver<Command>}
#[cfg(not(windows))]pub struct Tray;
#[cfg(windows)]
fn dispatch(hwnd:isize,tx:&std::sync::mpsc::Sender<Command>,ctx:&egui::Context,command:Command){
 // Wake the native window before asking eframe for a frame. Hidden GL surfaces
 // do not reliably deliver redraws; posting only an egui repaint can stall.
 use windows_sys::Win32::{UI::WindowsAndMessaging::{ShowWindowAsync,IsWindow,IsIconic,SW_RESTORE,SW_SHOW,SetForegroundWindow,PostMessageW,WM_NULL},Graphics::Gdi::InvalidateRect};
 let w=hwnd as windows_sys::Win32::Foundation::HWND;
 unsafe{if IsWindow(w)==0{return}ShowWindowAsync(w,if IsIconic(w)!=0{SW_RESTORE}else{SW_SHOW});SetForegroundWindow(w);}
 if tx.send(command).is_ok(){ctx.request_repaint();unsafe{InvalidateRect(w,std::ptr::null(),0);PostMessageW(w,WM_NULL,0,0);}}
}
impl Tray{
 #[cfg(windows)]
 pub fn new(ctx:&egui::Context,hwnd:isize)->Result<Self,String>{Self::new_impl(ctx,hwnd,false)}
 #[cfg(windows)]fn new_impl(ctx:&egui::Context,hwnd:isize,test_mode:bool)->Result<Self,String>{
  use tray_icon::{Icon,TrayIconBuilder,TrayIconEvent,MouseButton,menu::{Menu,MenuItem,MenuEvent}};
  use windows_sys::Win32::{System::Threading::GetCurrentThreadId,UI::WindowsAndMessaging::{GetMessageW,PeekMessageW,TranslateMessage,DispatchMessageW,MSG,PM_NOREMOVE}};
  let (tx,rx)=std::sync::mpsc::channel();let driver=tx.clone();let (ready_tx,ready_rx)=std::sync::mpsc::sync_channel(1);let ctx=ctx.clone();
  std::thread::Builder::new().name("pfd-native-tray".into()).spawn(move||{
   // This OS thread owns the icon and its menu. TrackPopupMenu never blocks
   // the render thread. A native message pump keeps running while GUI is hidden.
   let mut msg:MSG=unsafe{std::mem::zeroed()};unsafe{PeekMessageW(&mut msg,std::ptr::null_mut(),0,0,PM_NOREMOVE);}
   let wake_ctx=ctx.clone();let build=(||->Result<_,String>{
    let menu=Menu::new();let open=MenuItem::new("Mở Pickface Damage 1291",true,None);let exit=MenuItem::new("Thoát phần mềm",true,None);
    menu.append(&open).map_err(|e|e.to_string())?;menu.append(&exit).map_err(|e|e.to_string())?;
    let open_id=open.id().clone();let exit_id=exit.id().clone();
    let icon=TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("Pickface Damage 1291").with_menu_on_left_click(false).with_icon(Icon::from_rgba(crate::icon_art::rgba(64),64,64).map_err(|e|e.to_string())?).build().map_err(|e|e.to_string())?;
    let c=ctx.clone();let t=tx.clone();MenuEvent::set_event_handler(Some(move|event:MenuEvent|{if event.id==open_id{dispatch(hwnd,&t,&c,Command::Open)}else if event.id==exit_id{dispatch(hwnd,&t,&c,Command::Exit)}}));
    let c=ctx.clone();TrayIconEvent::set_event_handler(Some(move|event:TrayIconEvent|{if matches!(event,TrayIconEvent::DoubleClick{button:MouseButton::Left,..}){dispatch(hwnd,&tx,&c,Command::Open);}}));
    Ok(icon)
   })();
   let _icon=match build{Ok(v)=>v,Err(e)=>{let _=ready_tx.send(Err(e));return;}};
   if ready_tx.send(Ok(unsafe{GetCurrentThreadId()})).is_err(){return}
   unsafe{while GetMessageW(&mut msg,std::ptr::null_mut(),0,0)>0{
    if test_mode&&msg.hwnd.is_null()&&msg.message==TEST_MESSAGE{match msg.wParam{1=>dispatch(hwnd,&driver,&wake_ctx,Command::Open),2=>dispatch(hwnd,&driver,&wake_ctx,Command::Exit),_=>{}}continue;}
    TranslateMessage(&msg);DispatchMessageW(&msg);
   }}
  }).map_err(|e|e.to_string())?;
  let thread_id=ready_rx.recv_timeout(std::time::Duration::from_secs(5)).map_err(|_|"Không khởi tạo được khay hệ thống")??;
  Ok(Self{thread_id,hwnd,rx})
 }
 #[cfg(not(windows))]pub fn new(_: &egui::Context,_:isize)->Result<Self,String>{Err("Chỉ hỗ trợ khay Windows".into())}
 #[cfg(windows)]pub fn next(&self)->Option<Command>{self.rx.try_recv().ok()}
 #[cfg(not(windows))]pub fn next(&self)->Option<Command>{None}
 #[cfg(windows)]pub fn hide(&self){unsafe{windows_sys::Win32::UI::WindowsAndMessaging::ShowWindowAsync(self.hwnd as _,windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE);}}
 #[cfg(not(windows))]pub fn hide(&self){}
}
#[cfg(windows)]impl Drop for Tray{fn drop(&mut self){unsafe{windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(self.thread_id,windows_sys::Win32::UI::WindowsAndMessaging::WM_QUIT,0,0);}}}
#[cfg(windows)]pub fn hwnd(cc:&eframe::CreationContext<'_>)->Result<isize,String>{
 use raw_window_handle::{HasWindowHandle,RawWindowHandle};match cc.window_handle().map_err(|e|e.to_string())?.as_raw(){RawWindowHandle::Win32(w)=>Ok(w.hwnd.get()),_=>Err("Không tìm thấy cửa sổ Windows".into())}
}
#[cfg(not(windows))]pub fn hwnd(_: &eframe::CreationContext<'_>)->Result<isize,String>{Err("Chỉ hỗ trợ Windows".into())}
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

#[cfg(windows)]const TEST_MESSAGE:u32=windows_sys::Win32::UI::WindowsAndMessaging::WM_APP+0x129;
#[cfg(windows)]fn post_test(thread:u32,command:Command)->bool{unsafe{windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(thread,TEST_MESSAGE,if command==Command::Open{1}else{2},0)!=0}}
#[cfg(windows)]
pub fn eframe_lifecycle_test(path:&std::path::Path)->Result<(),String>{
 use std::{sync::{Arc,atomic::{AtomicUsize,Ordering}},time::{Duration,Instant}};
 use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
 // The test uses a real eframe HWND and Shell tray icon; no production identity,
 // database, network or app settings are accessed.
 struct Harness{tray:Tray,phase:Arc<AtomicUsize>,started:bool}
 impl eframe::App for Harness{
  fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
   if !self.started{
    self.started=true;
    let phase=self.phase.clone();let hwnd=self.tray.hwnd;let thread=self.tray.thread_id;
    std::thread::spawn(move||{
     let wait=|pred:&dyn Fn()->bool|{let deadline=Instant::now()+Duration::from_secs(5);while Instant::now()<deadline{if pred(){return true}std::thread::sleep(Duration::from_millis(20));}false};
     let visible=||unsafe{IsWindowVisible(hwnd as _)!=0};
     if !wait(&visible){std::process::exit(71)}
     for cycle in 0..2{
      // Request the same native hide operation used by the normal X handler.
      unsafe{windows_sys::Win32::UI::WindowsAndMessaging::ShowWindowAsync(hwnd as _,windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE);}
      if !wait(&||!visible()){std::process::exit(72)}
      if !post_test(thread,Command::Open){std::process::exit(76)}
      if !wait(&||visible()&&phase.load(Ordering::Acquire)>=cycle+1){std::process::exit(73)}
     }
     unsafe{windows_sys::Win32::UI::WindowsAndMessaging::ShowWindowAsync(hwnd as _,windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE);}
     if !wait(&||!visible()){std::process::exit(74)}
     if !post_test(thread,Command::Exit){std::process::exit(77)}
     if !wait(&||phase.load(Ordering::Acquire)==3){std::process::exit(75)}
    });
   }
   while let Some(cmd)=self.tray.next(){match cmd{Command::Open=>{self.phase.fetch_add(1,Ordering::Release);ctx.send_viewport_cmd(egui::ViewportCommand::Focus);},Command::Exit=>{self.phase.store(3,Ordering::Release);ctx.send_viewport_cmd(egui::ViewportCommand::Close);}}}
   egui::CentralPanel::default().show(ctx,|ui|{ui.label("Pickface native tray lifecycle test");});
  }
 }
 if path.exists(){return Err("Test output already exists".into())}
 let phase=Arc::new(AtomicUsize::new(0));let p=phase.clone();
 eframe::run_native("PFD 1291 tray lifecycle test",eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([400.,200.]),..Default::default()},Box::new(move |cc|{
  let tray=Tray::new_impl(&cc.egui_ctx,hwnd(cc).map_err(std::io::Error::other)?,true).map_err(std::io::Error::other)?;
  Ok(Box::new(Harness{tray,phase:p,started:false}))
 })).map_err(|e|e.to_string())?;
 if phase.load(Ordering::Acquire)!=3{return Err("Tray lifecycle did not complete".into())}
 std::fs::write(path,serde_json::to_vec_pretty(&serde_json::json!({"ok":true,"native_window":true,"hidden_reopen_cycles":2,"exit_from_hidden":true,"live_writes":false,"dispatch_path":"same native wake and GUI channel; programmatic trigger, not physical menu click"})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
}
#[cfg(not(windows))]
pub fn eframe_lifecycle_test(_: &std::path::Path)->Result<(),String>{Err("Windows only".into())}

#[cfg(windows)]
pub fn lifecycle_test(path:&std::path::Path)->Result<(),String>{
 use windows_sys::Win32::UI::WindowsAndMessaging::*;
 use std::time::{Duration,Instant};
 if path.exists(){return Err("Test output already exists".into())}
 let wide=|s:&str|s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<_>>();
 let class=wide("STATIC");let title=wide("PFD native tray self-test");
 let hwnd=unsafe{CreateWindowExW(0,class.as_ptr(),title.as_ptr(),WS_OVERLAPPEDWINDOW|WS_VISIBLE,100,100,360,180,std::ptr::null_mut(),std::ptr::null_mut(),std::ptr::null_mut(),std::ptr::null())};
 if hwnd.is_null(){return Err(format!("CreateWindowExW: {}",std::io::Error::last_os_error()))}
 struct Guard(windows_sys::Win32::Foundation::HWND);
 impl Drop for Guard{fn drop(&mut self){unsafe{if IsWindow(self.0)!=0{DestroyWindow(self.0);}}}}
 let _guard=Guard(hwnd);
 let ctx=egui::Context::default();let tray=Tray::new_impl(&ctx,hwnd as isize,true)?;
 let pump=||unsafe{let mut msg:MSG=std::mem::zeroed();while PeekMessageW(&mut msg,std::ptr::null_mut(),0,0,PM_REMOVE)!=0{TranslateMessage(&msg);DispatchMessageW(&msg);}};
 let wait=|pred:&mut dyn FnMut()->bool|{let deadline=Instant::now()+Duration::from_secs(5);loop{pump();if pred(){return true}if Instant::now()>=deadline{return false}std::thread::sleep(Duration::from_millis(15));}};
 let visible=||unsafe{IsWindowVisible(hwnd)!=0};
 if !wait(&mut ||visible()){return Err("Initial native window not visible".into())}
 for _ in 0..2{
  tray.hide();if !wait(&mut ||!visible()){return Err("Native hide failed".into())}
  if !post_test(tray.thread_id,Command::Open){return Err("Native tray pump did not accept Open".into())}
  let mut got=false;if !wait(&mut ||{if tray.next()==Some(Command::Open){got=true}got&&visible()}){return Err("Native tray reopen failed".into())}
 }
 tray.hide();if !wait(&mut ||!visible()){return Err("Native hide before exit failed".into())}
 if !post_test(tray.thread_id,Command::Exit){return Err("Native tray pump did not accept Exit".into())}
 if !wait(&mut ||tray.next()==Some(Command::Exit)){return Err("Native tray exit command failed".into())}
 unsafe{DestroyWindow(hwnd);}
 if unsafe{IsWindow(hwnd)}!=0{return Err("Native window still alive after exit".into())}
 std::fs::write(path,serde_json::to_vec_pretty(&serde_json::json!({"ok":true,"native_window":true,"hidden_reopen_cycles":2,"exit_from_hidden":true,"live_writes":false,"dispatch_path":"real Win32 HWND + independent tray icon message pump; programmatic trigger, no physical mouse"})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
}
#[cfg(not(windows))]
pub fn lifecycle_test(_: &std::path::Path)->Result<(),String>{Err("Windows only".into())}
