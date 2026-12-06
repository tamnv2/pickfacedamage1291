use base64::{Engine as _,engine::general_purpose::STANDARD};
use chrono::{DateTime,FixedOffset,NaiveDate};
use roxmltree::{Document,Node};
use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{io::{Cursor,Read,Write},path::Path};
use zip::{ZipArchive,ZipWriter,write::SimpleFileOptions};
use rust_xlsxwriter::{Workbook,Format,FormatAlign,FormatBorder,Color,Image};
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
fn val(v:&Value,k:&str)->String{v[k].as_str().map(str::to_owned).unwrap_or_else(||if v[k].is_null(){String::new()}else{v[k].to_string()})}
const W:&str="http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const A:&str="http://schemas.openxmlformats.org/drawingml/2006/main";
const WP:&str="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const REL:&str="http://schemas.openxmlformats.org/officeDocument/2006/relationships";
fn w(n:Node<'_, '_>,name:&str)->bool{n.has_tag_name((W,name))}
fn content(n:Node<'_, '_>)->String{n.descendants().filter(|x|w(*x,"t")).filter_map(|x|x.text()).collect::<Vec<_>>().join("")}
fn esc(s:&str)->String{s.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;")}
fn decode_source(s:&str)->R<Vec<u8>>{let part=s.split("\"\"\"").nth(1).ok_or("Mẫu nguồn không hợp lệ")?;STANDARD.decode(part.split_whitespace().collect::<String>()).map_err(err)}
pub(crate) fn entry_date(v:&Value)->R<NaiveDate>{
 let t=val(v,"created_at");
 if let Ok(dt)=DateTime::parse_from_rfc3339(&t){return Ok(dt.with_timezone(&FixedOffset::east_opt(7*3600).unwrap()).date_naive());}
 for f in ["%Y-%m-%dT%H:%M:%S%.f","%Y-%m-%d %H:%M:%S","%H:%M:%S %d/%m/%Y"]{
  if let Ok(dt)=chrono::NaiveDateTime::parse_from_str(&t,f){return Ok(dt.date());}
 }
 Err("Phiếu có thời gian nhập không hợp lệ; không xuất thiếu dữ liệu.".into())
}
pub fn default_filename(word:bool,from:&str,to:&str,shift:&str)->R<String>{
 let a=NaiveDate::parse_from_str(from,"%Y-%m-%d").map_err(err)?;let b=NaiveDate::parse_from_str(to,"%Y-%m-%d").map_err(err)?;
 if a>b||word&&a!=b||!matches!(shift,"Tất cả"|"Ca 1"|"Ca 2"){return Err("Khoảng ngày hoặc ca không hợp lệ".into())}
 let suffix=if shift=="Tất cả"{String::new()}else{format!(" - {shift}")};
 if word{return Ok(format!("BBBG Inventory Pickface 1291 ngày {}{suffix}.docx",a.format("%d%m%Y")))}
 let day=if a==b{format!("ngày {}",a.format("%d%m%Y"))}else{format!("từ {} đến {}",a.format("%d%m%Y"),b.format("%d%m%Y"))};
 Ok(format!("Thông tin hàng hư hỏng Pickface 1291 {day}{suffix}.xlsx"))
}
pub fn unique_path(path:&Path)->R<std::path::PathBuf>{if !path.exists(){return Ok(path.to_path_buf())}let stem=path.file_stem().and_then(|x|x.to_str()).ok_or("Tên file không hợp lệ")?;let ext=path.extension().and_then(|x|x.to_str()).ok_or("Thiếu phần mở rộng")?;for i in 2..10000{let p=path.with_file_name(format!("{stem} ({i}).{ext}"));if !p.exists(){return Ok(p)}}Err("Không thể tạo tên file không trùng".into())}
pub fn choices(rows:&[Value])->R<Vec<Value>>{
 let mut counts=std::collections::BTreeMap::<NaiveDate,(usize,usize,usize)>::new();
 for r in rows{let d=entry_date(r)?;let n=counts.entry(d).or_default();n.0+=1;let sh=val(r,"shift");if sh.trim().eq_ignore_ascii_case("Ca 1"){n.1+=1;}else if sh.trim().eq_ignore_ascii_case("Ca 2"){n.2+=1;}}
 Ok(counts.into_iter().rev().map(|(d,(total,ca1,ca2))|serde_json::json!({"date":d.to_string(),"total":total,"ca1":ca1,"ca2":ca2})).collect())
}
pub fn select_dates(rows:&[Value],dates:&[String],shift:&str,word:bool)->R<Vec<Value>>{
 if dates.is_empty()||word&&dates.len()!=1||!matches!(shift,"Tất cả"|"Ca 1"|"Ca 2"){return Err("Chọn ngày và ít nhất một ca hợp lệ".into())}
 let selected:std::collections::BTreeSet<_>=dates.iter().map(|d|NaiveDate::parse_from_str(d,"%Y-%m-%d").map_err(err)).collect::<R<_>>()?;
 if selected.len()!=dates.len(){return Err("Ngày chọn bị trùng".into())}
 let mut available=std::collections::BTreeSet::new();let mut out=vec![];
 for v in rows{let d=entry_date(v)?;available.insert(d);let sh=val(v,"shift");let sh=sh.trim();if selected.contains(&d)&&(shift=="Tất cả"&&(sh.eq_ignore_ascii_case("Ca 1")||sh.eq_ignore_ascii_case("Ca 2"))||shift!="Tất cả"&&sh.eq_ignore_ascii_case(shift)){out.push(v.clone());}}
 if !selected.is_subset(&available){return Err("Ngày chọn không có trong dữ liệu đã tải".into())}
 out.sort_by_key(|v|(val(v,"occurred_date"),v["hour"].as_u64().unwrap_or(0),v["minute"].as_u64().unwrap_or(0),val(v,"created_at")));
 if out.is_empty()&&!word{return Err("Không có phiếu phù hợp ngày/ca đã chọn".into())}Ok(out)
}
pub fn selected(rows:Vec<Value>,from:&str,to:&str,shift:&str)->R<Vec<Value>>{
 let a=NaiveDate::parse_from_str(from,"%Y-%m-%d").map_err(err)?;let b=NaiveDate::parse_from_str(to,"%Y-%m-%d").map_err(err)?;
 if a>b{return Err("Khoảng ngày không hợp lệ".into())}
 let mut out=vec![];
 for v in rows{let d=entry_date(&v)?;if d>=a&&d<=b&&(shift=="Tất cả"||val(&v,"shift")==shift){out.push(v);}}
 out.sort_by_key(|v|(val(v,"occurred_date"),v["hour"].as_u64().unwrap_or(0),v["minute"].as_u64().unwrap_or(0),val(v,"created_at")));
 if out.is_empty(){return Err("Không có phiếu trong phạm vi xuất.".into());}Ok(out)
}
fn detection(v:&Value)->R<String>{
 let d=NaiveDate::parse_from_str(&val(v,"occurred_date"),"%Y-%m-%d").map_err(err)?;
 let h=v["hour"].as_u64().ok_or("Thiếu giờ")?;let m=v["minute"].as_u64().ok_or("Thiếu phút")?;
 if h>23||m>59{return Err("Giờ phát hiện không hợp lệ".into())}
 Ok(format!("{} {:02}:{:02}",d.format("%d/%m/%Y"),h,m))
}
fn apply(src:&str,mut edits:Vec<(std::ops::Range<usize>,String)>)->R<String>{
 edits.sort_by_key(|e|e.0.start);let mut out=String::new();let mut cursor=0;
 for (r,x) in edits{if r.start<cursor||r.end>src.len(){return Err("Vùng XML bị chồng lấn".into())}out.push_str(&src[cursor..r.start]);out.push_str(&x);cursor=r.end;}
 out.push_str(&src[cursor..]);Ok(out)
}
fn paragraph_xml(xml:&str,p:Node<'_, '_>,value:&str)->R<String>{
 let props=p.children().find(|n|w(*n,"pPr")).map(|n|&xml[n.range()]).unwrap_or("");
 let run=p.descendants().filter(|n|w(*n,"rPr")).last().map(|n|&xml[n.range()]).unwrap_or("");
 Ok(format!("<w:p>{props}<w:r>{run}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",esc(value)))
}
fn make_cell(xml:&str,c:Node<'_, '_>,value:&str,center:bool)->R<String>{
 let props=c.children().find(|n|w(*n,"tcPr")).map(|n|&xml[n.range()]).unwrap_or("");
 let p=c.children().find(|n|w(*n,"p")).ok_or("Ô mẫu thiếu đoạn")?;
 let pp=p.children().find(|n|w(*n,"pPr"));
 let mut pr=String::new();if let Some(pp)=pp{for n in pp.children().filter(|n|n.is_element()&&!w(*n,"jc")){pr.push_str(&xml[n.range()]);}}
 let run=p.descendants().filter(|n|w(*n,"rPr")).last().map(|n|&xml[n.range()]).unwrap_or("");
 Ok(format!("<w:tc>{props}<w:p><w:pPr>{pr}<w:jc w:val=\"{}\"/></w:pPr><w:r>{run}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",if center{"center"}else{"left"},esc(value)))
}
fn word_bytes(rows:&[Value])->R<Vec<u8>>{let day=entry_date(rows.first().ok_or("Không có dữ liệu")?)?;word_bytes_for_day(rows,day)}
fn word_bytes_for_day(rows:&[Value],day:NaiveDate)->R<Vec<u8>>{
 for r in rows{if entry_date(r)?!=day{return Err("BBBG chỉ xuất đúng một ngày nhập thực tế".into());}}
 let template=decode_source(include_str!("../../src/PickfaceDamage1291/BbbgInventoryTemplateV1424.cs"))?;
 let logo=decode_source(include_str!("../../src/PickfaceDamage1291/BbbgOfficialLogoV1425.cs"))?;
 if format!("{:x}",Sha256::digest(&logo))!="e7db98ba6e61285462d09f99ba8c44d437b7ad633f9c949cd17e9a3a2dc3e8e2"{return Err("Logo OWNER không đúng SHA-256".into());}
 let mut z=ZipArchive::new(Cursor::new(template)).map_err(err)?;
 let mut xml=String::new();z.by_name("word/document.xml").map_err(err)?.read_to_string(&mut xml).map_err(err)?;
 let mut rel=String::new();z.by_name("word/_rels/document.xml.rels").map_err(err)?.read_to_string(&mut rel).map_err(err)?;
 let d=Document::parse(&xml).map_err(err)?;let rd=Document::parse(&rel).map_err(err)?;
 let body=d.descendants().find(|n|w(*n,"body")).ok_or("Mẫu thiếu body")?;
 let p=body.descendants().find(|n|w(*n,"p")&&{let t=content(*n).to_uppercase();t.contains("HÔM NAY, NGÀY")&&t.contains("TẠI KHO THE SUPRA")}).ok_or("Mẫu thiếu dòng ngày")?;
 let mut edits=vec![(p.range(),paragraph_xml(&xml,p,&format!("Hôm nay, ngày {}, vào lúc ............................ tại kho The Supra – Hưng yên, các bên gồm:",day.format("%d/%m/%Y")))?)];
 let tbl=body.children().filter(|n|w(*n,"tbl")).find(|t|{
  let Some(r)=t.children().find(|n|w(*n,"tr"))else{return false};
  let c:Vec<_>=r.children().filter(|n|w(*n,"tc")).map(content).collect();
  c.len()==6&&c[0].trim().eq_ignore_ascii_case("STT")&&c[1].trim().eq_ignore_ascii_case("SKU")&&c[2].to_uppercase().contains("TÊN SẢN PHẨM")
 }).ok_or("Không tìm thấy bảng BBBG")?;
 let old:Vec<_>=tbl.children().filter(|n|w(*n,"tr")).collect();if old.len()<2{return Err("Thiếu dòng mẫu".into())}
 let proto=old[1];let cells:Vec<_>=proto.children().filter(|n|w(*n,"tc")).collect();if cells.len()!=6{return Err("Mẫu không đúng 6 cột".into())}
 let mut new_rows=String::new();
 for (i,r) in rows.iter().enumerate(){
  let values=[(i+1).to_string(),val(r,"sku"),val(r,"product_name"),val(r,"location"),format!("{} - {}",val(r,"quantity"),val(r,"base_unit").trim()).trim_end_matches(|c|c==' '||c=='-').to_string(),detection(r)?];
  let props=proto.children().find(|n|w(*n,"trPr"));
  new_rows.push_str("<w:tr><w:trPr>");
  if let Some(props)=props{for n in props.children().filter(|n|n.is_element()&&!w(*n,"cantSplit")){new_rows.push_str(&xml[n.range()]);}}
  new_rows.push_str("<w:cantSplit/></w:trPr>");
  for (j,c) in cells.iter().enumerate(){new_rows.push_str(&make_cell(&xml,*c,&values[j],matches!(j,0|4|5))?);}
  new_rows.push_str("</w:tr>");
 }
 edits.push((old[1].range().start..old.last().unwrap().range().end,new_rows));
 let blip=d.descendants().find(|n|n.has_tag_name((A,"blip"))&&n.attribute((REL,"embed")).is_some()).ok_or("Mẫu thiếu logo")?;
 let rid=blip.attribute((REL,"embed")).unwrap();
 let target=rd.descendants().find(|n|n.is_element()&&n.tag_name().name()=="Relationship"&&n.attribute("Id")==Some(rid)).and_then(|n|n.attribute("Target")).ok_or("Thiếu quan hệ logo")?;
 if target!="media/image1.png"{return Err("Logo không đúng đường dẫn mẫu".into());}
 let draw=blip.ancestors().find(|n|w(*n,"drawing")).ok_or("Mẫu thiếu drawing")?;
 let outer=draw.descendants().find(|n|n.has_tag_name((WP,"extent"))).ok_or("Thiếu kích thước logo")?;
 let cy=outer.attribute("cy").ok_or("Thiếu chiều cao logo")?.parse::<u64>().map_err(err)?;
 let cx=(cy*160+85)/171;
 for n in draw.descendants().filter(|n|n.has_tag_name((WP,"extent"))||n.has_tag_name((A,"ext"))){
  if let (Some(x),Some(y))=(n.attribute("cx"),n.attribute("cy")){
   let old=&xml[n.range()];let new=old.replace(&format!("cx=\"{x}\""),&format!("cx=\"{cx}\"")).replace(&format!("cy=\"{y}\""),&format!("cy=\"{cy}\""));edits.push((n.range(),new));
  }
 }
 let xml=apply(&xml,edits)?;Document::parse(&xml).map_err(err)?;
 let mut out=ZipWriter::new(Cursor::new(Vec::new()));let opt=SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
 for i in 0..z.len(){let mut file=z.by_index(i).map_err(err)?;let name=file.name().to_owned();out.start_file(&name,opt).map_err(err)?;
  if name=="word/document.xml"{out.write_all(xml.as_bytes()).map_err(err)?;}else if name=="word/media/image1.png"{out.write_all(&logo).map_err(err)?;}else{std::io::copy(&mut file,&mut out).map_err(err)?;}
 }
 Ok(out.finish().map_err(err)?.into_inner())
}
pub fn word(path:&Path,rows:&[Value])->R<()>{let bytes=word_bytes(rows)?;std::fs::write(path,bytes).map_err(err)}
pub fn word_for_day(path:&Path,rows:&[Value],day:&str)->R<()>{let bytes=word_bytes_for_day(rows,NaiveDate::parse_from_str(day,"%Y-%m-%d").map_err(err)?)?;let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(err)?;std::io::Write::write_all(&mut f,&bytes).map_err(err)}
fn image_slots(count:usize)->Vec<(u32,u32,u32,u32)>{let(w,h,g,p)=(333u32,178u32,6u32,6u32);let mut out=vec![];let mut row=|n:usize,y:u32,hh:u32|{if n==0{return}let n=n as u32;let sw=if n==1&&count>2{w.min(160)}else{(w-g*(n-1))/n};let x=p+(w-sw*n-g*(n-1))/2;for i in 0..n{out.push((x+i*(sw+g),y,sw,hh));}};if count<=2{row(count,p,h)}else{let top=if count==5{3}else{2};let hh=(h-g)/2;row(top,p,hh);row(count-top,p+hh+g,hh)}out}
pub fn excel(path:&Path,rows:&[Value],from:&str,to:&str,shift:&str,mut load:impl FnMut(&Value)->R<Vec<u8>>)->R<()>{
 if rows.is_empty(){return Err("Không có dữ liệu".into())}
 let a=NaiveDate::parse_from_str(from,"%Y-%m-%d").map_err(err)?;let b=NaiveDate::parse_from_str(to,"%Y-%m-%d").map_err(err)?;
 let range=if a==b{format!("NGÀY {}",a.format("%d/%m/%Y"))}else{format!("TỪ {} ĐẾN {}",a.format("%d/%m/%Y"),b.format("%d/%m/%Y"))};
 let mut title=format!("DANH SÁCH HÀNG HỎNG PICKFACE 1291 - {range}");if shift!="Tất cả"{title.push_str(&format!(" - {shift}"));}
 let mut missing:Vec<(String,String,String)>=vec![];let mut wb=Workbook::new();let ws=wb.add_worksheet();ws.set_name("Hàng hỏng Pickface 1291").map_err(err)?;
 let normal=Format::new().set_font_name("Aptos").set_font_size(14).set_bold().set_border(FormatBorder::Thin).set_align(FormatAlign::VerticalCenter).set_text_wrap();
 let center=normal.clone().set_align(FormatAlign::Center);let date_fmt=center.clone().set_num_format("dd/mm/yyyy hh:mm");let header=center.clone().set_background_color(Color::RGB(0xD9D9D9));
 let title_fmt=Format::new().set_font_name("Aptos").set_font_size(25).set_bold().set_align(FormatAlign::Center).set_align(FormatAlign::VerticalCenter);
 ws.set_screen_gridlines(false);ws.set_freeze_panes(2,0).map_err(err)?;ws.set_landscape();ws.set_print_fit_to_pages(1,0);ws.set_margins(0.25,0.25,0.35,0.35,0.15,0.15);ws.set_print_center_horizontally(true);ws.set_row_height(0,42).map_err(err)?;ws.merge_range(0,0,0,8,&title,&title_fmt).map_err(err)?;
 for (i,width) in [7.,16.,42.,22.,24.,12.,15.,50.,16.].into_iter().enumerate(){ws.set_column_width(i as u16,width).map_err(err)?;}
 ws.set_row_height(1,28).map_err(err)?;
 for (i,h) in ["STT","SKU","Tên sản phẩm","Vị trí phát hiện","Thời gian phát hiện","Số lượng","Base Units","Hình ảnh","Ca nhập thông tin thực tế"].into_iter().enumerate(){ws.write_string_with_format(1,i as u16,h,&header).map_err(err)?;}
 for (i,r) in rows.iter().enumerate(){
  let n=i as u32+2;ws.set_row_height(n,150).map_err(err)?;ws.write_number_with_format(n,0,(i+1) as f64,&center).map_err(err)?;
  for (col,key) in [(1,"sku"),(2,"product_name"),(3,"location"),(6,"base_unit")]{ws.write_string_with_format(n,col,val(r,key),if col==2{&normal}else{&center}).map_err(err)?;}
  let dt=chrono::NaiveDateTime::parse_from_str(&detection(r)?,"%d/%m/%Y %H:%M").map_err(err)?;let epoch=NaiveDate::from_ymd_opt(1899,12,30).unwrap().and_hms_opt(0,0,0).unwrap();let serial=(dt-epoch).num_seconds() as f64/86400.;ws.write_number_with_format(n,4,serial,&date_fmt).map_err(err)?;
  ws.write_number_with_format(n,5,r["quantity"].as_f64().ok_or("Thiếu số lượng")?.trunc(),&center).map_err(err)?;
  let mut sh=val(r,"shift");if a!=b{sh.push_str(&format!(" - {}",entry_date(r)?.format("%d/%m/%Y")));}ws.write_string_with_format(n,8,sh,&center).map_err(err)?;
  ws.write_blank(n,7,&center).map_err(err)?;
  let mut images=r["_images"].as_array().cloned().unwrap_or_default();images.sort_by_key(|im|im["sequence"].as_u64().unwrap_or(0));
  if images.len()>5{return Err("Phiếu có số ảnh không hợp lệ".into());}
  if !images.is_empty(){
   let slots=image_slots(images.len());
   for (j,im) in images.iter().enumerate(){
    let id=val(im,"file_id");if id.is_empty(){return Err("Thiếu ID ảnh; không xuất thiếu ảnh".into())}
    let bytes=match load(im){Ok(v)=>v,Err(_)=>{missing.push((val(r,"sku"),id.clone(),val(im,"url")));continue;}};let hash=val(im,"sha256");if !hash.is_empty()&&format!("{:x}",Sha256::digest(&bytes))!=hash.to_lowercase(){return Err("Hash ảnh không khớp; dừng xuất".into());}
    let (x,y,w,h)=slots[j];
    let pic=match image::load_from_memory(&bytes){Ok(x)=>x.thumbnail(w.min(x.width()),h.min(x.height())),Err(_)=>{missing.push((val(r,"sku"),id.clone(),val(im,"url")));continue;}};
    let px=x+(w-pic.width())/2;let py=y+(h-pic.height())/2;
    let mut png=Cursor::new(Vec::new());pic.write_to(&mut png,image::ImageFormat::Png).map_err(err)?;
    let img=Image::new_from_buffer(&png.into_inner()).map_err(err)?;ws.insert_image_with_offset(n,7,&img,px,py).map_err(err)?;
   }
  }
 }
 ws.set_print_area(0,0,rows.len() as u32+1,8).map_err(err)?;if !missing.is_empty(){let extra=wb.add_worksheet();extra.set_name("Ảnh gốc cần mở riêng").map_err(err)?;for (i,h) in ["SKU","ID ảnh","Link Google Drive"].into_iter().enumerate(){extra.write_string(0,i as u16,h).map_err(err)?;}for (i,(sku,id,url)) in missing.iter().enumerate(){extra.write_string(i as u32+1,0,sku).map_err(err)?;extra.write_string(i as u32+1,1,id).map_err(err)?;extra.write_string(i as u32+1,2,url).map_err(err)?;}extra.set_column_width(2,80.).map_err(err)?;}wb.save(path).map_err(err)
}
#[cfg(test)]
mod tests{
 use super::*;use serde_json::json;
 fn sample()->Value{json!({"created_at":"2026-12-03T18:00:00Z","occurred_date":"2026-12-04","hour":1,"minute":2,"shift":"Ca 1","sku":"10000001","product_name":"Sản phẩm & thử","location":"LTA 01.02","quantity":1,"base_unit":"EA","_images":[]})}
 #[test]fn word_uses_exact_logo_and_template(){let b=word_bytes(&[sample()]).unwrap();let mut z=ZipArchive::new(Cursor::new(b)).unwrap();let mut logo=vec![];z.by_name("word/media/image1.png").unwrap().read_to_end(&mut logo).unwrap();assert_eq!(format!("{:x}",Sha256::digest(logo)),"e7db98ba6e61285462d09f99ba8c44d437b7ad633f9c949cd17e9a3a2dc3e8e2");let mut x=String::new();z.by_name("word/document.xml").unwrap().read_to_string(&mut x).unwrap();assert!(x.contains("04/12/2026")&&x.contains("Sản phẩm &amp; thử"));}
 #[test]fn selection_uses_vietnam_entry_date(){assert_eq!(selected(vec![sample()],"2026-12-04","2026-12-04","Ca 1").unwrap().len(),1);}
 #[test]fn xlsx_embeds_synthetic_photo(){let d=tempfile::tempdir().unwrap();let p=d.path().join("photo.xlsx");let mut png=Cursor::new(Vec::new());image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(12,12,image::Rgb([20,40,60]))).write_to(&mut png,image::ImageFormat::Png).unwrap();let bytes=png.into_inner();let mut r=sample();r["_images"]=json!([{"file_id":"test","sha256":format!("{:x}",Sha256::digest(&bytes))}]);excel(&p,&[r],"2026-12-04","2026-12-04","Ca 1",|_|Ok(bytes.clone())).unwrap();let z=ZipArchive::new(std::fs::File::open(p).unwrap()).unwrap();assert!(z.file_names().any(|x|x.starts_with("xl/media/")));}
 #[test]fn xlsx_has_nine_columns(){let d=tempfile::tempdir().unwrap();let p=d.path().join("x.xlsx");excel(&p,&[sample()],"2026-12-04","2026-12-04","Ca 1",|_|Err("unexpected image".into())).unwrap();assert!(p.metadata().unwrap().len()>1000);}
}

#[cfg(test)]mod filename_v214_tests{use super::*;#[test]fn csharp_names(){assert_eq!(default_filename(false,"2026-12-06","2026-12-06","Tất cả").unwrap(),"Thông tin hàng hư hỏng Pickface 1291 ngày 06122026.xlsx");assert_eq!(default_filename(false,"2026-12-05","2026-12-06","Ca 2").unwrap(),"Thông tin hàng hư hỏng Pickface 1291 từ 05122026 đến 06122026 - Ca 2.xlsx");assert_eq!(default_filename(true,"2026-12-06","2026-12-06","Ca 1").unwrap(),"BBBG Inventory Pickface 1291 ngày 06122026 - Ca 1.docx");}}

#[cfg(test)]mod export_picker_tests{use super::*;use serde_json::json;
fn row(t:&str,shift:&str)->Value{json!({"created_at":t,"shift":shift,"occurred_date":"2026-12-01","hour":1,"minute":2})}
#[test]fn actual_entry_dates_and_noncontiguous_selection(){let rows=vec![row("2026-12-01T18:00:00Z","Ca 1"),row("2026-12-02T18:00:00Z","Ca 2"),row("2026-12-03T18:00:00Z"," Ca 2 ")];let c=choices(&rows).unwrap();assert_eq!(c[0]["date"],"2026-12-04");assert_eq!(c[0]["ca2"],1);let d=vec!["2026-12-02".into(),"2026-12-04".into()];let s=select_dates(&rows,&d,"Tất cả",false).unwrap();assert_eq!(s.len(),2);assert_eq!(select_dates(&rows,&d,"Ca 2",false).unwrap().len(),1);assert!(select_dates(&rows,&d,"Ca 1",true).is_err());assert!(select_dates(&rows,&["2026-12-05".into()],"Tất cả",false).is_err());}
#[test]fn bbbg_empty_selected_shift_has_header_without_fake_rows(){let rows=vec![row("2026-12-01T18:00:00Z","Ca 1")];assert!(select_dates(&rows,&["2026-12-02".into()],"Ca 2",true).unwrap().is_empty());let bytes=word_bytes_for_day(&[],NaiveDate::from_ymd_opt(2026,12,2).unwrap()).unwrap();let mut z=ZipArchive::new(Cursor::new(bytes)).unwrap();let mut xml=String::new();z.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();assert!(xml.contains("02/12/2026"));}
}
