use std::{path::{Path,PathBuf},fs::{File,OpenOptions},io::{Read,Write},sync::OnceLock,collections::BTreeMap};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
const GROUPS:[(&str,&str);8]=[("queue","Hàng đợi và phiếu local"),("cache","Danh sách hư hỏng và SKU"),("archive","Kho lịch sử và nhật ký đồng bộ"),("originals","Ảnh gốc"),("drafts","Ảnh nháp"),("image-cache","Bộ nhớ đệm ảnh"),("logs","Nhật ký trên máy"),("webview-data","WebView2 — dữ liệu giao diện")];
const CONFIG:&str="config";
#[derive(Clone,Debug)]struct Layout{root:PathBuf,groups:BTreeMap<String,PathBuf>}
static LAYOUT:OnceLock<R<Layout>>=OnceLock::new();
fn base()->R<PathBuf>{std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or("Thiếu LocalAppData".into())}
fn locator()->R<PathBuf>{Ok(base()?.join("PickfaceDamage1291-RustPreview.storage.json"))}
fn pending()->R<PathBuf>{Ok(base()?.join("PickfaceDamage1291-RustPreview.move.json"))}
fn group_ok(g:&str)->bool{g==CONFIG||GROUPS.iter().any(|(k,_)|*k==g)}
fn group_name(name:&str)->&str{
 for (g,db) in [("queue","outbox-v2.db"),("cache","read-cache-v2.db"),("archive","local-archive-v218.db")]{if name==db||["-wal","-shm","-journal"].iter().any(|suffix|name==format!("{db}{suffix}")){return g}}
 match name{"originals"|"drafts"|"image-cache"|"logs"|"webview-data"=>name,_=>CONFIG}
}
fn safe(meta:&std::fs::Metadata)->bool{
 if meta.file_type().is_symlink(){return false}
 #[cfg(windows)]{use std::os::windows::fs::MetadataExt;if meta.file_attributes()&0x400!=0{return false}}
 meta.is_file()||meta.is_dir()
}
fn checked_dir(p:&Path)->R<PathBuf>{let m=std::fs::symlink_metadata(p).map_err(err)?;if !p.is_absolute()||!safe(&m)||!m.is_dir(){return Err("Nơi lưu trữ không hợp lệ hoặc là liên kết".into())}p.canonicalize().map_err(err)}
fn load()->R<Layout>{
 let p=locator()?;let v=match std::fs::read_to_string(p){Ok(s)=>serde_json::from_str::<Value>(&s).map_err(err)?,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{let root=base()?.join("PickfaceDamage1291-RustPreview");std::fs::create_dir_all(&root).map_err(err)?;json!({"root":root})},Err(e)=>return Err(err(e))};
 let root=checked_dir(Path::new(v["root"].as_str().ok_or("Thiếu nơi lưu trữ")?))?;
 let mut groups=BTreeMap::new();
 if let Some(m)=v.get("groups"){let m=m.as_object().ok_or("Cấu hình nhóm không hợp lệ")?;for (k,v) in m{if !group_ok(k){return Err("Nhóm lưu trữ không hợp lệ".into())}let p=checked_dir(Path::new(v.as_str().ok_or("Thiếu đường dẫn nhóm")?))?;if p.starts_with(&root)||root.starts_with(&p)||groups.values().any(|x:&PathBuf|x.starts_with(&p)||p.starts_with(x)){return Err("Nơi lưu trữ bị chồng lấn".into())}groups.insert(k.clone(),p);}}
 Ok(Layout{root,groups})
}
fn layout()->R<Layout>{LAYOUT.get_or_init(load).clone()}
impl Layout{fn dir(&self,g:&str)->&Path{self.groups.get(g).map(PathBuf::as_path).unwrap_or(&self.root)}}
pub fn root()->R<PathBuf>{Ok(layout()?.root)}
pub fn path(name:&str)->R<PathBuf>{if !matches!(Path::new(name).components().next(),Some(std::path::Component::Normal(_)))||Path::new(name).components().count()!=1{return Err("Tên dữ liệu không hợp lệ".into())}let l=layout()?;let dir=checked_dir(l.dir(group_name(name)))?;let p=dir.join(name);match std::fs::symlink_metadata(&p){Ok(m) if !safe(&m)=>return Err("Đường dẫn dữ liệu là liên kết/reparse".into()),Ok(_)=>{},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(err(e))}Ok(p)}
pub fn instance_lock()->R<File>{use fs2::FileExt;let p=base()?.join("PickfaceDamage1291-RustPreview.lock");let f=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(p).map_err(err)?;FileExt::try_lock_exclusive(&f).map_err(|_|"Ứng dụng Rust đang chạy trong tài khoản Windows này. Vui lòng đóng phiên trước.")?;Ok(f)}
fn hash(p:&Path)->R<Vec<u8>>{let mut f=File::open(p).map_err(err)?;let mut h=Sha256::new();let mut buf=[0u8;65536];loop{let n=f.read(&mut buf).map_err(err)?;if n==0{break}h.update(&buf[..n]);}Ok(h.finalize().to_vec())}
fn members(l:&Layout,g:&str)->R<Vec<PathBuf>>{
 let dir=checked_dir(l.dir(g))?;let mut out=vec![];
 for e in std::fs::read_dir(dir).map_err(err)?{let e=e.map_err(err)?;let name=e.file_name();let name=name.to_str().ok_or("Tên file không hỗ trợ Unicode")?;if group_name(name)==g{out.push(e.path());}}
 out.sort();Ok(out)
}
fn measure(p:&Path)->R<(u64,u64)>{
 let m=std::fs::symlink_metadata(p).map_err(err)?;if !safe(&m){return Err("Có liên kết/reparse; không duyệt hoặc di chuyển".into())}
 if m.is_file(){return Ok((m.len(),1))}
 let mut n=0u64;let mut files=0u64;for e in std::fs::read_dir(p).map_err(err)?{let (b,f)=measure(&e.map_err(err)?.path())?;n=n.checked_add(b).ok_or("Dung lượng quá lớn")?;files=files.checked_add(f).ok_or("Số file quá lớn")?;}Ok((n,files))
}
fn measure_webview(p:&Path)->R<(u64,u64)>{let m=match std::fs::symlink_metadata(p){Ok(m)=>m,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok((0,0)),Err(e)=>return Err(err(e))};if !safe(&m){return Err("WebView2 chứa liên kết không an toàn".into())}if m.is_file(){return Ok((m.len(),1))}let entries=match std::fs::read_dir(p){Ok(e)=>e,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok((0,0)),Err(e)=>return Err(err(e))};let(mut bytes,mut count)=(0u64,0u64);for e in entries{let (b,n)=measure_webview(&e.map_err(err)?.path())?;bytes=bytes.saturating_add(b);count=count.saturating_add(n);}Ok((bytes,count))}
fn groups()->impl Iterator<Item=(&'static str,&'static str)>{GROUPS.into_iter().chain(std::iter::once((CONFIG,"Cấu hình và dữ liệu khác")))}
fn inventory_for(l:&Layout)->R<Value>{let mut rows=vec![];let mut total=0u64;let mut count=0u64;
 for (g,label) in groups(){let mut bytes=0u64;let mut files=0u64;for p in members(l,g)?{let (b,f)=if g=="webview-data"{measure_webview(&p)?}else{measure(&p)?};bytes=bytes.checked_add(b).ok_or("Dung lượng quá lớn")?;files=files.checked_add(f).ok_or("Số file quá lớn")?;}total=total.checked_add(bytes).ok_or("Dung lượng quá lớn")?;count=count.checked_add(files).ok_or("Số file quá lớn")?;rows.push(json!({"id":g,"label":label,"path":if g=="webview-data"{l.dir(g).join("webview-data")}else{l.dir(g).to_path_buf()},"bytes":bytes,"files":files}));}
 Ok(json!({"groups":rows,"total":total,"files":count,"root":l.root}))
}

pub fn webview_dir()->R<PathBuf>{let p=path("webview-data")?;std::fs::create_dir_all(&p).map_err(err)?;checked_dir(&p)}
fn legacy_webview()->R<PathBuf>{let p=std::env::current_exe().map_err(err)?;let mut name=p.file_name().ok_or("Thiếu tên EXE")?.to_os_string();name.push(".WebView2");Ok(p.with_file_name(name))}
fn legacy_status()->R<Value>{let p=legacy_webview()?;match std::fs::symlink_metadata(&p){Ok(m) if safe(&m)&&m.is_dir()=>{let(b,n)=measure_webview(&p)?;Ok(json!({"exists":true,"path":p,"bytes":b,"files":n}))},Ok(_)=>Err("Thư mục WebView2 cũ không an toàn".into()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(json!({"exists":false})),Err(e)=>Err(err(e))}}
fn validate_tree(p:&Path)->R<()> {let m=std::fs::symlink_metadata(p).map_err(err)?;if !safe(&m){return Err("Không dọn dữ liệu có liên kết/reparse".into())}if m.is_dir(){for e in std::fs::read_dir(p).map_err(err)?{validate_tree(&e.map_err(err)?.path())?;}}Ok(())}
fn delete_cache_tree(p:&Path)->R<()> {let m=match std::fs::symlink_metadata(p){Ok(m)=>m,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(err(e))};if !safe(&m){return Err("Không dọn liên kết/reparse".into())}if m.is_dir(){for e in std::fs::read_dir(p).map_err(err)?{delete_cache_tree(&e.map_err(err)?.path())?;}std::fs::remove_dir(p).map_err(err)}else{std::fs::remove_file(p).map_err(err)}}
fn clean_profile_cache(root:&Path)->R<()> {let root=checked_dir(root)?;let mut targets=Vec::new();for parent in [root.join("EBWebView"),root.clone()]{if !parent.exists(){continue}let parent=checked_dir(&parent)?;if !parent.starts_with(&root){return Err("Đường dẫn cache ngoài kho".into())}for leaf in ["GPUCache","ShaderCache","GrShaderCache","DawnGraphiteCache","DawnWebGPUCache"]{targets.push(parent.join(leaf));}let default=parent.join("Default");if default.exists(){let default=checked_dir(&default)?;if !default.starts_with(&root){return Err("Đường dẫn profile ngoài kho".into())}for leaf in ["Cache","Code Cache","GPUCache","DawnGraphiteCache","DawnWebGPUCache"]{targets.push(default.join(leaf));}}}for p in &targets{if p.exists(){validate_tree(p)?;}}for p in &targets{delete_cache_tree(p)?;}Ok(())}
pub fn schedule_webview_cleanup(legacy:bool)->R<()> {let _=layout()?;atomic_json(&pending()?,&json!({"action":if legacy{"clean_legacy_webview"}else{"clean_webview"}}))}
fn apply_webview_cleanup(l:&Layout,legacy:bool)->R<String>{if legacy{let p=legacy_webview()?;let m=match std::fs::symlink_metadata(&p){Ok(m)=>m,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok("Không còn thư mục WebView2 cũ.".into()),Err(e)=>return Err(err(e))};if !safe(&m)||!m.is_dir(){return Err("Thư mục WebView2 cũ không hợp lệ".into())}let p=checked_dir(&p)?;if l.root.starts_with(&p)||p.starts_with(&l.root)||l.groups.values().any(|v|v.starts_with(&p)||p.starts_with(v)){return Err("Không dọn thư mục trùng kho đang sử dụng".into())}validate_tree(&p)?;delete_cache_tree(&p)?;Ok("Đã dọn thư mục WebView2 cũ cạnh EXE.".into())}else{let p=l.dir("webview-data").join("webview-data");if p.exists(){clean_profile_cache(&p)?;}Ok("Đã dọn bộ nhớ đệm WebView2; giữ dữ liệu hồ sơ và nghiệp vụ.".into())}}

pub fn inventory()->R<Value>{let mut v=inventory_for(&layout()?)?;let p=base()?.join("PickfaceDamage1291-Device");let (bytes,files)=match std::fs::symlink_metadata(&p){Ok(_)=>measure(&p)?,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(0,0),Err(e)=>return Err(err(e))};v["fixed_device"]=json!({"path":p,"bytes":bytes,"files":files});v["legacy_webview"]=legacy_status().unwrap_or_else(|e|json!({"exists":false,"warning":e}));Ok(v)}
pub fn group_dir(g:&str)->R<PathBuf>{if !group_ok(g){return Err("Nhóm không hợp lệ".into())}Ok(layout()?.dir(g).to_path_buf())}
fn copy_item(src:&Path,dst:&Path)->R<()>{
 let m=std::fs::symlink_metadata(src).map_err(err)?;if !safe(&m){return Err("Dữ liệu chứa liên kết/reparse; giữ nguyên nguồn".into())}
 if m.is_dir(){std::fs::create_dir(dst).map_err(err)?;for e in std::fs::read_dir(src).map_err(err)?{let e=e.map_err(err)?;copy_item(&e.path(),&dst.join(e.file_name()))?;}return Ok(())}
 let before=hash(src)?;let mut from=File::open(src).map_err(err)?;let mut to=OpenOptions::new().write(true).create_new(true).open(dst).map_err(err)?;
 std::io::copy(&mut from,&mut to).map_err(err)?;to.sync_all().map_err(err)?;drop(to);
 if hash(dst)?!=before||hash(src)?!=before{return Err("Dữ liệu thay đổi khi sao chép; giữ nguyên nguồn".into())}Ok(())
}
fn same_tree(src:&Path,dst:&Path)->R<bool>{
 let a=std::fs::symlink_metadata(src).map_err(err)?;let b=std::fs::symlink_metadata(dst).map_err(err)?;
 if !safe(&a)||!safe(&b)||a.is_dir()!=b.is_dir(){return Ok(false)}
 if a.is_file(){return Ok(a.len()==b.len()&&hash(src)?==hash(dst)?)}
 let names=|p:&Path|->R<Vec<std::ffi::OsString>>{let mut n=std::fs::read_dir(p).map_err(err)?.map(|e|e.map(|e|e.file_name()).map_err(err)).collect::<R<Vec<_>>>()?;n.sort();Ok(n)};
 let n=names(src)?;if n!=names(dst)?{return Ok(false)}for x in n{if !same_tree(&src.join(&x),&dst.join(&x))?{return Ok(false)}}Ok(true)
}
// Delete only exact verified source files, never recursively delete an unverified tree.
fn remove_verified(src:&Path,dst:&Path)->R<()>{
 if !same_tree(src,dst)?{return Err("Nguồn đã thay đổi; không dọn bản cũ".into())}
 let m=std::fs::symlink_metadata(src).map_err(err)?;if !safe(&m){return Err("Nguồn không an toàn".into())}
 if m.is_file(){return std::fs::remove_file(src).map_err(err)}
 for e in std::fs::read_dir(src).map_err(err)?{let e=e.map_err(err)?;remove_verified(&e.path(),&dst.join(e.file_name()))?;}
 std::fs::remove_dir(src).map_err(err)
}
fn atomic_json(p:&Path,v:&Value)->R<()>{
 let tmp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4().simple()));let r=(||->R<()>{let mut f=OpenOptions::new().create_new(true).write(true).open(&tmp).map_err(err)?;f.write_all(&serde_json::to_vec(v).map_err(err)?).map_err(err)?;f.sync_all().map_err(err)?;drop(f);crate::secure::replace(&tmp,p)})();if r.is_err(){let _=std::fs::remove_file(tmp);}r
}
fn target_for(l:&Layout,parent:&Path,g:&str)->R<PathBuf>{
 if g!="all"&&!group_ok(g){return Err("Nhóm không hợp lệ".into())}
 let parent=checked_dir(parent)?;let dest=parent.join(format!("PickfaceDamage1291-Rust-{}-{}",g,uuid::Uuid::new_v4().simple()));
 if l.root.starts_with(&dest)||dest.starts_with(&l.root)||l.groups.values().any(|p|p.starts_with(&dest)||dest.starts_with(p)){return Err("Không chọn nơi nằm trong kho đang sử dụng".into())}
 // Device credentials and C# storage stay independent.
 let fixed=base()?;for n in ["PickfaceDamage1291-Device","PickfaceDamage1291"]{let p=fixed.join(n);if let Ok(p)=p.canonicalize(){if dest.starts_with(p){return Err("Không chọn thư mục định danh hoặc dữ liệu C#".into())}}}
 Ok(dest)
}
pub fn schedule_move(parent:&Path,g:&str,cleanup:bool)->R<()>{
 let l=layout()?;let dest=target_for(&l,parent,g)?;
 atomic_json(&pending()?,&json!({"group":g,"destination":dest,"cleanup":cleanup}))
}
fn selected(g:&str)->Vec<&str>{if g=="all"{groups().map(|(k,_)|k).collect()}else{vec![g]}}
fn copy_selection(l:&Layout,g:&str,dest:&Path)->R<Vec<(PathBuf,PathBuf)>>{
 if g!="all"&&!group_ok(g){return Err("Nhóm không hợp lệ".into())}
 let mut pairs=vec![];let mut bytes=0u64;
 for k in selected(g){for p in members(l,k)?{let (b,_)=measure(&p)?;bytes=bytes.checked_add(b).ok_or("Dung lượng quá lớn")?;let dst=dest.join(p.file_name().ok_or("Thiếu tên file")?);pairs.push((p,dst));}}
 let parent=dest.parent().ok_or("Thiếu thư mục đích")?;let free=fs2::available_space(parent).map_err(err)?;
 if free<bytes.saturating_add(16*1024*1024){return Err("Ổ đĩa đích không đủ dung lượng trống".into())}
 std::fs::create_dir(dest).map_err(err)?;
 for (p,d) in &pairs{copy_item(p,d)?;}
 for (p,d) in &pairs{if !same_tree(p,d)?{return Err("Đối chiếu dữ liệu không khớp; giữ nguyên nguồn".into())}}
 for db in ["outbox-v2.db","read-cache-v2.db","local-archive-v218.db"]{let p=dest.join(db);if p.exists(){let c=rusqlite::Connection::open_with_flags(&p,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(err)?;let result:String=c.query_row("PRAGMA integrity_check",[],|r|r.get(0)).map_err(err)?;if result!="ok"{return Err("Kiểm tra SQLite không đạt; giữ nguyên nguồn".into())}}}
 Ok(pairs)
}
fn next_layout(l:&Layout,g:&str,dest:PathBuf)->Layout{if g=="all"{Layout{root:dest,groups:BTreeMap::new()}}else{let mut n=l.clone();n.groups.insert(g.into(),dest);n}}
fn move_now(l:&Layout,g:&str,dest:&Path,cleanup:bool)->R<String>{
 if g!="all"&&!group_ok(g){return Err("Nhóm không hợp lệ".into())}let parent=checked_dir(dest.parent().ok_or("Thiếu thư mục đích")?)?;
 let name=dest.file_name().and_then(|x|x.to_str()).ok_or("Tên thư mục không hợp lệ")?;
 let prefix=format!("PickfaceDamage1291-Rust-{g}-");if !name.strip_prefix(&prefix).is_some_and(|s|s.len()==32&&s.bytes().all(|b|b.is_ascii_hexdigit()))||parent.join(name)!=dest{return Err("Thư mục đích không hợp lệ".into())}
 if l.root.starts_with(dest)||dest.starts_with(&l.root)||l.groups.values().any(|p|p.starts_with(dest)||dest.starts_with(p)){return Err("Nơi lưu trữ chồng lấn".into())}
 let fixed=base()?;for n in ["PickfaceDamage1291-Device","PickfaceDamage1291"]{if let Ok(p)=fixed.join(n).canonicalize(){if dest.starts_with(p){return Err("Không chọn thư mục định danh hoặc dữ liệu C#".into())}}}let pairs=copy_selection(l,g,dest)?;
 let n=next_layout(l,g,checked_dir(dest)?);atomic_json(&locator()?,&json!({"root":n.root,"groups":n.groups}))?;
 let mut retained=0; if cleanup{for (src,dst) in pairs{if remove_verified(&src,&dst).is_err(){retained+=1;}}}
 Ok(if !cleanup{"Đã chuyển nơi lưu. Bản dữ liệu cũ được giữ để dự phòng.".into()}else if retained>0{format!("Đã chuyển nơi lưu. Còn {retained} mục nguồn chưa dọn được; dữ liệu mới đã được xác minh.")}else{"Đã chuyển và giải phóng các file nguồn đã xác minh.".into()})
}
// Called under the single-instance lock, before any app worker or cached layout.
pub fn apply_pending()->R<Option<String>>{
 let p=pending()?;let raw=match std::fs::read_to_string(&p){Ok(s)=>s,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(None),Err(e)=>return Err(err(e))};
 let v:Value=serde_json::from_str(&raw).map_err(err)?;if let Some(action)=v["action"].as_str(){if !matches!(action,"clean_webview"|"clean_legacy_webview"){return Err("Thao tác lưu trữ không hợp lệ".into())}let l=load()?;std::fs::remove_file(&p).map_err(err)?;return apply_webview_cleanup(&l,action=="clean_legacy_webview").map(Some)}let g=v["group"].as_str().ok_or("Thiếu nhóm")?;let d=PathBuf::from(v["destination"].as_str().ok_or("Thiếu đích")?);
 let l=load()?;std::fs::remove_file(&p).map_err(err)?;move_now(&l,g,&d,v["cleanup"]==true).map(Some)
}
// Legacy egui path: schedule a verified full copy for next startup, preserving source.
pub fn relocate(parent:&Path)->R<PathBuf>{schedule_move(parent,"all",false)?;Ok(parent.to_path_buf())}
#[cfg(test)]mod tests{use super::*;
 #[test]fn webview_group_and_cache_cleanup(){let a=tempfile::tempdir().unwrap();let b=tempfile::tempdir().unwrap();let root=a.path().canonicalize().unwrap();let l=Layout{root:root.clone(),groups:BTreeMap::new()};let profile=root.join("webview-data/EBWebView/Default");std::fs::create_dir_all(profile.join("Cache")).unwrap();std::fs::write(profile.join("Cache/x"),b"abc").unwrap();std::fs::write(profile.join("Preferences"),b"prefs").unwrap();std::fs::write(root.join("theme-v219.json"),b"cfg").unwrap();let v=inventory_for(&l).unwrap();assert_eq!(v["total"],11);let rows=v["groups"].as_array().unwrap();assert_eq!(rows.iter().find(|r|r["id"]=="webview-data").unwrap()["bytes"],8);let dest=b.path().join("new");copy_selection(&l,"webview-data",&dest).unwrap();assert!(dest.join("webview-data/EBWebView/Default/Preferences").is_file());assert!(!dest.join("theme-v219.json").exists());clean_profile_cache(&root.join("webview-data")).unwrap();assert!(!profile.join("Cache").exists());assert!(profile.join("Preferences").exists());assert!(root.join("theme-v219.json").exists());}

 #[test]fn sqlite_group_preserves_data(){let a=tempfile::tempdir().unwrap();let b=tempfile::tempdir().unwrap();let l=Layout{root:a.path().canonicalize().unwrap(),groups:BTreeMap::new()};let db=l.root.join("outbox-v2.db");let c=rusqlite::Connection::open(&db).unwrap();c.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(v TEXT); INSERT INTO t VALUES ('pending');").unwrap();drop(c);std::fs::write(l.root.join("theme-v219.json"),b"cfg").unwrap();let dest=b.path().join("new");copy_selection(&l,"queue",&dest).unwrap();let c=rusqlite::Connection::open(dest.join("outbox-v2.db")).unwrap();let v:String=c.query_row("SELECT v FROM t",[],|r|r.get(0)).unwrap();assert_eq!(v,"pending");assert!(!dest.join("theme-v219.json").exists());assert!(db.exists());let n=next_layout(&l,"queue",dest.clone());assert_eq!(n.dir("queue"),dest.as_path());assert_eq!(n.dir("config"),l.root.as_path());}

 #[test]fn groups_and_totals(){let a=tempfile::tempdir().unwrap();let b=tempfile::tempdir().unwrap();let mut l=Layout{root:a.path().canonicalize().unwrap(),groups:BTreeMap::new()};std::fs::write(l.root.join("outbox-v2.db-wal"),b"123").unwrap();std::fs::write(l.root.join("theme-v219.json"),b"12").unwrap();std::fs::create_dir(l.root.join("logs")).unwrap();std::fs::write(l.root.join("logs/a"),b"1234").unwrap();assert_eq!(inventory_for(&l).unwrap()["total"],9);std::fs::create_dir(b.path().join("logs")).unwrap();std::fs::write(b.path().join("logs/b"),b"12345").unwrap();l.groups.insert("logs".into(),b.path().canonicalize().unwrap());assert_eq!(inventory_for(&l).unwrap()["total"],10);assert_eq!(group_name("outbox-v2.db-shm"),"queue");}
 #[test]fn copy_verify_and_safe_cleanup(){let a=tempfile::tempdir().unwrap();let b=tempfile::tempdir().unwrap();let p=a.path().join("originals");let q=b.path().join("originals");std::fs::create_dir(&p).unwrap();std::fs::write(p.join("x"),b"abc").unwrap();copy_item(&p,&q).unwrap();assert!(same_tree(&p,&q).unwrap());std::fs::write(p.join("x"),b"changed").unwrap();assert!(remove_verified(&p,&q).is_err());assert!(p.exists());std::fs::write(p.join("x"),b"abc").unwrap();remove_verified(&p,&q).unwrap();assert!(!p.exists());assert_eq!(std::fs::read(q.join("x")).unwrap(),b"abc");}
 #[test]fn move_all_merges_active_groups(){let a=tempfile::tempdir().unwrap();let b=tempfile::tempdir().unwrap();let c=tempfile::tempdir().unwrap();let mut l=Layout{root:a.path().canonicalize().unwrap(),groups:BTreeMap::new()};std::fs::write(l.root.join("theme-v219.json"),b"cfg").unwrap();std::fs::create_dir(l.root.join("logs")).unwrap();std::fs::write(l.root.join("logs/old"),b"stale").unwrap();std::fs::create_dir(b.path().join("logs")).unwrap();std::fs::write(b.path().join("logs/new"),b"active").unwrap();l.groups.insert("logs".into(),b.path().canonicalize().unwrap());let dest=c.path().join("new");copy_selection(&l,"all",&dest).unwrap();assert!(!dest.join("logs/old").exists());assert_eq!(std::fs::read(dest.join("logs/new")).unwrap(),b"active");assert!(next_layout(&l,"all",dest).groups.is_empty());}
}
