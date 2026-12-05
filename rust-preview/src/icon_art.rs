// Original project icon: damaged cardboard carton, warning badge. No external assets.
fn polygon(x:f32,y:f32,p:&[(f32,f32)])->bool{
 let mut inside=false;let mut j=p.len()-1;
 for i in 0..p.len(){let(a,b)=p[i];let(c,d)=p[j];if (b>y)!=(d>y)&&x<(c-a)*(y-b)/(d-b)+a{inside=!inside;}j=i;}inside
}
fn line(x:f32,y:f32,a:(f32,f32),b:(f32,f32),width:f32)->bool{
 let dx=b.0-a.0;let dy=b.1-a.1;let t=(((x-a.0)*dx+(y-a.1)*dy)/(dx*dx+dy*dy)).clamp(0.,1.);
 (x-a.0-t*dx).powi(2)+(y-a.1-t*dy).powi(2)<=width*width
}
fn pixel(x:f32,y:f32)->[u8;4]{
 let mut c=[0,0,0,0];let navy=[37,54,72,255];
 if polygon(x,y,&[(5.,19.),(31.,5.),(59.,19.),(59.,48.),(31.,62.),(5.,48.)]){c=navy;}
 if polygon(x,y,&[(9.,20.),(31.,9.),(55.,20.),(31.,32.)]){c=[240,195,118,255];}
 if polygon(x,y,&[(9.,24.),(29.,35.),(29.,57.),(9.,46.)]){c=[199,141,65,255];}
 if polygon(x,y,&[(33.,35.),(55.,24.),(55.,46.),(33.,57.)]){c=[169,109,46,255];}
 if polygon(x,y,&[(20.,15.),(25.,12.),(45.,23.),(40.,26.)]){c=[255,228,167,255];}
 if line(x,y,(16.,29.),(21.,38.),1.4)||line(x,y,(21.,38.),(16.,40.),1.4)||line(x,y,(16.,40.),(23.,48.),1.4){c=navy;}
 let d=(x-50.).powi(2)+(y-49.).powi(2);
 if d<14.5*14.5{c=navy;}if d<12.*12.{c=[193,49,49,255];}
 if line(x,y,(50.,42.),(50.,50.),1.7)||(x-50.).powi(2)+(y-54.).powi(2)<1.8*1.8{c=[255,255,255,255];}
 c
}
pub fn rgba(size:u32)->Vec<u8>{let mut out=Vec::with_capacity((size*size*4) as usize);
 for y in 0..size{for x in 0..size{let mut total=[0u32;4];for sy in 0..4{for sx in 0..4{let p=pixel((x as f32+(sx as f32+0.5)/4.)*64./size as f32,(y as f32+(sy as f32+0.5)/4.)*64./size as f32);for k in 0..3{total[k]+=p[k] as u32*p[3] as u32;}total[3]+=p[3] as u32;}}let a=total[3];for k in 0..3{out.push(if a==0{0}else{(total[k]/a) as u8});}out.push((a/16) as u8);}}out}
#[cfg(test)]mod tests{#[test]fn original_icon(){let p=super::rgba(32);assert_eq!(p.len(),32*32*4);assert!(p.chunks_exact(4).any(|c|c[0]>150&&c[1]<80&&c[3]==255));assert_eq!(p[3],0);}}
