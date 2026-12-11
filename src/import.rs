use crate::{
    disk::safe,
    model::*,
    net::{Progress, Row},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 4 * 1024 * 1024 * 1024;
const JSON_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Default)]
pub struct Preview {
    pub packs: Vec<Pack>,
    pub warnings: Vec<String>,
}
struct Reader<'a> {
    cache: &'a Path,
    progress: &'a Progress,
    total: u64,
    count: usize,
    mods: Vec<Mod>,
    manifests: Vec<Pack>,
    warnings: Vec<String>,
}
fn extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}
fn manifest_name(path: &Path) -> bool {
    path.file_name().is_some_and(|n| {
        [
            "pack.json",
            "manifest.json",
            "modpack.json",
            "packs.lock.json",
        ]
        .iter()
        .any(|s| n.eq_ignore_ascii_case(s))
    })
}
impl Reader<'_> {
    fn check(&mut self, size: u64) -> Result<()> {
        ensure!(self.progress.state() != 2, "Importação cancelada");
        ensure!(size <= MAX, "Arquivo interno maior que 256 MiB");
        self.total += size;
        self.count += 1;
        ensure!(
            self.total <= LIMIT && self.count <= 401,
            "O pacote ultrapassa 400 mods ou 4 GiB"
        );
        Ok(())
    }
    fn manifest(&mut self, data: &[u8]) -> Result<()> {
        ensure!(
            self.manifests.is_empty(),
            "Escolha um manifesto de cada vez."
        );
        ensure!(data.len() as u64 <= JSON_LIMIT, "Manifesto maior que 8 MiB");
        let json = data.strip_prefix(&[239, 187, 191]).unwrap_or(data);
        let v: serde_json::Value = serde_json::from_slice(json).context("JSON inválido")?;
        self.manifests = if v.is_array() {
            serde_json::from_value(v)?
        } else {
            vec![serde_json::from_value(v)?]
        };
        ensure!(
            !self.manifests.is_empty() && self.manifests.len() <= 100,
            "Coleção de manifestos inválida"
        );
        for p in &self.manifests {
            ensure!(
                !p.game.is_empty() && !p.name.is_empty(),
                "Use um manifesto do Vintage Forge ou selecione os ZIPs de mods."
            );
            p.validate(&p.game, false)?;
        }
        Ok(())
    }
    fn add(&mut self, b: &[u8], name: &str) -> Result<()> {
        let m = match inspect(b) {
            Ok(m) => m,
            Err(e) => {
                self.warnings.push(format!("{name} · {e:#}"));
                return Ok(());
            }
        };
        if self.mods.iter().any(|prev| prev.sha256 == m.sha256) {
            return Ok(());
        }
        ensure!(self.mods.len() < 400, "Limite de 400 mods");
        let dest = self.cache.join(format!("{}.zip", m.sha256));
        safe(&dest)?;
        if !dest.is_file() || digest(&read_zip(&dest)?) != m.sha256 {
            ensure!(
                fs2::available_space(self.cache)? > m.size + 16777216,
                "Sem espaço para importar {name}"
            );
            fs::write(dest, b)?;
        }
        self.mods.push(m);
        Ok(())
    }
    fn file(&mut self, path: &Path) -> Result<()> {
        safe(path)?;
        let size = path.metadata()?.len();
        ensure!(size <= LIMIT, "Arquivo maior que 4 GiB");
        if extension(path, "json") {
            ensure!(size <= JSON_LIMIT, "Manifesto maior que 8 MiB");
            self.check(size)?;
            return self.manifest(&fs::read(path)?);
        }
        ensure!(
            extension(path, "zip"),
            "Escolha arquivos .zip, .json ou uma pasta de mods."
        );
        let mut z = zip::ZipArchive::new(fs::File::open(path)?)?;
        ensure!(z.len() <= 30000, "ZIP com entradas demais");
        if z.file_names()
            .any(|n| n.eq_ignore_ascii_case("modinfo.json"))
        {
            self.check(size)?;
            return self.add(
                &read_zip(path)?,
                &path.file_name().unwrap_or_default().to_string_lossy(),
            );
        }
        let before = self.count;
        for i in 0..z.len() {
            let mut e = z.by_index(i)?;
            let n = e.name().replace('\\', "/");
            ensure!(
                safe_entry(&n) && e.enclosed_name().is_some() && !e.is_symlink() && !e.encrypted(),
                "Entrada insegura: {n}"
            );
            let file = Path::new(&n);
            if e.is_dir()
                || n.starts_with("__MACOSX/")
                || (!extension(file, "zip") && !manifest_name(file))
            {
                continue;
            }
            let len = e.size();
            self.check(len)?;
            ensure!(
                extension(file, "zip") || len <= JSON_LIMIT,
                "Manifesto muito grande"
            );
            ensure!(
                len <= e
                    .compressed_size()
                    .saturating_mul(600)
                    .saturating_add(65536),
                "Compressão insegura"
            );
            let mut data = Vec::new();
            e.by_ref().take(len + 1).read_to_end(&mut data)?;
            ensure!(data.len() as u64 == len, "Entrada truncada");
            if extension(file, "zip") {
                self.add(&data, &n)?
            } else {
                self.manifest(&data)?
            }
        }
        ensure!(
            before != self.count,
            "Esse ZIP precisa conter mods compactados ou um pack.json do Vintage Forge."
        );
        Ok(())
    }
}
pub fn scan(paths: Vec<PathBuf>, game: &str, cache: &Path, progress: &Progress) -> Result<Preview> {
    ensure!(
        !paths.is_empty() && paths.len() <= 401,
        "Selecione até 400 ZIPs e um manifesto."
    );
    ensure!(
        !game.is_empty(),
        "Defina a versão do jogo em Configurações."
    );
    let mut name = if paths.len() == 1 {
        paths[0]
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string()
    } else {
        "Meu modpack".into()
    };
    let mut files = Vec::new();
    for path in paths {
        safe(&path)?;
        if !path.is_dir() {
            files.push(path);
            continue;
        }
        if name.eq_ignore_ascii_case("Mods") {
            name = "Meus mods do Vintage Story".into();
        }
        let folder = if path.join("Mods").is_dir() {
            path.join("Mods")
        } else {
            path.clone()
        };
        safe(&folder)?;
        for entry in fs::read_dir(&folder)? {
            let file = entry?;
            if file.file_type()?.is_file()
                && (extension(&file.path(), "zip") || manifest_name(&file.path()))
            {
                files.push(file.path())
            }
            ensure!(files.len() <= 401, "Selecione até 400 mods");
        }
        if folder != path && path.join("pack.json").is_file() {
            files.push(path.join("pack.json"));
        }
    }
    ensure!(
        !files.is_empty(),
        "Nenhum mod encontrado. Escolha a pasta que contém os ZIPs ou uma subpasta Mods."
    );
    let mut r = Reader {
        cache,
        progress,
        total: 0,
        count: 0,
        mods: vec![],
        manifests: vec![],
        warnings: vec![],
    };
    files.sort();
    for (i, path) in files.iter().enumerate() {
        ensure!(progress.state() != 2, "Importação cancelada");
        let label = path.file_name().unwrap_or_default().to_string_lossy();
        progress.rows.lock().unwrap().push(Row {
            name: label.to_string(),
            status: "Lendo".into(),
            total: 1,
            ..Default::default()
        });
        r.file(path).with_context(|| label.to_string())?;
        progress.update(i, |row| {
            row.done = 1;
            row.status = "Lido".into()
        });
    }
    ensure!(progress.state() != 2, "Importação cancelada");
    if r.manifests.is_empty() {
        ensure!(
            !r.mods.is_empty(),
            "Nenhum mod válido. {}",
            r.warnings.first().map(String::as_str).unwrap_or("")
        );
        if r.mods.len() == 1 && files.len() == 1 && !r.mods[0].name.is_empty() {
            name = r.mods[0].name.clone();
        }
        let built_in = packs();
        for m in &mut r.mods {
            if let Some(known) = built_in
                .iter()
                .flat_map(|p| &p.mods)
                .find(|x| x.sha256 == m.sha256)
            {
                m.release = known.release;
            }
        }
        r.mods.sort_by(|a, b| a.id.cmp(&b.id));
        r.manifests.push(Pack {
            name,
            game: game.into(),
            version: "1.0.0".into(),
            mods: r.mods,
            ..Default::default()
        });
    } else {
        for m in &r.mods {
            ensure!(
                r.manifests
                    .iter()
                    .flat_map(|p| &p.mods)
                    .any(|x| x.id == m.id && x.sha256 == m.sha256),
                "{} não corresponde ao manifesto. Selecione só os ZIPs para criar outra coleção.",
                m.id
            );
        }
    }
    Ok(Preview {
        packs: r.manifests,
        warnings: r.warnings,
    })
}

pub fn suggested(p: &Pack) -> Vec<bool> {
    let mut selected = vec![false; p.mods.len()];
    let mut best = std::collections::HashMap::<&str, usize>::new();
    for (i, m) in p.mods.iter().enumerate() {
        let prev = best.entry(&m.id).or_insert(i);
        if meets(&m.version, &p.mods[*prev].version) {
            selected[*prev] = false;
            *prev = i;
        }
        selected[*prev] = true;
    }
    selected
}
pub fn combine(pack: &Pack, selected: &[bool], active: Option<&Pack>, game: &str) -> Result<Pack> {
    ensure!(
        pack.game == game,
        "Pacote para {}. Jogo instalado: {game}.",
        pack.game
    );
    let mut out = active.unwrap_or(pack).clone();
    if active.is_none() {
        out.mods.clear()
    }
    ensure!(selected.len() == pack.mods.len(), "Seleção incompleta");
    let mut ids = std::collections::HashSet::new();
    for (m, _) in pack.mods.iter().zip(selected).filter(|(_, on)| **on) {
        ensure!(ids.insert(&m.id), "Escolha apenas uma versão de {}", m.id);
        out.mods.retain(|x| x.id != m.id);
        out.mods.push(m.clone());
    }
    ensure!(
        pack.mods.is_empty() || selected.iter().any(|s| *s),
        "Selecione pelo menos um mod."
    );
    out.validate(game, false)?;
    Ok(out)
}
