use rusqlite::{params, Connection};
use std::{path::Path, time::Duration};

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub id: String,
    pub user: String,
    pub sku: String,
    pub product: String,
    pub location: String,
    pub quantity: u32,
    pub shift: String,
    pub occurred: String,
}
impl Report {
    pub fn valid(&self) -> bool {
        !self.id.is_empty() && !self.user.trim().is_empty()
            && self.sku.len() == 8 && self.sku.bytes().all(|c| c.is_ascii_digit())
            && !self.product.trim().is_empty() && !self.location.trim().is_empty()
            && self.quantity > 0 && matches!(self.shift.as_str(), "Ca 1" | "Ca 2")
            && !self.occurred.trim().is_empty()
    }
}
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
      CREATE TABLE IF NOT EXISTS preview_reports (
      id TEXT PRIMARY KEY, user TEXT NOT NULL, sku TEXT NOT NULL,
      product TEXT NOT NULL, location TEXT NOT NULL, quantity INTEGER NOT NULL CHECK(quantity > 0),
      shift TEXT NOT NULL, occurred TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS preview_outbox (
      report_id TEXT PRIMARY KEY REFERENCES preview_reports(id), status TEXT NOT NULL DEFAULT 'LOCAL_ONLY');")?;
    Ok(conn)
}
pub fn save(conn: &mut Connection, r: &Report) -> Result<(), String> {
    if !r.valid() { return Err("Thông tin phiếu chưa hợp lệ.".into()); }
    let t = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e|e.to_string())?;
    let n = t.execute("INSERT INTO preview_reports VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO NOTHING",
        params![r.id,r.user,r.sku,r.product,r.location,r.quantity,r.shift,r.occurred]).map_err(|e|e.to_string())?;
    if n == 0 {
        let old = t.query_row("SELECT id,user,sku,product,location,quantity,shift,occurred FROM preview_reports WHERE id=?1",
            [&r.id], read_row).map_err(|e|e.to_string())?;
        if old != *r { return Err("Xung đột ID phiếu; dữ liệu cũ được giữ nguyên.".into()); }
    }
    t.execute("INSERT INTO preview_outbox(report_id) VALUES (?1) ON CONFLICT(report_id) DO NOTHING", [&r.id]).map_err(|e|e.to_string())?;
    t.commit().map_err(|e|e.to_string())
}
fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Report> {
    Ok(Report {id:row.get(0)?,user:row.get(1)?,sku:row.get(2)?,product:row.get(3)?,location:row.get(4)?,quantity:row.get(5)?,shift:row.get(6)?,occurred:row.get(7)?})
}
pub fn recent(conn: &Connection) -> rusqlite::Result<Vec<Report>> {
    let mut stmt = conn.prepare("SELECT id,user,sku,product,location,quantity,shift,occurred FROM preview_reports ORDER BY rowid DESC LIMIT 500")?;
    let rows = stmt.query_map([], read_row)?;
    rows.collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn report(id: &str, user: &str) -> Report {
        Report{id:id.into(),user:user.into(),sku:"10000001".into(),product:"TEST".into(),location:"A01".into(),quantity:1,shift:"Ca 1".into(),occurred:"2026-12-04 08:00".into()}
    }
    #[test] fn retry_and_conflict() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("test.db");
        let mut c=open(&path).unwrap();let r=report("id","u1");
        save(&mut c,&r).unwrap();save(&mut c,&r).unwrap();
        assert!(save(&mut c,&report("id","u2")).is_err());
        assert_eq!(recent(&c).unwrap(),vec![r]);
        assert_eq!(c.query_row("SELECT COUNT(*) FROM preview_outbox",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
    #[test] fn ten_parallel_writers() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("test.db");
        let c=open(&path).unwrap();drop(c);
        let mut workers=Vec::new();
        for i in 0..10 {
            let p=path.clone();workers.push(std::thread::spawn(move || {
                let mut c=open(&p).unwrap();
                let r=report(&format!("id{i}"),&format!("u{i}"));save(&mut c,&r).unwrap();
            }));
        }
        for w in workers {w.join().unwrap();}
        let c=open(&path).unwrap();assert_eq!(recent(&c).unwrap().len(),10);
    }
    #[test] fn invalid_quantity_rejected() {
        let mut r=report("id","u");r.quantity=0;assert!(!r.valid());
    }
}
