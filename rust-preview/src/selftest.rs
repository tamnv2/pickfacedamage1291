use serde_json::json;
use std::path::Path;
type R<T>=Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
fn ensure(v:bool,msg:&str)->R<()>{if v{Ok(())}else{Err(msg.into())}}
pub fn run(dir:&Path)->R<()>{
 // Only an explicitly supplied fresh directory. No production cache, DPAPI, credentials, network or Drive.
 std::fs::create_dir(dir).map_err(err)?;
 let qpath=dir.join("queue.db");let cachepath=dir.join("cache.db");
 let id="1".repeat(32);let id2="2".repeat(32);
 let report=|id:&str|json!({"report":{"report_id":id,"sku":"10000001","occurred_date":"2026-01-01","hour":8,"minute":0,"shift":"Ca 1","location":"LTA 01.02","quantity":1,"version":1,"created_at":"2026-01-01T01:00:00Z"},"images":[]});
 let p=report(&id);let p2=report(&id2);let q=crate::queue::Queue::at(qpath.clone())?;q.save("synthetic-a",&p)?;q.save("synthetic-b",&p2)?;drop(q);
 let q=crate::queue::Queue::at(qpath)?;ensure(q.payload("synthetic-a",&id)?==p,"outbox restart")?;ensure(q.payload("synthetic-a",&id2).is_err(),"account isolation")?;
 let receipt=json!({"report_id":id,"change_seq":1,"images":[]});ensure(crate::queue::validate_receipt(&p,&receipt)?=="SYNCED","receipt")?;q.mark("synthetic-a",&id,"SYNCED","",&receipt)?;
 ensure(q.pending_ids("synthetic-b")?.len()==1,"concurrent account outbox")?;
 let mut c=crate::cache::Cache::at(cachepath.clone())?;
 let row=json!({"change_seq":1,"report":{"report_id":id,"sku":"10000001"},"images":[]});
 c.apply("synthetic-a",false,0,1,false,&[row])?;drop(c);let mut c=crate::cache::Cache::at(cachepath)?;
 ensure(c.snapshot("synthetic-a",true)?.reports.len()==1,"cache restart")?;ensure(c.snapshot("synthetic-b",true)?.reports.is_empty(),"cache isolation")?;
 c.apply("synthetic-a",false,1,2,false,&[json!({"change_seq":2,"deleted":true,"report":{"report_id":id}})])?;ensure(c.snapshot("synthetic-a",true)?.reports.is_empty(),"tombstone")?;
 let row=json!({"created_at":"2026-01-01T01:00:00Z","occurred_date":"2026-01-01","hour":8,"minute":0,"shift":"Ca 1","sku":"10000001","product_name":"Synthetic","location":"LTA 01.02","quantity":1,"base_unit":"EA","_images":[]});
 crate::export::word(&dir.join("synthetic.docx"),&[row.clone()])?;crate::export::excel(&dir.join("synthetic.xlsx"),&[row],"2026-01-01","2026-01-01","Ca 1",|_|Err("unexpected image".into()))?;
 std::fs::write(dir.join("result.json"),serde_json::to_vec_pretty(&json!({"ok":true,"version":env!("CARGO_PKG_VERSION"),"checks":["durable outbox","account isolation","receipt","cache restart","tombstone","Word export","Excel export"],"live_writes":false})).map_err(err)?).map_err(err)
}
