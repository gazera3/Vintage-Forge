#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod add;
mod explore;
mod manage;
mod pages;
mod server_page;
mod theme;
use anyhow::{Context as _, Result};
use eframe::egui::*;
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};
use theme::*;
use vintage_forge::{database, disk::*, engine::*, model::*, net::*};
fn main() {
    if let Err(e) = start() {
        rfd::MessageDialog::new()
            .set_title("Vintage Forge")
            .set_description(format!("{e:#}"))
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}
fn start() -> Result<()> {
    let root = home();
    fs::create_dir_all(&root)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("sessao.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock).context("Já existe outra janela do Vintage Forge")?;
    for id in folders(&root.join("profiles")) {
        let d = dir(&root, &id)?;
        if d.join("transacao.json").try_exists()? {
            idle()?;
            recover(&d)?;
        }
    }
    let settings = root.join("settings.json");
    let mut s: Settings = if settings.try_exists()? {
        load(&settings).context("Erro ao ler settings.json. O arquivo foi preservado.")?
    } else {
        Settings::default()
    };
    let list = profiles(&root);
    if !list.iter().any(|(id, _)| id == &s.active) {
        s.active.clear()
    }
    let api = Api::new(&root)?;
    database::sync(&root, &list)?;
    let engine = Arc::new(Engine { root, api });
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(eframe::icon_data::from_png_bytes(ICON)?)
            .with_drag_and_drop(true)
            .with_inner_size([1190., 795.])
            .with_min_inner_size([790., 570.]),
        ..Default::default()
    };
    eframe::run_native(
        "Vintage Forge",
        opts,
        Box::new(move |cc| Ok(Box::new(Forge::new(&cc.egui_ctx, engine, rt, s, list)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}
struct Forge {
    engine: Arc<Engine>,
    rt: tokio::runtime::Runtime,
    s: Settings,
    orig: Vec<String>,
    list: Vec<(String, Pack)>,
    packs: Vec<Pack>,
    servers: server_page::Catalog,
    page: usize,
    art: Option<TextureHandle>,
    emblem: TextureHandle,
    job: Option<Receiver<Result<Done>>>,
    ctl: Progress,
    note: String,
    err: bool,
    selected: Option<usize>,
    edit: Option<(String, Pack)>,
    delete: bool,
    catalog: Vec<Value>,
    tags: std::collections::BTreeSet<String>,
    filter: String,
    category: String,
    popular: bool,
    detail: Option<explore::Details>,
    pictures: explore::Pictures,
    updates: Option<Vec<Mod>>,
    logs: bool,
    offset: usize,
    ctx: Context,
    adding: add::Dialog,
    sharing: Option<ShareDialog>,
}
struct ShareDialog {
    last_code: String,
}
impl Forge {
    fn new(
        ctx: &Context,
        engine: Arc<Engine>,
        rt: tokio::runtime::Runtime,
        s: Settings,
        list: Vec<(String, Pack)>,
    ) -> Self {
        init(ctx);
        let orig = originals(&s.data);
        Self {
            servers: server_page::Catalog::load(&engine.root),
            engine,
            rt,
            s,
            orig,
            list,
            packs: packs(),
            page: 0,
            art: None,
            emblem: ctx.load_texture(
                "Vintage Forge",
                decode(ICON).expect("Ícone do aplicativo"),
                TextureOptions::LINEAR,
            ),
            job: None,
            ctl: Progress::default(),
            note: String::new(),
            err: false,
            selected: None,
            edit: None,
            delete: false,
            catalog: vec![],
            tags: Default::default(),
            filter: String::new(),
            category: String::new(),
            popular: false,
            detail: None,
            pictures: Default::default(),
            updates: None,
            logs: false,
            offset: 0,
            ctx: ctx.clone(),
            adding: add::Dialog::default(),
            sharing: None,
        }
    }
    fn current(&self) -> Option<&Pack> {
        self.list
            .iter()
            .find(|(id, _)| id == &self.s.active)
            .map(|(_, p)| p)
    }
    fn active_name(&self) -> String {
        self.current()
            .map(|p| p.name.clone())
            .unwrap_or("Jogo original".into())
    }
    fn notify(&mut self, msg: impl Into<String>, err: bool) {
        self.note = msg.into();
        self.err = err;
        if database::record(&self.engine.root, &self.note, err).is_err()
            && let Ok(mut f) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.engine.root.join("forge.log"))
        {
            let _ = writeln!(f, "{}  {}", stamp(), self.note);
        }
    }
    fn persist(&mut self) {
        if let Err(e) = save(&self.engine.root.join("settings.json"), &self.s) {
            self.notify(e.to_string(), true);
        }
    }
    fn active(&mut self, id: String) {
        self.s.active = id;
        self.updates = None;
        self.persist();
        self.delete = false;
    }
    fn go(&mut self, i: usize) {
        self.page = i;
        self.selected = None;
        self.detail = None;
        self.delete = false;
        self.edit = None;
        if i == 3 && self.catalog.is_empty() && self.job.is_none() {
            self.run(Task::Catalog)
        }
    }
    fn run(&mut self, task: Task) {
        if self.job.is_some() {
            return;
        }
        self.note.clear();
        self.ctl = Progress {
            confirm_versions: Some(|message| {
                rfd::MessageDialog::new()
                    .set_title("Mod indicado para outra versão")
                    .set_level(rfd::MessageLevel::Warning)
                    .set_description(message)
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show()
                    == rfd::MessageDialogResult::Yes
            }),
            ..Progress::default()
        };
        let ctl = self.ctl.clone();
        let engine = self.engine.clone();
        let s = self.s.clone();
        let ctx = self.ctx.clone();
        let (tx, rx) = channel();
        self.job = Some(rx);
        self.rt.spawn(async move {
            let result = engine.clone().run(task, s.clone(), ctl).await;
            if !matches!(result, Ok(Done::Preview(_))) {
                let _ = engine.api.trim(s.cache_mb);
            }
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    fn install(&mut self, p: Pack, target: String, play: bool, local: Option<PathBuf>) {
        self.go(5);
        self.run(Task::Install {
            pack: Box::new(p),
            target,
            play,
            local,
            catalog: false,
        })
    }
    fn poll(&mut self) {
        let Some(rx) = &self.job else { return };
        let r = match rx.try_recv() {
            Ok(v) => v,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.ctx.request_repaint_after(Duration::from_millis(150));
                return;
            }
            Err(_) => Err(anyhow::anyhow!("Operação interrompida")),
        };
        self.job = None;
        match r {
            Ok(Done::Published(code)) => {
                self.ctx.copy_text(code.clone());
                self.sharing = Some(ShareDialog {
                    last_code: code.clone(),
                });
                let saved = dir(&self.engine.root, &self.s.active)
                    .and_then(|d| save(&d.join("compartilhamento.json"), &code));
                if let Err(err) = saved {
                    self.notify(format!("Publicado. Copie o UUID agora. Falha ao salvar o código neste PC: {err}"), true);
                } else {
                    self.notify("UUID copiado. Cole na conversa com seus amigos.", false);
                }
            }
            Ok(Done::Preview(data)) => {
                self.ctl = Progress::default();
                self.adding.review(data)
            }
            Err(e) => self.notify(format!("{e:#}"), true),
            Ok(Done::Message(t)) => self.notify(t, false),
            Ok(Done::Server(server)) => {
                self.servers.selected = Some(server.id);
                self.servers.entries.insert(server.id, server);
                self.notify("Lista do servidor salva.", false);
            }
            Ok(Done::Catalog(mut items)) => {
                items.sort_by_key(|v| std::cmp::Reverse(v["downloads"].as_u64().unwrap_or(0)));
                self.tags = items
                    .iter()
                    .flat_map(|m| {
                        m["tags"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                    })
                    .collect();
                self.catalog = items;
            }
            Ok(Done::Detected(s)) => {
                self.s = s;
                self.orig = originals(&self.s.data);
                self.persist();
                self.notify("Detecção concluída.", false);
            }
            Ok(Done::Updates(v)) => {
                self.notify(
                    format!("{} atualização(ões) encontrada(s).", v.len()),
                    false,
                );
                self.updates = Some(v);
            }
            Ok(Done::Detail(v, extras)) => {
                if self.page == 3 {
                    self.show_mod(v, extras);
                    if self.catalog.is_empty() {
                        self.run(Task::Catalog);
                    }
                }
            }
            Ok(Done::Added(id)) => {
                self.list = profiles(&self.engine.root);
                if let Err(e) = database::sync(&self.engine.root, &self.list) {
                    self.notify(
                        format!("Perfil salvo, falha ao atualizar SQLite: {e}"),
                        true,
                    );
                    return;
                }
                if self.s.active.is_empty() || self.s.active == id {
                    self.active(id);
                }
                let rows = self.ctl.rows.lock().unwrap();
                let warnings: Vec<_> = rows
                    .iter()
                    .filter_map(|r| {
                        r.declared_for
                            .as_ref()
                            .map(|v| format!("{} indicado para {v}", r.name))
                    })
                    .collect();
                let added: Vec<_> = rows
                    .iter()
                    .filter(|r| !r.required_by.is_empty() && r.status == "Verificado")
                    .map(|r| r.name.as_str())
                    .collect();
                let note = if !warnings.is_empty() {
                    format!(
                        "Instalado. {}. Compatibilidade com {} não confirmada.",
                        warnings.join(", "),
                        self.s.game
                    )
                } else if !added.is_empty() {
                    format!(
                        "Instalação concluída. Dependências baixadas · {}",
                        added.join(", ")
                    )
                } else {
                    "Instalação concluída. Dependências verificadas.".into()
                };
                drop(rows);
                self.notify(note, false);
            }
            Ok(Done::Library(id, play)) => {
                let archived = id.is_empty() && !play;
                self.list = profiles(&self.engine.root);
                if let Err(e) = database::sync(&self.engine.root, &self.list) {
                    self.notify(
                        format!("Perfil salvo, falha ao atualizar SQLite: {e}"),
                        true,
                    );
                    return;
                }
                if play && !id.is_empty() {
                    self.s.recent.retain(|k| k != &id);
                    self.s.recent.insert(0, id.clone());
                    self.s.recent.truncate(5);
                }
                self.active(id);
                self.go(if play { 0 } else { 2 });
                self.notify(
                    if play {
                        "Jogo iniciado."
                    } else if archived {
                        "Perfil arquivado. Mundos preservados."
                    } else {
                        "Perfil salvo e ativado."
                    },
                    false,
                );
                if play && self.s.exit {
                    self.ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }
    fn sidebar(&mut self, ui: &mut Ui) {
        brand(ui, &self.emblem);
        ui.add_space(8.);
        for (i, _) in PAGES.iter().enumerate() {
            if i == 0 || i == 3 || i == 7 {
                ui.add_space(7.);
                cap(
                    ui,
                    ["  JOGAR", "  CONTEÚDO", "  SISTEMA"][if i == 0 {
                        0
                    } else if i == 3 {
                        1
                    } else {
                        2
                    }],
                );
            }
            if nav(ui, i, self.page == i) {
                self.go(i)
            }
        }
        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            sub(
                ui,
                concat!("Vintage Forge   ·   ", env!("CARGO_PKG_VERSION")),
            );
            if self.job.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Em andamento");
                });
            }
        });
    }
    fn body(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(PAGES[self.page])
                    .size(28.)
                    .strong()
                    .color(LIGHT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if matches!(self.page, 0..=2 | 4)
                    && self.job.is_none()
                    && self.edit.is_none()
                    && primary(ui, "+  Adicionar modpack")
                {
                    self.adding.open(self.page == 4 && self.current().is_some());
                }
                if ui.available_width() < 175. && self.page != 8 {
                    return;
                }
                if ui
                    .button(
                        RichText::new(if self.s.exe.is_file() {
                            format!("Vintage Story  {}", self.s.game)
                        } else {
                            "Configurar jogo".into()
                        })
                        .color(if self.s.exe.is_file() {
                            MINT
                        } else {
                            COPPER
                        }),
                    )
                    .clicked()
                {
                    self.go(8)
                }
            });
        });
        ui.add_space(7.);
        if self.page == 3 {
            self.catalog_status(ui);
        }
        if !self.note.is_empty() && self.page != 3 {
            let msg = self.note.clone();
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("×").clicked() {
                    self.note.clear()
                }
                ui.colored_label(
                    if self.err {
                        Color32::from_rgb(255, 155, 122)
                    } else {
                        MINT
                    },
                    msg,
                );
            });
        }
        if self.job.is_some() && !matches!(self.page, 3 | 5) {
            ui.horizontal(|ui| {
                ui.spinner();
                sub(ui, "Processando…");
                if ui.link("Ver fila").clicked() {
                    self.go(5)
                }
            });
        }
        let key = (self.page, self.selected, self.edit.is_some(), self.offset);
        ScrollArea::vertical()
            .id_salt(key)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(5.);
                if self.art.is_none() && matches!(self.page, 0..=2) {
                    self.art = Some(atlas(&self.ctx));
                }
                match self.page {
                    0 => self.home_page(ui),
                    1 => self.explore(ui),
                    2 => self.library(ui),
                    3 => self.mods(ui),
                    4 => self.mine(ui),
                    5 => self.downloads(ui),
                    6 => self.update_page(ui),
                    7 => self.backups(ui),
                    _ => self.settings(ui),
                }
                ui.add_space(14.);
            });
    }
}
impl eframe::App for Forge {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.draw(ctx);
    }
}
impl Forge {
    fn draw(&mut self, ctx: &Context) {
        self.poll();
        SidePanel::left("navegacao")
            .resizable(false)
            .exact_width(212.)
            .frame(
                Frame::new()
                    .fill(NAV)
                    .inner_margin(Margin::symmetric(13, 16)),
            )
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| self.sidebar(ui));
            });
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(26, 23)),
            )
            .show(ctx, |ui| self.body(ui));
        if self.sharing.is_some() {
            self.share_dialog(ctx);
        } else if self.detail.is_some() {
            self.mod_dialog(ctx);
        } else {
            self.add_dialog(ctx);
        }
    }
}

#[test]
fn layout_all_pages() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let ctx = Context::default();
    let root = temp.path().to_owned();
    let engine = Arc::new(Engine {
        api: Api::new(&root)?,
        root,
    });
    let runtime = tokio::runtime::Runtime::new()?;
    let settings = Settings {
        game: "1.22.7".to_owned(),
        active: "1".to_owned(),
        ..Settings::default()
    };
    let list = vec![("1".to_string(), packs().remove(0))];
    let mut app = Forge::new(&ctx, engine, runtime, settings, list);
    for dim in [vec2(790., 570.), vec2(1190., 795.)] {
        for page in 0..PAGES.len() + 2 {
            app.page = match page {
                9 => 1,
                10 => 2,
                x => x,
            };
            app.selected = (page == 9).then_some(7);
            app.edit = (page == 10).then(|| app.list[0].clone());
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, dim)),
                ..Default::default()
            };
            let frame = ctx.run(input, |ctx| app.draw(ctx));
            assert!(!frame.shapes.is_empty());
        }
    }
    Ok(())
}
