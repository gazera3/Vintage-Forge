use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    io::{Cursor, Read},
    path::Path,
};
pub type Deps = BTreeMap<String, String>;
pub const MAX: u64 = 256 * 1024 * 1024;
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Mod {
    pub id: String,
    pub name: String,
    pub version: String,
    pub release: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared_for: Option<String>,
    pub side: String,
    pub size: u64,
    pub sha256: String,
    pub deps: Deps,
    pub code: bool,
    pub disabled: bool,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pack {
    pub name: String,
    pub description: String,
    pub game: String,
    pub version: String,
    pub difficulty: String,
    pub weight: String,
    pub world: String,
    pub history: String,
    pub cover: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cover_image: String,
    pub mods: Vec<Mod>,
    pub configs: BTreeMap<String, serde_json::Value>,
}
pub fn packs() -> Vec<Pack> {
    serde_json::from_str(include_str!("../packs.lock.json")).expect("packs.lock.json")
}
pub fn id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 90
        && s.bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"_-".contains(&x))
        && !reserved(s)
}
fn reserved(s: &str) -> bool {
    let name = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        name.as_str(),
        "NUL" | "PRN" | "AUX" | "CON" | "CONIN$" | "CONOUT$"
    ) || ((name.starts_with("COM") || name.starts_with("LPT"))
        && name.chars().count() == 4
        && name.ends_with([
            '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³',
        ]))
}
pub(crate) fn safe_entry(n: &str) -> bool {
    !n.is_empty()
        && n.len() < 1024
        && !n.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        && !n.chars().any(char::is_control)
        && n.trim_end_matches('/')
            .split('/')
            .all(|s| !s.is_empty() && !s.ends_with(['.', ' ']) && !reserved(s))
}
pub fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
pub fn inspect(b: &[u8]) -> Result<Mod> {
    ensure!(b.len() as u64 <= MAX, "ZIP maior que 256 MiB");
    let mut z = zip::ZipArchive::new(Cursor::new(b)).context("ZIP inválido")?;
    ensure!(
        (1..=30000).contains(&z.len()),
        "Quantidade de arquivos insegura"
    );
    let mut names = HashSet::new();
    let mut size = 0;
    let mut code = false;
    let mut info = None;
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        let n = e.name().replace('\\', "/").to_lowercase();
        ensure!(
            safe_entry(&n)
                && e.enclosed_name().is_some()
                && !e.is_symlink()
                && !e.encrypted()
                && names.insert(n.clone()),
            "Entrada insegura ou duplicada: {n}"
        );
        size += e.size().min(1024 * 1024 * 1024);
        ensure!(
            e.size() <= MAX
                && size <= 1024 * 1024 * 1024
                && e.size() <= e.compressed_size().saturating_mul(600) + 65536,
            "Possível bomba de descompressão"
        );
        let ext = n.rsplit('.').next().unwrap_or("");
        ensure!(
            !matches!(
                ext,
                "exe"
                    | "cmd"
                    | "bat"
                    | "scr"
                    | "com"
                    | "msi"
                    | "ps1"
                    | "vbs"
                    | "lnk"
                    | "hta"
                    | "reg"
                    | "pif"
                    | "url"
            ),
            "Arquivo proibido: {n}"
        );
        code |= matches!(ext, "dll" | "cs" | "so" | "dylib" | "wasm");
        if n == "modinfo.json" {
            ensure!(e.size() <= 512 * 1024, "modinfo muito grande");
            let mut s = String::new();
            e.by_ref().take(512 * 1024 + 1).read_to_string(&mut s)?;
            ensure!(
                s.len() as u64 == e.size() && s.matches(['[', '{']).count() <= 128,
                "Metadados excessivamente complexos ou truncados"
            );
            let data: serde_json::Value = json5::from_str(s.trim_start_matches('\u{feff}'))
                .context("modinfo.json inválido")?;
            info = Some(
                data.as_object()
                    .context("modinfo inválido")?
                    .iter()
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
                    .collect::<BTreeMap<_, _>>(),
            );
        } else {
            let expected = e.size();
            ensure!(
                std::io::copy(&mut e.take(expected + 1), &mut std::io::sink())? == expected,
                "ZIP truncado"
            );
        }
    }
    let j = info.context("Falta modinfo.json na raiz")?;
    let val = |k: &str| {
        j.get(k)
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let id = val("modid").to_ascii_lowercase();
    let version = val("version");
    ensure!(id_ok(&id) && !version.is_empty(), "ID ou versão inválida");
    let deps: Deps = match j.get("dependencies") {
        None | Some(serde_json::Value::Null) => Deps::new(),
        Some(d) => serde_json::from_value(d.clone())?,
    };
    let deps = deps
        .into_iter()
        .map(|(k, v)| (k.to_lowercase(), v))
        .collect();
    let side = match val("side").to_ascii_lowercase().as_str() {
        "client" => "client",
        "server" => "server",
        _ => "both",
    }
    .into();
    Ok(Mod {
        id,
        name: val("name"),
        version,
        side,
        size: b.len() as u64,
        code: code || val("type").eq_ignore_ascii_case("code"),
        sha256: digest(b),
        deps,
        ..Mod::default()
    })
}
pub fn meets(found: &str, min: &str) -> bool {
    if min.trim().is_empty() || min == "*" || min == found {
        return true;
    }
    let parse = |v: &str| {
        let v = v.trim().trim_start_matches('v');
        let pos = v.find(['-', '+']).unwrap_or(v.len());
        let mut t = v[..pos].to_owned();
        while t.matches('.').count() < 2 {
            t.push_str(".0");
        }
        t.push_str(&v[pos..]);
        semver::Version::parse(&t)
    };
    matches!((parse(found),parse(min)),(Ok(a),Ok(b)) if a.cmp_precedence(&b).is_ge())
}
pub fn core(k: &str) -> bool {
    matches!(k, "game" | "survival" | "creative" | "essentials")
}
impl Pack {
    pub fn enable_dependencies(&mut self) {
        loop {
            let needed: HashSet<_> = self
                .mods
                .iter()
                .filter(|m| !m.disabled)
                .flat_map(|m| m.deps.keys().cloned())
                .collect();
            let mut changed = false;
            for m in &mut self.mods {
                if m.disabled && needed.contains(&m.id) {
                    m.disabled = false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    pub fn missing_dependencies(&self) -> std::collections::BTreeSet<String> {
        let ids: HashSet<_> = self.mods.iter().map(|m| &m.id).collect();
        self.mods
            .iter()
            .filter(|m| !m.disabled)
            .flat_map(|m| m.deps.keys())
            .filter(|id| !core(id) && !ids.contains(*id))
            .cloned()
            .collect()
    }
    pub fn bytes(&self) -> u64 {
        self.mods
            .iter()
            .filter(|m| !m.disabled)
            .map(|m| m.size)
            .sum()
    }
    pub fn validate(&self, game: &str, complete: bool) -> Result<()> {
        ensure!(
            !game.is_empty() && game == self.game,
            "Pacote para {}. Jogo detectado: {game}",
            self.game
        );
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 160
                && self.cover < 8
                && self.cover_image.len() <= 1_000_000
                && self.mods.len() <= 400,
            "Manifesto inválido"
        );
        for k in self.configs.keys() {
            ensure!(
                k.ends_with(".json") && id_ok(&k[..k.len() - 5]),
                "Nome de configuração inválido"
            )
        }
        let mut seen = HashSet::new();
        for m in &self.mods {
            ensure!(
                id_ok(&m.id)
                    && m.id == m.id.to_ascii_lowercase()
                    && !core(&m.id)
                    && seen.insert(&m.id)
                    && m.size <= MAX
                    && m.sha256.len() == 64
                    && m.sha256.bytes().all(|x| x.is_ascii_hexdigit())
                    && !m.version.is_empty(),
                "Registro inválido ou duplicado: {}",
                m.id
            );
            if m.disabled {
                continue;
            }
            for (k, v) in &m.deps {
                ensure!(id_ok(k), "ID de dependência inválido");
                let found = if core(k) {
                    game
                } else if let Some(d) = self.mods.iter().find(|d| &d.id == k) {
                    ensure!(!d.disabled, "{} precisa de {k} ativo", m.id);
                    &d.version
                } else if complete {
                    bail!("{} precisa de {k}", m.id)
                } else {
                    continue;
                };
                ensure!(
                    meets(found, v),
                    "{} requer {k} {v} ou superior. Encontrado: {found}",
                    m.id
                );
            }
        }
        let on = |id: &str| self.mods.iter().any(|m| m.id == id && !m.disabled);
        for (a, b) in [
            ("xlib", "xlibfork"),
            ("xskills", "xskillsfork"),
            ("fromgoldencombs", "wildfarming"),
            ("fromgoldencombs", "wildfarmingrevival"),
            ("electricalprogressivebasics", "electricity"),
            ("electricalprogressivebasics", "electricityaddon"),
            ("electricalprogressivecore", "electricity"),
            ("hudclockpatch", "hudclock"),
        ] {
            ensure!(!(on(a) && on(b)), "Conflito conhecido: {a} e {b}");
        }
        Ok(())
    }
}
pub fn read_zip(path: &Path) -> Result<Vec<u8>> {
    ensure!(path.metadata()?.len() <= MAX, "ZIP muito grande");
    Ok(std::fs::read(path)?)
}
pub fn mb(n: u64) -> String {
    if n < 1048576 {
        format!("{} KiB", n.div_ceil(1024))
    } else {
        format!("{:.1} MiB", n as f64 / 1048576.)
    }
}

pub fn plain(s: &str) -> String {
    let mut tag = false;
    let mut text = String::new();
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' => {
                tag = false;
                text.push(' ')
            }
            _ if !tag => text.push(c),
            _ => (),
        }
    }
    html_escape::decode_html_entities(&text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
