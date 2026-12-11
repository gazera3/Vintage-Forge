use crate::model::Pack;
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::{fs, path::Path};

pub const FILE: &str = "VintageForge.sqlite3";

fn open(root: &Path) -> Result<Connection> {
    let db = Connection::open(root.join(FILE))?;
    db.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(db)
}
pub fn init(root: &Path) -> Result<()> {
    let mut db = open(root)?;
    let tx = db.transaction()?;
    let version: i32 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    anyhow::ensure!(
        version <= 1,
        "Banco criado por uma versão mais recente do Vintage Forge"
    );
    if version == 0 {
        tx.execute_batch(include_str!("schema.sql"))?;
        if let Ok(log) = fs::read_to_string(root.join("forge.log")) {
            for line in log.lines() {
                let (at, msg) = line.split_once("  ").unwrap_or(("", line));
                tx.execute(
                    "INSERT INTO history(created_us,message) VALUES(?1,?2)",
                    params![at.parse::<i64>().ok(), msg],
                )?;
            }
        }
    }
    tx.commit()?;
    if version == 0
        && let Ok(bytes) = fs::read(root.join("cache/mods.json"))
        && let Ok(doc) = serde_json::from_slice::<Value>(&bytes)
        && let Some(items) = doc["mods"].as_array()
    {
        catalog(root, items)?;
    }
    Ok(())
}
pub fn sync(root: &Path, list: &[(String, Pack)]) -> Result<()> {
    let mut db = open(root)?;
    let tx = db.transaction()?;
    tx.execute("DELETE FROM profiles", [])?;
    for (key, p) in list {
        tx.execute(
            "INSERT INTO profiles(id,name,game,version) VALUES(?,?,?,?)",
            params![key, p.name, p.game, p.version],
        )?;
        for m in &p.mods {
            tx.execute("INSERT INTO profile_mods(profile_id,mod_id,name,version,enabled,sha256) VALUES(?,?,?,?,?,?)",params![key,m.id,m.name,m.version,!m.disabled,m.sha256])?;
            for (id, min) in &m.deps {
                tx.execute("INSERT INTO dependencies(profile_id,mod_id,required_id,minimum_version) VALUES(?,?,?,?)",params![key,m.id,id,min])?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}
pub fn catalog(root: &Path, items: &[Value]) -> Result<()> {
    let mut db = open(root)?;
    let tx = db.transaction()?;
    tx.execute("DELETE FROM catalog", [])?;
    {
        let mut put =
            tx.prepare("INSERT OR REPLACE INTO catalog(id,name,author,metadata) VALUES(?,?,?,?)")?;
        for m in items {
            if let Some(id) = m["modid"].as_i64() {
                put.execute(params![
                    id,
                    m["name"].as_str(),
                    m["author"].as_str(),
                    m.to_string()
                ])?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}
pub fn offline(root: &Path) -> Result<Vec<Value>> {
    let db = open(root)?;
    let mut st = db.prepare("SELECT metadata FROM catalog")?;
    let mut out = vec![];
    for row in st.query_map([], |r| r.get::<_, String>(0))? {
        out.push(serde_json::from_str(&row?)?)
    }
    Ok(out)
}
pub fn record(root: &Path, msg: &str, error: bool) -> Result<()> {
    open(root)?.execute(
        "INSERT INTO history(created_us,message,error) VALUES(?,?,?)",
        params![crate::disk::stamp().parse::<i64>()?, msg, error],
    )?;
    Ok(())
}
pub fn history(root: &Path) -> Result<Vec<String>> {
    let db = open(root)?;
    let mut st=db.prepare("SELECT coalesce(datetime(created_us/1000000,'unixepoch','localtime'),'') || '  ' || message FROM history ORDER BY id DESC LIMIT 80")?;
    Ok(st
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
