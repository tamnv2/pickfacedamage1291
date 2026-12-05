use eframe::egui;
use std::collections::HashMap;
use base64::Engine;
struct Atlas{size:[usize;2],pixels:Vec<egui::Color32>}
fn update(atlases:&mut HashMap<egui::TextureId,Atlas>,out:&egui::FullOutput){
 for(id,delta)in &out.textures_delta.set{
  let size=delta.image.size();
  let pixels:Vec<_>=match &delta.image{egui::ImageData::Color(c)=>c.pixels.clone(),egui::ImageData::Font(f)=>f.srgba_pixels(None).collect()};
  if let Some([x,y])=delta.pos{let a=atlases.get_mut(id).expect("texture");for j in 0..size[1]{let to=(y+j)*a.size[0]+x;let from=j*size[0];a.pixels[to..to+size[0]].copy_from_slice(&pixels[from..from+size[0]]);}}
  else{atlases.insert(*id,Atlas{size,pixels});}
 }
}
fn cross(a:egui::Pos2,b:egui::Pos2,c:egui::Pos2)->f32{(b.x-a.x)*(c.y-a.y)-(b.y-a.y)*(c.x-a.x)}
fn raster(ctx:&egui::Context,out:egui::FullOutput,atlases:&HashMap<egui::TextureId,Atlas>,w:u32,h:u32)->image::RgbaImage{
 let mut img=image::RgbaImage::from_pixel(w,h,image::Rgba([245,245,245,255]));
 let prim=ctx.tessellate(out.shapes,out.pixels_per_point);
 for p in prim{
  let egui::epaint::Primitive::Mesh(m)=p.primitive else{continue};
  let Some(tex)=atlases.get(&m.texture_id)else{continue};
  for tri in m.indices.chunks_exact(3){
   let a=m.vertices[tri[0] as usize];let b=m.vertices[tri[1] as usize];let c=m.vertices[tri[2] as usize];
   let area=cross(a.pos,b.pos,c.pos);if area.abs()<0.0001{continue}
   let minx=a.pos.x.min(b.pos.x).min(c.pos.x).floor().max(p.clip_rect.min.x).max(0.) as u32;
   let miny=a.pos.y.min(b.pos.y).min(c.pos.y).floor().max(p.clip_rect.min.y).max(0.) as u32;
   let maxx=a.pos.x.max(b.pos.x).max(c.pos.x).ceil().min(p.clip_rect.max.x).min(w as f32).max(0.) as u32;
   let maxy=a.pos.y.max(b.pos.y).max(c.pos.y).ceil().min(p.clip_rect.max.y).min(h as f32).max(0.) as u32;
   let ca=a.color.to_array();let cb=b.color.to_array();let cc=c.color.to_array();
   for y in miny..maxy{for x in minx..maxx{
    let pt=egui::pos2(x as f32+0.5,y as f32+0.5);
    let u=cross(b.pos,c.pos,pt)/area;let v=cross(c.pos,a.pos,pt)/area;let z=1.-u-v;if u<0.||v<0.||z<0.{continue}
    let uvx=(u*a.uv.x+v*b.uv.x+z*c.uv.x).clamp(0.,1.);let uvy=(u*a.uv.y+v*b.uv.y+z*c.uv.y).clamp(0.,1.);
    let tx=((uvx*tex.size[0] as f32) as usize).min(tex.size[0]-1);let ty=((uvy*tex.size[1] as f32) as usize).min(tex.size[1]-1);
    let t=tex.pixels[ty*tex.size[0]+tx].to_array();
    let color=[0,1,2,3].map(|i|(u*ca[i] as f32+v*cb[i] as f32+z*cc[i] as f32)*t[i] as f32/255.);
    let dst=img.get_pixel_mut(x,y);let alpha=color[3]/255.;
    for i in 0..3{dst.0[i]=(color[i]+dst.0[i] as f32*(1.-alpha)).clamp(0.,255.) as u8;}
   }}
  }
 }
 img
}
fn render(tab:u8,w:u32,h:u32)->image::RgbaImage{
 let ctx=egui::Context::default();crate::configure_style(&ctx);ctx.set_pixels_per_point(1.);
 let mut app=crate::live::LiveUi::synthetic(&ctx,if tab>=9{1}else{tab});let mut owner=if tab>=9{crate::device_admin::Panel::synthetic(tab==10)}else{crate::device_admin::Panel::new()};let mut settings=false;let mut atlases=HashMap::new();
 let mut result=None;
 for frame in 0..8{
  let raw=egui::RawInput{time:Some(frame as f64*0.2),screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(w as f32,h as f32))),..Default::default()};
  let out=ctx.run(raw,|ctx|{
   crate::app_header(ctx,&mut app,&mut settings,&mut owner);
   egui::TopBottomPanel::bottom("status_strip").frame(egui::Frame::new().fill(crate::design::HEADER).inner_margin(egui::Margin::symmetric(16,8))).show(ctx,|ui|app.status_strip(ui));
   egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::design::BG).inner_margin(egui::Margin::same(16))).show(ctx,|ui|{if owner.open{egui::ScrollArea::both().show(ui,|ui|owner.show(ui,ctx));}else{egui::ScrollArea::vertical().show(ui,|ui|app.show(ui,ctx));}});
  });
  update(&mut atlases,&out);result=Some(out);
 }
 raster(&ctx,result.unwrap(),&atlases,w,h)
}
#[test]
fn synthetic_legacy_ui_evidence(){
 let out=std::env::var_os("PFD_UI_EVIDENCE").map(std::path::PathBuf::from);
 if let Some(p)=&out{std::fs::create_dir_all(p).unwrap();}
 for (tab,w,h,name) in [(0,980,680,"device-pending"),(1,1408,1006,"entry"),(1,980,680,"entry-minimum"),(2,1408,1006,"reports"),(3,1408,1006,"sku"),(4,1408,1006,"trash"),(5,1408,1006,"audit"),(7,1408,1006,"logs"),(8,1408,1006,"edit"),(9,1408,1006,"owner-locked"),(10,1408,1006,"owner-active"),(10,980,680,"owner-minimum")]{
  let img=render(tab,w,h);assert!(img.pixels().any(|p|p[0]<100&&p[1]<100&&p[2]<100),"empty render {name}");
  if let Some(p)=&out{img.save(p.join(format!("{name}.png"))).unwrap();if matches!(name,"entry"|"reports"|"owner-locked"|"owner-active"|"edit"){let mut buf=vec![];let rgb=image::DynamicImage::ImageRgba8(img).resize(800,650,image::imageops::FilterType::Triangle).to_rgb8();image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf,75).encode_image(&rgb).unwrap();println!("PFD_UI_{name}:{}",base64::engine::general_purpose::STANDARD.encode(buf));}}
 }
}
