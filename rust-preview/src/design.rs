//! Shared, vector-drawn desktop controls used by the application and render tests.
use eframe::egui::{self,Color32,Pos2,Rect,Stroke,Vec2,RichText};
pub const BLUE:Color32=Color32::from_rgb(0,98,183);
pub const BG:Color32=Color32::from_rgb(246,248,250);
pub const BORDER:Color32=Color32::from_rgb(202,209,218);
pub const TEXT:Color32=Color32::from_rgb(26,33,42);
pub const HEADER:Color32=Color32::from_rgb(239,242,246);
pub fn icon(p:&egui::Painter,r:Rect,name:&str,c:Color32){
 let at=|x:f32,y:f32|Pos2::new(r.left()+r.width()*x/20.,r.top()+r.height()*y/20.);
 let stroke=Stroke::new(1.5_f32,c);
 let path=|v:&[(f32,f32)]|p.add(egui::Shape::line(v.iter().map(|&(x,y)|at(x,y)).collect(),stroke));
 let rect=|x:f32,y:f32,w:f32,h:f32|p.rect_stroke(Rect::from_min_max(at(x,y),at(x+w,y+h)),2.,stroke,egui::StrokeKind::Inside);
 match name{
 "entry"|"logs"=>{rect(4.,2.,12.,16.);path(&[(7.,6.),(13.,6.)]);path(&[(7.,10.),(13.,10.)]);path(&[(7.,14.),(11.,14.)]);}
 "list"=>{for y in [4.,10.,16.]{p.circle_filled(at(3.,y),1.1,c);path(&[(7.,y),(18.,y)]);}}
 "box"=>{path(&[(10.,2.),(18.,6.),(18.,14.),(10.,18.),(2.,14.),(2.,6.),(10.,2.),(10.,10.),(18.,6.)]);path(&[(2.,6.),(10.,10.),(10.,18.)]);}
 "settings"=>{p.circle_stroke(at(10.,10.),6.4,stroke);p.circle_stroke(at(10.,10.),2.6,stroke);for i in 0..8{let a=i as f32*std::f32::consts::TAU/8.;path(&[(10.+7.*a.cos(),10.+7.*a.sin()),(10.+9.*a.cos(),10.+9.*a.sin())]);}}
 "history"=>{p.circle_stroke(at(10.,10.),8.,stroke);path(&[(10.,5.),(10.,10.),(14.,12.)]);}
 "trash"=>{path(&[(2.,5.),(18.,5.)]);path(&[(5.,5.),(6.,18.),(14.,18.),(15.,5.)]);path(&[(7.,5.),(7.,2.),(13.,2.),(13.,5.)]);path(&[(8.,8.),(8.,15.)]);path(&[(12.,8.),(12.,15.)]);}
 "key"=>{p.circle_stroke(at(13.,6.),4.5,stroke);path(&[(10.,9.),(2.,17.),(5.,19.),(8.,16.),(6.,14.)]);}
 "image"=>{rect(2.,3.,16.,14.);p.circle_stroke(at(7.,7.),1.8,stroke);path(&[(3.,15.),(9.,10.),(12.,13.),(15.,9.),(18.,13.)]);}
 "device"=>{rect(2.,3.,16.,11.);path(&[(10.,14.),(10.,18.)]);path(&[(5.,18.),(15.,18.)]);}
 "save"=>{rect(3.,2.,14.,16.);rect(6.,2.,8.,6.);rect(6.,11.,8.,7.);}
 "edit"=>{path(&[(3.,17.),(4.,12.),(14.,2.),(18.,6.),(8.,16.),(3.,17.)]);path(&[(12.,4.),(16.,8.)]);}
 "tag"=>{path(&[(2.,3.),(10.,3.),(18.,11.),(11.,18.),(2.,9.),(2.,3.)]);p.circle_stroke(at(6.,6.),1.5,stroke);}
 "plus"=>{path(&[(10.,2.),(10.,18.)]);path(&[(2.,10.),(18.,10.)]);}
 "clipboard"=>{rect(4.,4.,12.,14.);rect(7.,2.,6.,4.);}
 "refresh"=>{path(&[(17.,8.),(17.,3.),(13.,3.)]);path(&[(3.,12.),(3.,17.),(7.,17.)]);p.circle_stroke(at(10.,10.),7.,stroke);}
 "send"=>{path(&[(2.,9.),(18.,2.),(14.,18.),(9.,12.),(2.,9.)]);path(&[(9.,12.),(18.,2.)]);}
 _=>{p.circle_stroke(at(10.,10.),7.,stroke);path(&[(6.,10.),(9.,13.),(14.,7.)]);}
 }
}
pub fn tab(ui:&mut egui::Ui,active:bool,name:&str,label:&str,enabled:bool)->egui::Response{
 let font=egui::FontId::proportional(17.);
 let color=if !enabled{Color32::GRAY}else if active{BLUE}else{TEXT};
 let galley=ui.painter().layout_no_wrap(label.to_owned(),font,color);
 let base=match name{"entry"=>190.,"list"=>230.,"box"=>190.,"settings"=>135.,"history"=>130.,"logs"=>105.,"trash"=>140.,"key"=>220.,_=>150.};
 let scale=((ui.ctx().screen_rect().width()-36.)/1354.).clamp(0.65,1.2);
 let (r,response)=ui.allocate_exact_size(Vec2::new((base*scale).max(galley.size().x+39.),46.),if enabled{egui::Sense::click()}else{egui::Sense::hover()});
 let p=ui.painter();
 if active||response.hovered()&&enabled{p.rect_filled(r,4.,Color32::from_rgb(232,242,253));}
 if active{p.rect_filled(Rect::from_min_max(Pos2::new(r.left(),r.bottom()-2.),r.right_bottom()),0.,BLUE);}
 icon(p,Rect::from_min_size(Pos2::new(r.left()+10.,r.center().y-9.),Vec2::splat(18.)),name,color);
 p.galley(Pos2::new(r.left()+33.,r.center().y-galley.size().y/2.),galley,color);
 response
}
pub fn heading(ui:&mut egui::Ui,name:&str,label:&str){
 let (r,_)=ui.allocate_exact_size(Vec2::new(ui.available_width().max(60.),44.),egui::Sense::hover());
 let p=ui.painter();p.rect_filled(r,3.,HEADER);p.line_segment([r.left_bottom(),r.right_bottom()],Stroke::new(1_f32,BORDER));
 icon(p,Rect::from_min_size(Pos2::new(r.left()+9.,r.center().y-9.),Vec2::splat(18.)),name,TEXT);
 p.text(Pos2::new(r.left()+35.,r.center().y),egui::Align2::LEFT_CENTER,label,bold_font(20.),TEXT);
 ui.add_space(5.);
}
pub fn panel(ui:&mut egui::Ui,add:impl FnOnce(&mut egui::Ui)){
 egui::Frame::new().fill(Color32::from_rgb(249,250,252)).stroke(Stroke::new(1_f32,BORDER)).corner_radius(7).inner_margin(egui::Margin::same(16)).show(ui,add);
}
pub fn primary(label:&str)->egui::Button<'_>{egui::Button::new(RichText::new(label).color(Color32::WHITE).strong()).fill(BLUE).stroke(Stroke::NONE).min_size(Vec2::new(110.,34.))}
pub fn status(ui:&mut egui::Ui,ok:bool,label:&str){let c=if ok{Color32::from_rgb(22,125,56)}else{Color32::from_rgb(174,99,12)};ui.horizontal(|ui|{let(r,_)=ui.allocate_exact_size(Vec2::splat(17.),egui::Sense::hover());icon(ui.painter(),r,"status",c);ui.colored_label(c,label);});}
pub fn date(ui:&mut egui::Ui,id:&str,value:&mut String){ui.push_id(id,|ui|{if let Ok(mut d)=chrono::NaiveDate::parse_from_str(value,"%Y-%m-%d"){if ui.add(egui_extras::DatePickerButton::new(&mut d).format("%d/%m/%Y")).changed(){*value=d.format("%Y-%m-%d").to_string();}}else{ui.add(egui::TextEdit::singleline(value).desired_width(100.));}});}
pub fn time(ui:&mut egui::Ui,id:&str,value:&mut String,max:u32){egui::ComboBox::from_id_salt(id).width(54.).selected_text(value.as_str()).show_ui(ui,|ui|{for v in 0..max{let s=format!("{v:02}");ui.selectable_value(value,s.clone(),s);}});}

pub fn icon_button(ui:&mut egui::Ui,name:&str,label:&str,enabled:bool,accent:bool,size:Vec2)->egui::Response{
 let color=if !enabled{Color32::from_gray(160)}else if accent{Color32::WHITE}else{TEXT};
 let galley=ui.painter().layout_no_wrap(label.to_owned(),egui::FontId::proportional(17.),color);
 let width=size.x.max(if label.is_empty(){34.}else{galley.size().x+48.});
 let(r,res)=ui.allocate_exact_size(Vec2::new(width,size.y.max(34.)),if enabled{egui::Sense::click()}else{egui::Sense::hover()});
 let p=ui.painter();let fill=if !enabled{Color32::from_rgb(235,238,241)}else if accent{if res.hovered(){Color32::from_rgb(0,83,158)}else{BLUE}}else if res.hovered(){Color32::from_rgb(230,240,252)}else{Color32::from_rgb(245,247,250)};
 p.rect(r,5.,fill,Stroke::new(1_f32,if accent&&enabled{BLUE}else{BORDER}),egui::StrokeKind::Inside);
 let x=if label.is_empty(){r.center().x-10.}else{r.center().x-(galley.size().x+30.)/2.};
 icon(p,Rect::from_min_size(Pos2::new(x,r.center().y-10.),Vec2::splat(20.)),color_name(name),color);
 if !label.is_empty(){p.galley(Pos2::new(x+30.,r.center().y-galley.size().y/2.),galley,color);}
 res
}
fn color_name(name:&str)->&str{name}
pub fn field(ui:&mut egui::Ui,value:&mut String,width:f32,editable:bool)->egui::Response{
 ui.add_sized([width.max(90.),36.],egui::TextEdit::singleline(value).interactive(editable))
}
pub fn section(ui:&mut egui::Ui,name:&str,title:&str,add:impl FnOnce(&mut egui::Ui)){
 let width=ui.available_width();
 egui::Frame::new().fill(Color32::from_rgb(249,250,252)).stroke(Stroke::new(1_f32,BORDER)).corner_radius(7).show(ui,|ui|{
  ui.set_width((width-2.).max(60.));let (r,_)=ui.allocate_exact_size(Vec2::new(ui.available_width(),46.),egui::Sense::hover());let p=ui.painter();
  p.rect_filled(r,egui::CornerRadius{nw:6,ne:6,sw:0,se:0},HEADER);p.line_segment([r.left_bottom(),r.right_bottom()],Stroke::new(1_f32,BORDER));icon(p,Rect::from_min_size(Pos2::new(r.left()+16.,r.center().y-11.),Vec2::splat(22.)),name,TEXT);
  p.text(Pos2::new(r.left()+48.,r.center().y),egui::Align2::LEFT_CENTER,title,bold_font(20.),TEXT);
  egui::Frame::new().inner_margin(egui::Margin::symmetric(16,12)).show(ui,add);
 });
}
pub fn info(ui:&mut egui::Ui,title:&str,body:&str){
 egui::Frame::new().fill(Color32::from_rgb(230,242,255)).stroke(Stroke::new(1_f32,Color32::from_rgb(189,215,246))).corner_radius(7).inner_margin(egui::Margin::same(14)).show(ui,|ui|{ui.set_width(ui.available_width());ui.horizontal_top(|ui|{let(r,_)=ui.allocate_exact_size(Vec2::splat(24.),egui::Sense::hover());ui.painter().circle_stroke(r.center(),10.,Stroke::new(2_f32,BLUE));ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,"i",egui::FontId::proportional(19.),BLUE);ui.vertical(|ui|{ui.label(RichText::new(title).strong());ui.label(body);});});});
}

pub fn bold_font(size:f32)->egui::FontId{egui::FontId::new(size,egui::FontFamily::Name("pfd-semibold".into()))}
pub fn header_cell(ui:&mut egui::Ui,label:&str){
 let r=ui.max_rect();ui.painter().rect_filled(r,0.,HEADER);ui.painter().line_segment([r.left_bottom(),r.right_bottom()],Stroke::new(1_f32,BORDER));ui.painter().line_segment([r.right_top(),r.right_bottom()],Stroke::new(1_f32,BORDER));
 ui.add(egui::Label::new(RichText::new(label).font(bold_font(15.))).truncate()).on_hover_text(label);
}
pub fn pill(ui:&mut egui::Ui,status:&str){
 let (fg,bg)=match status{"Đã duyệt"=>(Color32::from_rgb(20,114,49),Color32::from_rgb(222,246,228)),"Đã thu hồi"=>(Color32::from_rgb(173,32,40),Color32::from_rgb(255,231,233)),_=>(Color32::from_rgb(167,89,5),Color32::from_rgb(255,242,217))};
 egui::Frame::new().fill(bg).corner_radius(12).inner_margin(egui::Margin::symmetric(8,4)).show(ui,|ui|{ui.label(RichText::new(status).color(fg).size(15.));});
}
