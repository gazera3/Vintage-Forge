use crate::{disk::*, model::*};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Url};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{task::JoinSet, time::sleep};
#[derive(Default, Clone)]
pub struct Row {
    pub name: String,
    pub required_by: String,
    pub declared_for: Option<String>,
    pub total: u64,
    pub done: u64,
    pub status: String,
    pub speed: f64,
}
#[derive(Clone, Default)]
pub struct Progress {
    pub confirm_versions: Option<fn(&str) -> bool>,
    pub rows: Arc<Mutex<Vec<Row>>>,
    pub state: Arc<AtomicU8>,
}
impl Progress {
    pub fn set(&self, n: u8) {
        self.state.store(n, Ordering::Relaxed)
    }
    pub fn state(&self) -> u8 {
        self.state.load(Ordering::Relaxed)
    }
    async fn wait(&self) -> Result<()> {
        while self.state() == 1 {
            sleep(Duration::from_millis(120)).await;
        }
        ensure!(self.state() != 2, "Operação cancelada");
        Ok(())
    }
    pub(crate) fn update(&self, i: usize, f: impl FnOnce(&mut Row)) {
        f(&mut self.rows.lock().unwrap()[i]);
    }
}
#[derive(Clone)]
pub struct Api {
    pub cache: PathBuf,
    client: Client,
    gate: Arc<tokio::sync::Mutex<Instant>>,
}
fn allowed(u: &Url) -> bool {
    u.scheme() == "https"
        && matches!(
            u.host_str(),
            Some("mods.vintagestory.at" | "moddbcdn.vintagestory.at")
        )
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
}
pub fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
pub fn compatible(r: &Value, game: &str) -> bool {
    r["tags"]
        .as_array()
        .is_some_and(|t| t.iter().any(|v| v == game))
        && field(r, "filename").to_lowercase().ends_with(".zip")
}
pub fn release(r: &Value) -> Mod {
    Mod {
        id: field(r, "modidstr").to_lowercase(),
        version: field(r, "modversion").into(),
        release: r["releaseid"].as_u64().unwrap_or(0),
        ..Mod::default()
    }
}
pub fn choose<'a>(v: &'a Value, m: &Mod, game: &str) -> Result<&'a Value> {
    select_release(v, m, game, None)
}
pub fn earlier_game(r: &Value, game: &str) -> Option<semver::Version> {
    if !field(r, "filename").to_ascii_lowercase().ends_with(".zip") || compatible(r, game) {
        return None;
    }
    let target = semver::Version::parse(game).ok()?;
    if !target.pre.is_empty() || !target.build.is_empty() {
        return None;
    }
    r["tags"]
        .as_array()?
        .iter()
        .filter_map(|t| semver::Version::parse(t.as_str()?).ok())
        .filter(|v| v.pre.is_empty() && v.build.is_empty() && v < &target)
        .max()
}
pub fn choose_install<'a>(v: &'a Value, m: &Mod, game: &str) -> Result<&'a Value> {
    select_release(v, m, game, Some(&[]))
}
fn select_release<'a>(
    v: &'a Value,
    m: &Mod,
    game: &str,
    requirements: Option<&[String]>,
) -> Result<&'a Value> {
    let list = v["mod"]["releases"]
        .as_array()
        .context("Sem versões")?
        .iter()
        .filter(|r| {
            let x = release(r);
            (if m.id.is_empty() {
                id_ok(&x.id) && !core(&x.id)
            } else {
                x.id == m.id
            }) && x.release != 0
                && field(r, "filename").to_ascii_lowercase().ends_with(".zip")
                && requirements.is_none_or(|mins| mins.iter().all(|min| meets(&x.version, min)))
                && (m.release == 0 || x.release == m.release)
                && (m.version.is_empty() || m.version == x.version)
        });
    let mut exact = list.clone().filter(|r| compatible(r, game));
    exact
        .clone()
        .find(|r| !field(r, "modversion").contains('-'))
        .or_else(|| exact.next())
        .or_else(|| {
            requirements?;
            // Keep API order for releases targeting the same game version.
            list.filter_map(|r| earlier_game(r, game).map(|tag| (r, tag)))
                .reduce(|best, next| if next.1 > best.1 { next } else { best })
                .map(|(r, _)| r)
        })
        .with_context(|| {
            format!(
                "{} sem ZIP compatível com {game} para a versão solicitada",
                m.id
            )
        })
}
enum Source<'a> {
    Preview(&'a Value),
    ServerVersion,
    Catalog,
    Dependency(Vec<String>),
}

#[test]
fn dependency_only_uses_earlier_stable_patches_as_last_choice() {
    use serde_json::json;
    let m = Mod {
        id: "lib".into(),
        ..Default::default()
    };
    let mins = ["1.2.0".to_owned(), "1.2.6".to_owned()];
    let entry = |version: &str, game: &str| json!({"modidstr":"lib","modversion":version,"tags":[game],"filename":"lib.zip","releaseid":12});
    let mut doc = json!({"mod":{"releases":[entry("1.2.7","1.22.3"),entry("1.2.6","1.22.7")]}});
    let dep = |doc: &Value, game: &str| {
        select_release(doc, &m, game, Some(&mins)).map(|r| release(r).version)
    };
    assert_eq!(dep(&doc, "1.22.7").unwrap(), "1.2.6");
    doc["mod"]["releases"][1] = entry("1.2.1", "1.22.7");
    assert_eq!(dep(&doc, "1.22.7").unwrap(), "1.2.7");
    doc["mod"]["releases"] = json!([entry("1.2.7", "1.22.3")]);
    assert!(choose(&doc, &m, "1.22.7").is_err());
    assert!(choose_install(&doc, &m, "1.22.7").is_ok());
    doc["mod"]["releases"] = json!([entry("2.0.0", "1.21.9"), entry("1.2.7", "1.22.3")]);
    assert_eq!(
        release(choose_install(&doc, &m, "1.22.7").unwrap()).version,
        "1.2.7"
    );
    doc["mod"]["releases"] = json!([entry("2.0.0", "1.21.9")]);
    assert!(choose_install(&doc, &m, "1.22.7").is_ok());
    assert!(dep(&doc, "1.22.7-rc.1").is_err());
    for (version, tag) in [
        ("1.2.7", "1.22.8"),
        ("1.2.7", "1.22.3-pre.1"),
        ("1.2.5", "1.22.3"),
    ] {
        doc["mod"]["releases"] = json!([entry(version, tag)]);
        assert!(dep(&doc, "1.22.7").is_err(), "{version} / {tag}");
    }
}
impl Api {
    pub fn new(root: &Path) -> Result<Self> {
        let cache = root.join("cache");
        fs::create_dir_all(&cache)?;
        crate::database::init(root)?;
        let client = Client::builder()
            .user_agent(concat!(
                "VintageForge/",
                env!("CARGO_PKG_VERSION"),
                " (Vintage Story mod manager)"
            ))
            .https_only(true)
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(180))
            .redirect(reqwest::redirect::Policy::custom(|a| {
                if a.previous().len() < 4 && allowed(a.url()) {
                    a.follow()
                } else {
                    a.stop()
                }
            }))
            .build()?;
        Ok(Self {
            cache,
            client,
            gate: Arc::new(tokio::sync::Mutex::new(Instant::now())),
        })
    }
    pub async fn server(&self, id: u64) -> Result<crate::servers::Server> {
        let url = format!("https://servers.vintagestory.at/s/{id}");
        let bytes = self.get(&url, 2 * 1024 * 1024, None).await?;
        let html = std::str::from_utf8(&bytes)?;
        let mut server = crate::servers::Server::parse(id, html)?;
        if let Some(url) = crate::servers::thumbnail_url(html)
            && let Ok(bytes) = self.get(url, 8 * 1024 * 1024, None).await
            && let Ok(image) = cover_bytes(&bytes)
            && let Some(p) = server.presentation.as_mut()
        {
            p.cover_image = image;
        }
        Ok(server)
    }
    async fn get(
        &self,
        url: &str,
        max: u64,
        progress: Option<(&Progress, usize)>,
    ) -> Result<Vec<u8>> {
        let uri = Url::parse(url)?;
        ensure!(
            allowed(&uri)
                || (progress.is_none() && crate::servers::official_thumbnail(url))
                || (progress.is_none()
                    && crate::servers::server_id(url).is_some()
                    && url.starts_with("https://servers.vintagestory.at/s/")),
            "Endereço fora do banco oficial"
        );
        let mut error = String::new();
        for attempt in 0..3 {
            if let Some((p, i)) = progress {
                p.wait().await?;
                p.update(i, |r| {
                    r.done = 0;
                    r.status = format!("Baixando · tentativa {}", attempt + 1);
                });
            }
            if uri.host_str() == Some("mods.vintagestory.at") {
                let mut gate = self.gate.lock().await;
                tokio::time::sleep_until((*gate).into()).await;
                *gate = Instant::now() + Duration::from_millis(1100);
            }
            let result: Result<Vec<u8>> = async {
                let mut r = self.client.get(uri.clone()).send().await?;
                if r.status().as_u16() == 429 {
                    let wait = r
                        .headers()
                        .get("retry-after")
                        .and_then(|h| h.to_str().ok()?.parse::<u64>().ok())
                        .unwrap_or(30);
                    *self.gate.lock().await =
                        Instant::now() + Duration::from_secs(wait.clamp(1, 3600));
                    bail!("Limite da API. Aguarde {wait} segundos")
                }
                ensure!(r.status().is_success(), "HTTP {}", r.status());
                let size = r.content_length().unwrap_or(0);
                ensure!(size <= max, "Resposta muito grande");
                let start = Instant::now();
                let mut data = vec![];
                loop {
                    if let Some((p, _)) = progress {
                        p.wait().await?
                    }
                    let Some(bytes) = r.chunk().await? else { break };
                    ensure!(
                        (data.len() + bytes.len()) as u64 <= max,
                        "Limite de tamanho excedido"
                    );
                    data.extend_from_slice(&bytes);
                    if let Some((p, i)) = progress {
                        p.update(i, |row| {
                            if size > 0 {
                                row.total = size
                            }
                            row.done = data.len() as u64;
                            row.speed = row.done as f64 / start.elapsed().as_secs_f64().max(0.1);
                        });
                    }
                }
                ensure!(
                    !data.is_empty() && (size == 0 || data.len() as u64 == size),
                    "Download incompleto"
                );
                Ok(data)
            }
            .await;
            match result {
                Ok(b) => return Ok(b),
                Err(e) => {
                    error = e.to_string();
                    if error.contains("Limite da API")
                        || error.contains("cancelada")
                        || error.contains("HTTP 404")
                    {
                        break;
                    }
                }
            }
            if attempt < 2 {
                sleep(Duration::from_secs(1 << attempt)).await
            }
        }
        bail!("Falha em {}: {error}", uri.host_str().unwrap_or(""))
    }
    pub async fn api(&self, path: &str, fresh: bool) -> Result<Value> {
        ensure!(
            matches!(path, "mods" | "gameversions") || path.strip_prefix("mod/").is_some_and(id_ok),
            "Consulta inválida"
        );
        let file = self.cache.join(format!("{}.json", path.replace('/', "_")));
        if !fresh
            && file
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|dt| dt.as_secs() < 3600)
            && let Ok(v) = load(&file)
        {
            return Ok(v);
        }
        let bytes = match self
            .get(
                &format!("https://mods.vintagestory.at/api/{path}"),
                24 * 1024 * 1024,
                None,
            )
            .await
        {
            Ok(b) => b,
            Err(e) => {
                if !fresh && let Ok(v) = load(&file) {
                    return Ok(v);
                }
                return Err(e);
            }
        };
        let v: Value = serde_json::from_slice(&bytes)?;
        ensure!(
            v["statuscode"] == "200" || v["statuscode"] == 200,
            "API: {}",
            v["statuscode"]
        );
        fs::write(file, bytes)?;
        Ok(v)
    }
    pub async fn logo(&self, url: &str) -> Result<eframe::egui::ColorImage> {
        ensure!(allowed(&Url::parse(url)?), "Imagem fora do banco oficial");
        let f = self.cache.join(format!("{}.img", digest(url.as_bytes())));
        let b = if f.is_file() {
            read_zip(&f)?
        } else {
            let b = self.get(url, 8 * 1024 * 1024, None).await?;
            fs::write(f, &b)?;
            b
        };
        decode(&b)
    }
    pub async fn preview(
        &self,
        r: &Value,
        game: &str,
        installed: Option<Mod>,
        dir: &Path,
    ) -> Result<(Mod, Vec<String>)> {
        let req = release(r);
        ensure!(
            (compatible(r, game) || earlier_game(r, game).is_some())
                && id_ok(&req.id)
                && !core(&req.id)
                && req.release > 0,
            "Versão incompatível"
        );
        let mut item = installed
            .filter(|m| m.id == req.id && m.version == req.version && m.release == req.release)
            .unwrap_or(req);
        item.disabled = false;
        item.declared_for = earlier_game(r, game).map(|v| v.to_string());
        let index = self.cache.join(format!("release-{}.json", item.release));
        if item.sha256.is_empty()
            && let Ok(prev) = load::<Mod>(&index)
            && prev.release == item.release
            && prev.id == item.id
            && prev.version == item.version
            && prev.sha256.len() == 64
            && prev.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            item.sha256 = prev.sha256;
            item.size = prev.size;
        }
        let progress = Progress::default();
        progress.rows.lock().unwrap().push(Row::default());
        let (real, path) = self
            .one(item, game, dir, &progress, 0, Source::Preview(r))
            .await?;
        save(&index, &real)?;
        let zip = zip::ZipArchive::new(fs::File::open(path)?)?;
        let mut extras = std::collections::BTreeSet::new();
        for path in zip.file_names() {
            let norm = path.replace('\\', "/").to_ascii_lowercase();
            let mut parts = norm.split('/');
            if parts.next() == Some("assets")
                && parts.next().is_some()
                && parts.next() == Some("compatibility")
                && let Some(id) = parts.next()
                && id_ok(id)
                && !core(id)
                && id != real.id
                && !real.deps.contains_key(id)
            {
                extras.insert(id.to_owned());
            }
        }
        Ok((real, extras.into_iter().collect()))
    }
    async fn one(
        &self,
        mut m: Mod,
        game: &str,
        dir: &Path,
        progress: &Progress,
        i: usize,
        source: Source<'_>,
    ) -> Result<(Mod, PathBuf)> {
        progress.wait().await?;
        let mut path = self.cache.join(format!("{}.zip", m.sha256));
        let mut data = None;
        if !m.sha256.is_empty() {
            for f in [
                installed(dir, &m),
                dir.join("Mods").join(format!("{}.zip", m.id)),
                dir.join("Desativados").join(format!("{}.zip", m.id)),
                path.clone(),
            ] {
                if f.is_file()
                    && let Ok(b) = read_zip(&f)
                    && digest(&b) == m.sha256
                {
                    data = Some(b);
                    path = f;
                    break;
                }
            }
        }
        let cached = data.is_some();
        let b = if let Some(b) = data {
            b
        } else {
            ensure!(
                m.release != 0 || m.sha256.is_empty(),
                "{} é local. Adicione o ZIP original com o mesmo SHA-256.",
                m.id
            );
            progress.update(i, |r| r.status = "Consultando API".into());
            let details;
            let r = if let Source::Preview(r) = source {
                r
            } else {
                details = self.api(&format!("mod/{}", m.id), false).await?;
                match source {
                    Source::ServerVersion => details["mod"]["releases"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|r| {
                            let candidate = release(r);
                            candidate.id == m.id
                                && candidate.version == m.version
                                && candidate.release != 0
                                && (m.release == 0 || m.release == candidate.release)
                                && field(r, "filename").to_ascii_lowercase().ends_with(".zip")
                        })
                        .with_context(|| {
                            format!("{} {} indisponível no Mod DB", m.id, m.version)
                        })?,
                    Source::Dependency(mins) => select_release(&details, &m, game, Some(&mins))?,
                    _ => choose_install(&details, &m, game)?,
                }
            };
            m.declared_for = earlier_game(r, game).map(|v| v.to_string());
            m.release = release(r).release;
            m.version = release(r).version;
            self.get(field(r, "mainfile"), MAX, Some((progress, i)))
                .await?
        };
        progress.wait().await?;
        progress.update(i, |r| r.status = "Verificando ZIP".into());
        let mut real = inspect(&b).with_context(|| format!("Inspeção de {}", m.id))?;
        ensure!(
            real.id == m.id && real.version == m.version,
            "ID ou versão diferente do solicitado: {}",
            m.id
        );
        ensure!(
            m.sha256.is_empty() || (real.sha256 == m.sha256 && real.size == m.size),
            "SHA-256 ou tamanho incorreto: {}",
            m.id
        );
        real.declared_for = m.declared_for;
        real.release = m.release;
        real.disabled = m.disabled;
        if !m.name.is_empty() {
            real.name = m.name
        }
        if !cached {
            path = self.cache.join(format!("{}.zip", real.sha256));
            fs::write(&path, b)?;
        }
        progress.update(i, |r| {
            r.declared_for = real.declared_for.clone();
            r.done = real.size;
            r.total = real.size;
            r.speed = 0.;
            r.status = if cached { "Reutilizado" } else { "Verificado" }.into();
        });
        Ok((real, path))
    }
    pub async fn resolve(
        &self,
        p: &mut Pack,
        dir: &Path,
        s: &Settings,
        progress: &Progress,
    ) -> Result<Vec<PathBuf>> {
        self.resolve_install(p, dir, s, progress, false).await
    }
    pub(crate) async fn resolve_install(
        &self,
        p: &mut Pack,
        dir: &Path,
        s: &Settings,
        progress: &Progress,
        enable_required: bool,
    ) -> Result<Vec<PathBuf>> {
        ensure!(
            s.game == p.game && !s.game.is_empty(),
            "Versão incompatível. Pacote: {} · instalação: {}",
            p.game,
            s.game
        );
        let mut paths = vec![];
        let requested = p.mods.len();
        let mut seen = std::collections::HashSet::new();
        let mut cursor = 0;
        loop {
            ensure!(p.mods.len() <= 400, "Limite de dependências excedido");
            let end = p.mods.len();
            for m in &p.mods[cursor..] {
                ensure!(
                    id_ok(&m.id)
                        && seen.insert(m.id.clone())
                        && (m.sha256.is_empty()
                            || (m.sha256.len() == 64
                                && m.sha256.bytes().all(|c| c.is_ascii_hexdigit())))
                        && m.size <= MAX,
                    "ID, hash ou tamanho inválido: {}",
                    m.id
                );
                progress.rows.lock().unwrap().push(Row {
                    name: m.id.clone(),
                    required_by: p
                        .mods
                        .iter()
                        .filter(|parent| !parent.disabled && parent.deps.contains_key(&m.id))
                        .map(|parent| parent.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    total: m.size,
                    status: "Na fila".into(),
                    ..Row::default()
                });
            }
            paths.resize(end, PathBuf::new());
            let mut jobs = JoinSet::new();
            while cursor < end || !jobs.is_empty() {
                while jobs.len() < s.limit.clamp(1, 6) && cursor < end {
                    let i = cursor;
                    cursor += 1;
                    let api = self.clone();
                    let m = p.mods[i].clone();
                    let source = if crate::servers::server_id(&p.history).is_some()
                        && p.history.starts_with("https://servers.vintagestory.at/s/")
                        && !m.version.is_empty()
                    {
                        Source::ServerVersion
                    } else if i >= requested || (m.release != 0 && !m.sha256.is_empty()) {
                        let mins: Vec<_> = p
                            .mods
                            .iter()
                            .filter(|parent| !parent.disabled)
                            .filter_map(|parent| parent.deps.get(&m.id).cloned())
                            .collect();
                        if mins.is_empty() {
                            Source::Catalog
                        } else {
                            Source::Dependency(mins)
                        }
                    } else {
                        Source::Catalog
                    };
                    let game = s.game.clone();
                    let d = dir.to_owned();
                    let ctl = progress.clone();
                    jobs.spawn(async move {
                        let result = api.one(m, &game, &d, &ctl, i, source).await;
                        if result.is_err() {
                            ctl.update(i, |r| r.status = "Falha".into())
                        }
                        (i, result)
                    });
                }
                let next = tokio::select! {
                    next=jobs.join_next()=>next,
                    _=sleep(Duration::from_millis(180))=>{
                        ensure!(progress.state()!=2,"Operação cancelada");
                        continue
                    }
                };
                if let Some(j) = next {
                    let (i, result) = j?;
                    let (m, path) = result.map_err(|e| {
                        let id = &p.mods[i].id;
                        if let Some(parent) = p
                            .mods
                            .iter()
                            .find(|m| !m.disabled && m.deps.contains_key(id))
                        {
                            e.context(format!("{} precisa de {id}", parent.id))
                        } else {
                            e
                        }
                    })?;
                    p.mods[i] = m;
                    paths[i] = path;
                }
            }
            if enable_required {
                p.enable_dependencies();
            }
            let missing = p.missing_dependencies();
            if missing.is_empty() {
                break;
            }
            for id in missing {
                p.mods.push(Mod {
                    id,
                    ..Mod::default()
                });
            }
        }
        p.validate(&s.game, true)?;
        progress.wait().await?;
        Ok(paths)
    }
    pub fn trim(&self, mb: u64) -> Result<()> {
        let mut v = vec![];
        let mut total = 0;
        for e in fs::read_dir(&self.cache)? {
            let e = e?;
            if e.file_type()?.is_file() {
                let meta = e.metadata()?;
                total += meta.len();
                v.push((meta.modified()?, e.path(), meta.len()));
            }
        }
        v.sort();
        for (_, p, len) in v {
            if total <= mb.saturating_mul(1048576) {
                break;
            }
            fs::remove_file(p)?;
            total -= len;
        }
        Ok(())
    }
}
fn thumbnail(b: &[u8]) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format()?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(4096);
    lim.max_image_height = Some(4096);
    lim.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(lim);
    Ok(reader.decode()?.thumbnail(640, 360))
}
pub fn cover_file(path: &Path) -> Result<String> {
    ensure!(
        path.metadata()?.len() <= 12 * 1024 * 1024,
        "Capa maior que 12 MiB"
    );
    cover_bytes(&fs::read(path)?)
}
fn cover_bytes(bytes: &[u8]) -> Result<String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let rgb = thumbnail(bytes)?.to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&rgb)?;
    Ok(STANDARD.encode(jpeg))
}
pub fn decode(b: &[u8]) -> Result<eframe::egui::ColorImage> {
    let img = thumbnail(b)?.to_rgba8();
    Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        &img,
    ))
}
pub async fn updates(api: &Api, p: &Pack) -> Result<Vec<Mod>> {
    let mut found = vec![];
    for m in p.mods.iter().filter(|m| m.release > 0) {
        let doc = api.api(&format!("mod/{}", m.id), true).await?;
        let request = Mod {
            id: m.id.clone(),
            ..Mod::default()
        };
        if let Ok(r) = choose(&doc, &request, &p.game) {
            let mut item = release(r);
            if item.version != m.version && meets(&item.version, &m.version) {
                item.disabled = m.disabled;
                item.name = m.name.clone();
                found.push(item)
            }
        }
    }
    Ok(found)
}
