use crate::model::*;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
pub fn stamp() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros()
        .to_string()
}
pub fn home() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").expect("HOME")).join(".local/share"))
        .join("VintageForge")
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub exe: PathBuf,
    pub data: PathBuf,
    pub game: String,
    pub active: String,
    pub limit: usize,
    pub cache_mb: u64,
    pub exit: bool,
    pub recent: Vec<String>,
}
impl Default for Settings {
    fn default() -> Self {
        let base = env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config")
            });
        let mut paths = vec![base.join("Vintagestory")];
        for key in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(s) = env::var_os(key) {
                paths.push(PathBuf::from(s).join("Vintagestory"));
            }
        }
        #[cfg(windows)]
        {
            use winreg::{RegKey, enums::*};
            for h in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
                if let Ok(root) = RegKey::predef(h)
                    .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall")
                {
                    for key in root.enum_keys().flatten() {
                        if let Ok(k) = root.open_subkey(key)
                            && k.get_value::<String, _>("DisplayName")
                                .unwrap_or_default()
                                .to_lowercase()
                                .starts_with("vintage story")
                            && let Ok(s) = k.get_value::<String, _>("InstallLocation")
                        {
                            paths.insert(0, s.into())
                        }
                    }
                }
            }
        }
        let exe = paths
            .into_iter()
            .flat_map(|p| ["Vintagestory.exe", "Vintagestory"].map(|s| p.join(s)))
            .find(|p| p.is_file())
            .unwrap_or_default();
        Self {
            game: version(&exe),
            exe,
            data: base.join("VintagestoryData"),
            active: String::new(),
            limit: 3,
            cache_mb: 1024,
            exit: false,
            recent: vec![],
        }
    }
}
fn hidden(s: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(s);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c
}
pub fn version(p: &Path) -> String {
    if !p.is_file() {
        return String::new();
    }
    #[cfg(windows)]
    if let Ok(o) = hidden("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-Item -LiteralPath $env:VF_EXE).VersionInfo.ProductVersion",
        ])
        .env("VF_EXE", p)
        .output()
        && o.status.success()
    {
        return String::from_utf8_lossy(&o.stdout)
            .trim()
            .split('+')
            .next()
            .unwrap_or("")
            .to_string();
    }
    String::new()
}
pub fn idle() -> Result<()> {
    #[cfg(windows)]
    let o = hidden("tasklist.exe")
        .args(["/FO", "CSV", "/NH"])
        .output()?;
    #[cfg(not(windows))]
    let o = hidden("ps").args(["-A", "-o", "comm="]).output()?;
    ensure!(o.status.success(), "Não foi possível checar os processos");
    ensure!(
        !String::from_utf8_lossy(&o.stdout).lines().any(|l| l
            .trim_start_matches('"')
            .to_lowercase()
            .starts_with("vintagestory")),
        "Feche o Vintage Story e o servidor antes de continuar"
    );
    Ok(())
}
pub fn launch(s: &Settings, dir: &Path) -> Result<()> {
    idle()?;
    ensure!(
        s.exe.is_file()
            && s.exe
                .file_stem()
                .is_some_and(|n| n.eq_ignore_ascii_case("vintagestory")),
        "Selecione o executável do Vintage Story"
    );
    let actual = version(&s.exe);
    ensure!(
        actual.is_empty() || actual == s.game,
        "Versão mudou para {actual}. Atualize as configurações."
    );
    ensure!(dir.is_dir(), "Pasta de dados não encontrada");
    Command::new(&s.exe)
        .current_dir(s.exe.parent().context("Pasta do jogo")?)
        .arg("--dataPath")
        .arg(dir)
        .spawn()
        .context("Falha ao abrir o jogo")?;
    Ok(())
}
pub fn save<T: Serialize>(p: &Path, v: &T) -> Result<()> {
    let t = p.with_extension(format!("{}.tmp", stamp()));
    let mut f = fs::File::create_new(&t)?;
    f.write_all(&serde_json::to_vec_pretty(v)?)?;
    f.sync_all()?;
    drop(f);
    fs::rename(t, p)?;
    Ok(())
}
pub fn load<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T> {
    ensure!(p.metadata()?.len() <= 8 * 1024 * 1024, "JSON muito grande");
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
pub fn dir(root: &Path, id: &str) -> Result<PathBuf> {
    ensure!(
        !id.is_empty() && id.len() <= 32 && id.bytes().all(|c| c.is_ascii_digit()),
        "Perfil inválido"
    );
    let profiles = root.join("profiles");
    safe(&profiles)?;
    let p = profiles.join(id);
    safe(&p)?;
    Ok(p)
}
pub(crate) fn safe(p: &Path) -> Result<()> {
    if let Ok(m) = p.symlink_metadata() {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                m.file_attributes() & 0x400 == 0,
                "Junção não permitida: {}",
                p.display()
            );
        }
        ensure!(!m.is_symlink(), "Link não permitido");
    }
    Ok(())
}
pub fn folders(p: &Path) -> Vec<String> {
    let mut v: Vec<_> = fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    v.sort_by(|a, b| b.cmp(a));
    v
}
pub fn profiles(root: &Path) -> Vec<(String, Pack)> {
    folders(&root.join("profiles"))
        .into_iter()
        .filter_map(|id| {
            let d = dir(root, &id).ok()?;
            if d.join("arquivado").exists() {
                return None;
            }
            let p = load(&d.join("pack.json")).ok()?;
            Some((id, p))
        })
        .collect()
}
pub fn originals(data: &Path) -> Vec<String> {
    let mut v: Vec<_> = fs::read_dir(data.join("Mods"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}
fn copy(src: &Path, dst: &Path) -> Result<()> {
    safe(src)?;
    if src.is_dir() {
        fs::create_dir_all(dst)?;
        for f in fs::read_dir(src)? {
            let f = f?;
            copy(&f.path(), &dst.join(f.file_name()))?;
        }
    } else if src.is_file() {
        fs::copy(src, dst)?;
    } else {
        bail!("Arquivo não encontrado: {}", src.display())
    }
    Ok(())
}
pub const PARTS: [&str; 4] = ["Mods", "ModConfig", "pack.json", "Desativados"];
pub fn snapshot(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for k in PARTS {
        if src.join(k).try_exists()? {
            copy(&src.join(k), &dst.join(k))?;
        }
    }
    Ok(())
}
pub fn backup(d: &Path) -> Result<String> {
    safe(&d.join("backups"))?;
    let id = stamp();
    let temp = d.join(format!("copia-{id}"));
    snapshot(d, &temp)?;
    fs::create_dir_all(d.join("backups"))?;
    fs::rename(temp, d.join("backups").join(&id))?;
    Ok(id)
}
// Only swap owned components. The journal survives an interrupted install or restore.
pub fn recover(d: &Path) -> Result<()> {
    let marker = d.join("transacao.json");
    if !marker.try_exists()? {
        return Ok(());
    }
    let id: String = load(&marker)?;
    ensure!(id_ok(&id), "Registro inválido");
    let old = d.join("backups").join(&id);
    safe(&old)?;
    let stage = d.join(format!("novo-{id}"));
    let discarded = d.join(format!("interrompido-{id}"));
    fs::create_dir_all(&discarded)?;
    for k in PARTS {
        let dest = d.join(k);
        let prev = old.join(k);
        if prev.try_exists()?
            || (!stage.join(k).try_exists()?
                && stage.try_exists()?
                && !old.join(format!("tinha-{k}")).exists())
        {
            if dest.try_exists()? {
                fs::rename(&dest, discarded.join(k))?;
            }
            if prev.try_exists()? {
                fs::rename(prev, dest)?;
            }
        }
    }
    fs::remove_file(marker)?;
    Ok(())
}
pub fn transaction(d: &Path, stage: &Path, after: impl FnOnce() -> Result<()>) -> Result<()> {
    ensure!(
        !d.join("transacao.json").try_exists()?,
        "Restauração pendente"
    );
    let id = stamp();
    let old = d.join("backups").join(&id);
    safe(&d.join("backups"))?;
    fs::create_dir_all(&old)?;
    let new = d.join(format!("novo-{id}"));
    fs::rename(stage, &new)?;
    for k in PARTS {
        safe(&d.join(k))?;
        if d.join(k).try_exists()? {
            fs::write(old.join(format!("tinha-{k}")), [])?;
        }
    }
    let marker = d.join("transacao.json");
    save(&marker, &id)?;
    let res = (|| {
        for k in PARTS {
            if d.join(k).try_exists()? {
                fs::rename(d.join(k), old.join(k))?;
            }
            if new.join(k).try_exists()? {
                fs::rename(new.join(k), d.join(k))?;
            }
        }
        after()
    })();
    if let Err(e) = res {
        recover(d).context("Falha ao recuperar. Backup preservado")?;
        return Err(e);
    }
    fs::remove_file(marker)?;
    let _ = fs::remove_dir(new);
    Ok(())
}
pub fn stage(d: &Path) -> Result<PathBuf> {
    fs::create_dir_all(d)?;
    let st = d.join(format!("preparo-{}", stamp()));
    fs::create_dir(&st)?;
    Ok(st)
}
pub fn stage_mods(d: &Path, st: &Path, p: &Pack, paths: &[PathBuf]) -> Result<()> {
    ensure!(paths.len() == p.mods.len(), "Fila incompleta");
    if d.join("ModConfig").try_exists()? {
        copy(&d.join("ModConfig"), &st.join("ModConfig"))?;
    }
    for k in ["ModConfig", "Mods", "Desativados"] {
        fs::create_dir_all(st.join(k))?;
    }
    for (name, val) in &p.configs {
        let dest = st.join("ModConfig").join(name);
        if !dest.try_exists()? {
            save(&dest, val)?;
        }
    }
    for (m, path) in p.mods.iter().zip(paths) {
        let dst = st
            .join(if m.disabled { "Desativados" } else { "Mods" })
            .join(format!("{}.zip", m.id));
        fs::copy(path, &dst)?;
        ensure!(
            digest(&read_zip(&dst)?) == m.sha256,
            "Falha de integridade: {}",
            m.id
        );
    }
    save(&st.join("pack.json"), p)
}
pub fn check_files(d: &Path, p: &Pack) -> Result<()> {
    for m in &p.mods {
        let path = installed(d, m);
        ensure!(
            digest(&read_zip(&path).with_context(|| format!("Arquivo ausente: {}", m.id))?)
                == m.sha256,
            "Mod alterado: {}",
            m.id
        );
    }
    for k in ["Mods", "Desativados"] {
        let here = d.join(k);
        safe(&here)?;
        if here.is_dir() {
            for e in fs::read_dir(here)? {
                let e = e?;
                ensure!(
                    p.mods.iter().any(|m| installed(d, m) == e.path()),
                    "Arquivo fora do manifesto: {}. Faça backup e revise o perfil.",
                    e.path().display()
                )
            }
        }
    }
    Ok(())
}
pub fn installed(d: &Path, m: &Mod) -> PathBuf {
    d.join(if m.disabled { "Desativados" } else { "Mods" })
        .join(format!("{}.zip", m.id))
}
