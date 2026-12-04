use calamine::{open_workbook_auto,Reader,Data};
use serde_json::{json,Value};
use std::{collections::{BTreeMap,BTreeSet},path::Path};
use unicode_normalization::{UnicodeNormalization,char::is_combining_mark};
use sha2::{Digest,Sha256};
type R<T>=Result<T,String>;
fn clean(x:&str)->String{x.split_whitespace().collect::<Vec<_>>().join(" ")}
fn header(s:&str)->String{clean(s).nfd().filter(|c|!is_combining_mark(*c)).collect::<String>().to_uppercase()}
fn val(row:&[Data],i:usize)->String{row.get(i).map(|c|clean(&c.to_string())).unwrap_or_default()}
fn safe(x:&str)->bool{!x.is_empty()&&!x.starts_with(['=','+','-','@'])}
#[derive(Clone,Debug)]
pub struct Preview{pub hash:String,pub file:String,pub total:usize,pub invalid:usize,pub duplicates:usize,pub source_conflicts:Vec<String>,pub new:Vec<Value>,pub conflicts:Vec<(Value,Value)>,pub unchanged:usize}
pub fn analyze(path:&Path,current:&BTreeMap<String,Value>)->R<Preview>{
 let size=path.metadata().map_err(|e|e.to_string())?.len();if size>50*1024*1024{return Err("File vượt 50 MB".into())}
 let hash=format!("{:x}",Sha256::digest(std::fs::read(path).map_err(|e|e.to_string())?));
 let file=path.file_name().and_then(|x|x.to_str()).ok_or("Tên file không hợp lệ")?.to_owned();
 let mut book=open_workbook_auto(path).map_err(|e|e.to_string())?;
 for name in book.sheet_names(){
  let range=book.worksheet_range(&name).map_err(|e|e.to_string())?;
  if range.height()>1_000_000||range.width()>2048{return Err("Vùng dữ liệu Excel quá lớn".into())}
  let cols=range.rows().take(30).enumerate().find_map(|(i,row)|{
   let mut a=None;let mut b=None;let mut c=None;
   for (j,x) in row.iter().enumerate(){match header(&x.to_string()).as_str(){"SKU"=>a=Some(j),"TEN SAN PHAM"=>b=Some(j),"BASE UNITS"=>c=Some(j),_=>{}}}
   Some((i,a?,b?,c?))
  });
  if let Some((i,a,b,c))=cols{
   let mut p=Preview{hash,file,total:0,invalid:0,duplicates:0,source_conflicts:vec![],new:vec![],conflicts:vec![],unchanged:0};
   let mut found=BTreeMap::<String,Value>::new();let mut bad=BTreeSet::new();
   for row in range.rows().skip(i+1){
    let sku=val(row,a);let product=val(row,b);let unit=val(row,c).to_uppercase();
    if sku.is_empty()&&product.is_empty()&&unit.is_empty(){continue;}
    p.total+=1;
    if sku.len()!=8||!sku.bytes().all(|b|b.is_ascii_digit())||!safe(&product)||!safe(&unit){p.invalid+=1;continue;}
    let v=json!({"sku":sku,"product_name":product,"base_unit":unit});
    if let Some(old)=found.get(&sku){if old==&v{p.duplicates+=1;}else{bad.insert(sku);}}else{found.insert(sku,v);}
   }
   for id in bad{found.remove(&id);p.source_conflicts.push(id);p.invalid+=1;}
   for (sku,v) in found{match current.get(&sku){
    None=>p.new.push(v),
    Some(old) if clean(old["product_name"].as_str().unwrap_or(""))==v["product_name"].as_str().unwrap_or("")&&clean(old["base_unit"].as_str().unwrap_or("")).to_uppercase()==v["base_unit"].as_str().unwrap_or("")=>p.unchanged+=1,
    Some(old)=>p.conflicts.push((old.clone(),v)),
   }}
   return Ok(p)
  }
 }
 Err("Không tìm thấy đủ cột SKU, Tên sản phẩm, Base Units trong 30 dòng đầu".into())
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn analyzes_conflicts_without_mutation(){let d=tempfile::tempdir().unwrap();let path=d.path().join("sku.xlsx");let mut w=rust_xlsxwriter::Workbook::new();let s=w.add_worksheet();for (i,row) in [["SKU","Tên sản phẩm","Base Units"],["10000001","A","EA"],["10000001","A","EA"],["10000002","B","EA"],["10000002","C","EA"],["10000003","New","EA"],["10000004","D","EA"]].iter().enumerate(){for (j,x) in row.iter().enumerate(){s.write_string(i as u32,j as u16,*x).unwrap();}}w.save(&path).unwrap();let mut current=BTreeMap::new();current.insert("10000003".into(),json!({"sku":"10000003","product_name":"Old","base_unit":"EA"}));let p=analyze(&path,&current).unwrap();assert_eq!(p.duplicates,1);assert_eq!(p.source_conflicts,vec!["10000002"]);assert_eq!(p.new.len(),2);assert_eq!(p.conflicts.len(),1);assert_eq!(current.len(),1);}
}
