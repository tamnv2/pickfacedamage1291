#[path="src/icon_art.rs"] mod icon_art;
fn main(){println!("cargo:rerun-if-changed=src/icon_art.rs");
 #[cfg(windows)]{
 let n=64u32;let rgba=icon_art::rgba(n);let stride=((n+31)/32)*4;let bitmap_size=n*n*4+stride*n;let mut ico=Vec::new();
 let u16le=|v:u16|v.to_le_bytes();let u32le=|v:u32|v.to_le_bytes();
 for v in [0u16,1,1]{ico.extend(u16le(v));}ico.extend([n as u8,n as u8,0,0]);ico.extend(u16le(1));ico.extend(u16le(32));ico.extend(u32le(40+bitmap_size));ico.extend(u32le(22));
 for v in [40,n,n*2]{ico.extend(u32le(v));}ico.extend(u16le(1));ico.extend(u16le(32));for v in [0,bitmap_size,0,0,0,0]{ico.extend(u32le(v));}
 for y in (0..n).rev(){for x in 0..n{let i=((y*n+x)*4)as usize;ico.extend([rgba[i+2],rgba[i+1],rgba[i],rgba[i+3]]);}}
 for y in (0..n).rev(){let mut row=vec![0u8;stride as usize];for x in 0..n{if rgba[((y*n+x)*4+3)as usize]==0{row[(x/8)as usize]|=0x80>>(x%8);}}ico.extend(row);}
 let p=std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("pickface-damage.ico");std::fs::write(&p,ico).expect("write application icon");
 winres::WindowsResource::new().set_icon(p.to_str().unwrap()).compile().expect("embed Windows icon");
 }}
