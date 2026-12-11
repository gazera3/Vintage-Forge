use crate::{disk::*, model::*, net::*};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::PathBuf, sync::Arc};

pub enum Task {
    Publish,
    ExportZip(PathBuf),
    SharedPack(String),
    Server(u64),
    Scan(Vec<PathBuf>),
    Install {
        pack: Box<Pack>,
        target: String,
        play: bool,
        local: Option<PathBuf>,
        catalog: bool,
    },
    Play,
    Verify,
    Archive,
    Duplicate,
    Backup,
    Restore(String),
    Updates,
    Catalog,
    Detail(String, bool),
    Refresh,
}
pub enum Done {
    Published(String),
    Server(crate::servers::Server),
    Preview(crate::import::Preview),
    Library(String, bool),
    Message(String),
    Catalog(Vec<Value>),
    Detail(Value, bool),
    Added(String),
    Updates(Vec<Mod>),
    Detected(Settings),
}
pub struct Engine {
    pub root: PathBuf,
    pub api: Api,
}
impl Engine {
    pub async fn run(self: Arc<Self>, task: Task, mut s: Settings, ctl: Progress) -> Result<Done> {
        let root = &self.root;
        let id = s.active.clone();
        let active = || dir(root, &id);
        match task {
            Task::ExportZip(path) => {
                let d = active()?;
                ensure!(
                    !path.starts_with(root) && !path.starts_with(&s.data),
                    "Escolha um destino fora das pastas do Forge e do jogo."
                );
                let p = load(&d.join("pack.json"))?;
                crate::share::export_zip(&d, &p, &path)?;
                Ok(Done::Message(format!(
                    "ZIP pronto para enviar em {}",
                    path.display()
                )))
            }
            Task::Publish => {
                let d = active()?;
                let p = load(&d.join("pack.json"))?;
                let code = crate::share::publish(&d, &p).await?;
                Ok(Done::Published(code))
            }
            Task::SharedPack(code) => {
                let preview = crate::share::fetch(&code, &self.api.cache, &s.game, &ctl).await?;
                ensure!(ctl.state() != 2, "Importação cancelada");
                Ok(Done::Preview(preview))
            }
            Task::Server(id) => {
                let server = self.api.server(id).await?;
                let folder = root.join("server-packs");
                fs::create_dir_all(&folder)?;
                save(&folder.join(format!("{id}.json")), &server)?;
                Ok(Done::Server(server))
            }
            Task::Scan(paths) => Ok(Done::Preview(crate::import::scan(
                paths,
                &s.game,
                &self.api.cache,
                &ctl,
            )?)),
            Task::Verify => {
                let d = active()?;
                let p: Pack = load(&d.join("pack.json"))?;
                p.validate(&s.game, true)?;
                check_files(&d, &p)?;
                Ok(Done::Message(format!(
                    "Integridade de {} ZIPs confirmada.",
                    p.mods.len()
                )))
            }
            Task::Archive => {
                idle()?;
                let d = active()?;
                backup(&d)?;
                idle()?;
                fs::write(d.join("arquivado"), [])?;
                Ok(Done::Library(String::new(), false))
            }
            Task::Refresh => {
                let other = Settings::default();
                if !other.exe.as_os_str().is_empty() {
                    s.exe = other.exe;
                }
                s.game = version(&s.exe);
                Ok(Done::Detected(s))
            }
            Task::Catalog => {
                let mut items = match self.api.api("mods", false).await {
                    Ok(mut data) => {
                        let items = std::mem::take(
                            data["mods"].as_array_mut().context("Catálogo inválido")?,
                        );
                        if !items.is_empty() {
                            crate::database::catalog(root, &items)?;
                        }
                        items
                    }
                    Err(e) => {
                        let stored = crate::database::offline(root)?;
                        if stored.is_empty() {
                            return Err(e);
                        }
                        stored
                    }
                };
                items.retain(|v| {
                    v["modidstrs"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|e| e.as_str().is_some_and(id_ok)))
                });
                Ok(Done::Catalog(items))
            }
            Task::Detail(key, extras) => {
                let v = self.api.api(&format!("mod/{key}"), false).await?;
                ensure!(v["mod"].is_object(), "Página de mod inválida");
                Ok(Done::Detail(v, extras))
            }
            Task::Updates => {
                let p: Pack = load(&active()?.join("pack.json"))?;
                Ok(Done::Updates(updates(&self.api, &p).await?))
            }
            Task::Play => {
                let d = if id.is_empty() {
                    s.data.clone()
                } else {
                    let d = active()?;
                    let p: Pack = load(&d.join("pack.json"))?;
                    p.validate(&s.game, true)?;
                    check_files(&d, &p)?;
                    d
                };
                launch(&s, &d)?;
                Ok(Done::Library(id, true))
            }
            Task::Backup => {
                idle()?;
                let d = active()?;
                let key = backup(&d)?;
                Ok(Done::Message(format!(
                    "Cópia {key} criada com mods e configurações."
                )))
            }
            Task::Restore(key) => {
                idle()?;
                ensure!(id_ok(&key), "Backup inválido");
                let d = active()?;
                let src = d.join("backups").join(key);
                let p: Pack = load(&src.join("pack.json"))?;
                p.validate(&s.game, true)?;
                check_files(&src, &p)?;
                let st = stage(&d)?;
                snapshot(&src, &st)?;
                idle()?;
                transaction(&d, &st, || Ok(()))?;
                Ok(Done::Library(id, false))
            }
            Task::Duplicate => {
                idle()?;
                let src = active()?;
                let new = stamp();
                let d = dir(root, &new)?;
                let st = stage(&d)?;
                snapshot(&src, &st)?;
                let mut p: Pack = load(&st.join("pack.json"))?;
                p.name.push_str(" · cópia");
                p.validate(&s.game, true)?;
                check_files(&st, &p)?;
                save(&st.join("pack.json"), &p)?;
                idle()?;
                transaction(&d, &st, || Ok(()))?;
                Ok(Done::Library(new, false))
            }
            Task::Install {
                pack,
                target,
                play,
                local,
                catalog,
            } => {
                idle()?;
                let mut p = *pack;
                let id = if target.is_empty() { stamp() } else { target };
                let d = dir(root, &id)?;
                let previous = if d.join("pack.json").is_file() {
                    let prev: Pack = load(&d.join("pack.json"))?;
                    prev.validate(&s.game, true)?;
                    check_files(&d, &prev)?;
                    prev.mods
                } else {
                    Vec::new()
                };
                let actual = version(&s.exe);
                ensure!(
                    actual.is_empty() || actual == s.game,
                    "Versão instalada mudou para {actual}. Atualize as configurações"
                );
                if play {
                    ensure!(
                        s.exe.is_file(),
                        "Indique o executável do jogo em Configurações"
                    )
                }
                ensure!(
                    p.game == s.game && !s.game.is_empty(),
                    "Pacote para {}. Instalação: {}",
                    p.game,
                    s.game
                );
                ensure!(
                    p.mods.len() <= 400 && p.mods.iter().all(|m| m.size <= MAX),
                    "Manifesto muito grande"
                );
                if let Some(path) = local {
                    let b = read_zip(&path)?;
                    let m = inspect(&b)?;
                    fs::write(self.api.cache.join(format!("{}.zip", m.sha256)), b)?;
                    p.mods.retain(|old| old.id != m.id);
                    p.mods.push(m);
                }
                let free = fs2::available_space(root)?;
                let size: u64 = p.mods.iter().map(|m| m.size).sum();
                ensure!(
                    free > size * 2 + 32 * 1048576,
                    "Espaço livre insuficiente para baixar e instalar"
                );
                let paths = self
                    .api
                    .resolve_install(&mut p, &d, &s, &ctl, catalog)
                    .await?;
                ensure!(
                    fs2::available_space(root)?
                        > p.mods.iter().map(|m| m.size).sum::<u64>() + 16777216,
                    "Espaço insuficiente para instalar"
                );
                idle()?;
                confirm_older_mods(&p, &previous, &ctl)?;
                idle()?;
                let st = stage(&d)?;
                stage_mods(&d, &st, &p, &paths)?;
                ensure!(ctl.state() != 2, "Instalação cancelada");
                idle()?;
                transaction(&d, &st, || if play { launch(&s, &d) } else { Ok(()) })?;
                if catalog {
                    Ok(Done::Added(id))
                } else {
                    Ok(Done::Library(id, play))
                }
            }
        }
    }
}

fn confirm_older_mods(p: &Pack, previous: &[Mod], ctl: &Progress) -> Result<()> {
    let mut lines = Vec::new();
    for m in &p.mods {
        if m.disabled
            || previous
                .iter()
                .any(|old| !old.disabled && old.id == m.id && old.sha256 == m.sha256)
        {
            continue;
        }
        if let Some(tag) = &m.declared_for {
            lines.push(format!(
                "{} {} · publicado para Vintage Story {tag}",
                m.id, m.version
            ));
        } else if m.release == 0
            && let Some(min) = m.deps.get("game")
            && let (Ok(min), Ok(game)) =
                (semver::Version::parse(min), semver::Version::parse(&p.game))
            && min < game
        {
            lines.push(format!(
                "{} {} · o ZIP declara Vintage Story {min} como mínimo",
                m.id, m.version
            ));
        }
    }
    if !lines.is_empty() {
        let message = format!(
            "Seu jogo é Vintage Story {}.\n\n{}\n\nDeseja instalar mesmo assim?",
            p.game,
            lines.join("\n")
        );
        ensure!(
            ctl.confirm_versions
                .is_some_and(|confirm| confirm(&message)),
            "Instalação cancelada antes de alterar o perfil."
        );
    }
    Ok(())
}
