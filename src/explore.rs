use super::*;
#[cfg(test)]
#[path = "explore_tests.rs"]
mod tests;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::TryRecvError;

pub(super) enum Action {
    Open(String, bool),
    Add(Mod),
}

#[derive(Default)]
pub(super) struct Pictures {
    ready: HashMap<String, Option<TextureHandle>>,
    pending: HashMap<String, Receiver<Option<TextureHandle>>>,
}

impl Pictures {
    fn paint(
        &mut self,
        ui: &mut Ui,
        api: &Api,
        rt: &tokio::runtime::Runtime,
        url: &str,
        size: Vec2,
        initial: &str,
    ) -> Response {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        if !ui.is_rect_visible(rect) {
            return response;
        }
        ui.painter().rect_filled(rect, 8, NAV);
        if !url.is_empty() {
            self.pending.retain(|key, rx| {
                let result = match rx.try_recv() {
                    Err(TryRecvError::Empty) => return true,
                    Ok(result) => result,
                    Err(_) => None,
                };
                if self.ready.len() >= 60 {
                    self.ready.clear()
                }
                self.ready.insert(key.clone(), result);
                false
            });
            if let Some(Some(tex)) = self.ready.get(url) {
                let scale =
                    (rect.width() / tex.size_vec2().x).min(rect.height() / tex.size_vec2().y);
                Image::new(tex).corner_radius(7).paint_at(
                    ui,
                    Rect::from_center_size(rect.center(), tex.size_vec2() * scale),
                );
                return response;
            }
            if !self.ready.contains_key(url)
                && !self.pending.contains_key(url)
                && self.pending.len() < 4
            {
                let (tx, rx) = channel();
                self.pending.insert(url.to_owned(), rx);
                let api = api.clone();
                let url = url.to_owned();
                let ctx = ui.ctx().clone();
                rt.spawn(async move {
                    let tex = api
                        .logo(&url)
                        .await
                        .ok()
                        .map(|img| ctx.load_texture(&url, img, TextureOptions::LINEAR));
                    let _ = tx.send(tex);
                    ctx.request_repaint();
                });
            }
        }
        let pending = !url.is_empty() && !self.ready.contains_key(url);
        let text = if pending {
            "…".into()
        } else {
            initial.chars().take(2).collect::<String>().to_uppercase()
        };
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(23.),
            SOFT,
        );
        response
    }

    pub(super) fn card(
        &mut self,
        ui: &mut Ui,
        m: &Value,
        active: Option<&Pack>,
        free: bool,
        rt: &tokio::runtime::Runtime,
        api: &Api,
    ) -> Option<Action> {
        let key = m["modid"].to_string();
        let ids = m["modidstrs"].as_array()?;
        let name = field(m, "name");
        let id = ids.iter().find_map(Value::as_str)?.to_lowercase();
        let current = active.and_then(|p| {
            p.mods.iter().find(|x| {
                ids.iter()
                    .any(|i| i.as_str().is_some_and(|s| s.eq_ignore_ascii_case(&x.id)))
            })
        });
        let mut action = None;
        panel().inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let narrow = ui.available_width() < 625.;
            ui.horizontal(|ui| {
                let size = if narrow {
                    vec2(99., 72.)
                } else {
                    vec2(162., 108.)
                };
                if self
                    .paint(ui, api, rt, field(m, "logo"), size, name)
                    .on_hover_text("Ver mais")
                    .clicked()
                    && free
                {
                    action = Some(Action::Open(key.clone(), false));
                }
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.add(Label::new(RichText::new(name).strong().size(18.)).truncate());
                    cap(
                        ui,
                        format!("{}   ·   {} downloads", field(m, "author"), m["downloads"]),
                    );
                    ui.add(
                        Label::new(RichText::new(field(m, "summary")).color(SOFT).size(14.))
                            .truncate(),
                    )
                    .on_hover_text(field(m, "summary"));
                    if !narrow {
                        action = buttons(ui, free, &key, &id, ids.len(), current).or(action.take());
                    }
                });
            });
            if narrow {
                action = buttons(ui, free, &key, &id, ids.len(), current).or(action.take());
            }
        });
        action
    }
}
fn buttons(
    ui: &mut Ui,
    free: bool,
    key: &str,
    id: &str,
    ids: usize,
    current: Option<&Mod>,
) -> Option<Action> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 7.;
        ui.spacing_mut().button_padding.x = 10.;
        if ui.add_enabled(free, Button::new("Ver mais")).clicked() {
            action = Some(Action::Open(key.into(), false));
        }
        let label = match current {
            Some(m) if m.disabled => "Ativar",
            Some(_) => "Adicionado",
            None => "+ Adicionar",
        };
        if ui
            .add_enabled(
                free && current.is_none_or(|m| m.disabled),
                Button::new(label).fill(GREEN),
            )
            .on_hover_text(
                "Adiciona o mod e as dependências obrigatórias. As já instaladas são reutilizadas.",
            )
            .clicked()
        {
            action = Some(if let Some(m) = current {
                Action::Add(m.clone())
            } else if ids == 1 {
                Action::Add(Mod {
                    id: id.into(),
                    ..Default::default()
                })
            } else {
                Action::Open(key.into(), false)
            });
        }
        if ui
            .add_enabled(
                free,
                Button::new(RichText::new("+ Com complementos").color(MINT)),
            )
            .on_hover_text("Revisar e adicionar o mod com os complementos selecionados")
            .clicked()
        {
            action = Some(Action::Open(key.into(), true));
        }
    });
    action
}

struct Extra {
    item: Mod,
    source: &'static str,
    selected: bool,
}
enum Check {
    Inspected(Result<(Mod, Vec<String>)>),
    Extra(Extra),
    Unavailable(String),
}
pub(super) struct Details {
    data: Value,
    main: Option<Mod>,
    error: String,
    extras: Vec<Extra>,
    unavailable: Vec<String>,
    checking: Option<Receiver<Check>>,
    worker: Option<tokio::task::AbortHandle>,
    photo: usize,
    review: bool,
    more: bool,
    version: usize,
}
impl Drop for Details {
    fn drop(&mut self) {
        if let Some(job) = self.worker.take() {
            job.abort()
        }
    }
}
fn known_id(m: &Value) -> Option<&str> {
    m["modidstrs"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|id| id_ok(id) && !core(id))
}

// Só usamos vínculos no banco oficial em trechos que sugerem uso em conjunto.
fn suggestions(
    catalog: &[Value],
    main: &Mod,
    html: &str,
    integrations: &[String],
) -> Vec<(String, &'static str)> {
    let mut out = vec![];
    let mut seen = HashSet::from([main.id.clone()]);
    seen.extend(main.deps.keys().cloned());
    let lower = html.to_ascii_lowercase();
    let mut keys = Vec::new();
    for (start, _) in lower.match_indices("href=") {
        let Some(raw) = lower[start + 5..].trim_start().strip_prefix(['\'', '"']) else {
            continue;
        };
        let Some(path) = raw
            .split(['\'', '"', '?', '#'])
            .next()
            .and_then(|s| s.strip_prefix("https://mods.vintagestory.at/"))
        else {
            continue;
        };
        let path = path.trim_end_matches('/');
        if !(id_ok(path)
            || path
                .strip_prefix("show/mod/")
                .is_some_and(|s| s.parse::<u64>().is_ok()))
        {
            continue;
        }
        let before = &lower[..start];
        let prefix = &before[..before.rfind('<').unwrap_or(before.len())];
        let context =
            crate::plain(&prefix[prefix.floor_char_boundary(prefix.len().saturating_sub(600))..]);
        let context = &context[context.floor_char_boundary(context.len().saturating_sub(165))..];
        if [
            "incompatible",
            "incompatível",
            "conflict",
            "instead of",
            "do not use",
            "not compatible",
            "alternative to",
            "obsolete",
            "discontinued",
            "not recommended",
            "no longer",
        ]
        .iter()
        .any(|s| context.contains(s))
        {
            continue;
        }
        if [
            "recommend",
            "optional",
            "compatible with",
            "works with",
            "works well",
            "tested with",
            "can be disabled using",
            "to configure",
            "check out",
            "use alongside",
            "also supports",
            "complement",
            "recomend",
            "opcional",
            "compatível com",
        ]
        .iter()
        .any(|s| context.contains(s))
        {
            keys.push(path);
            if keys.len() == 24 {
                break;
            }
        }
    }
    for path in keys {
        let asset = path
            .strip_prefix("show/mod/")
            .and_then(|s| s.parse::<u64>().ok());
        let Some(id) = catalog
            .iter()
            .find(|v| match asset {
                Some(n) => v["assetid"].as_u64() == Some(n),
                None => field(v, "urlalias").eq_ignore_ascii_case(path),
            })
            .and_then(known_id)
        else {
            continue;
        };
        let id = id.to_lowercase();
        if seen.insert(id.clone()) {
            out.push((id, "Descrição do autor"))
        }
    }
    for id in integrations {
        if seen.insert(id.clone())
            && catalog.iter().any(|m| {
                m["modidstrs"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|s| s == id))
            })
        {
            out.push((id.clone(), "Integração no ZIP"));
        }
        if out.len() >= 12 {
            break;
        }
    }
    out.truncate(12);
    out
}
impl Forge {
    pub fn catalog_status(&self, ui: &mut Ui) {
        let busy = self.job.is_some();
        let target = self
            .current()
            .map(|p| format!("Perfil · {}", p.name))
            .unwrap_or("Novo perfil · Meus mods".into());
        ui.horizontal(|ui| {
            if busy {
                ui.spinner();
            }
            let msg = if busy {
                let rows = self.ctl.rows.lock().unwrap();
                if rows.is_empty() {
                    "Consultando o catálogo…".into()
                } else {
                    format!(
                        "Verificando mods · {} de {}",
                        rows.iter()
                            .filter(|r| r.status == "Verificado" || r.status == "Reutilizado")
                            .count(),
                        rows.len()
                    )
                }
            } else if self.note.is_empty() {
                "Dependências automáticas · Mods podem executar código".into()
            } else {
                self.note.clone()
            };
            let color = if !busy
                && !self.note.is_empty()
                && (self.err
                    || self
                        .ctl
                        .rows
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|r| r.declared_for.is_some()))
            {
                COPPER
            } else {
                MINT
            };
            ui.add(
                Label::new(
                    RichText::new(format!("{target}    ·    {msg}"))
                        .size(14.)
                        .color(color),
                )
                .truncate(),
            )
            .on_hover_text(msg);
        });
    }
    pub fn add_from_catalog(&mut self, mut item: Mod, extras: Vec<Mod>) {
        if self.job.is_some() {
            return;
        }
        let mut p = self.current().cloned().unwrap_or_else(|| Pack {
            name: "Meus mods".into(),
            game: self.s.game.clone(),
            version: "1.0.0".into(),
            ..Default::default()
        });
        item.disabled = false;
        if let Some(old) = p.mods.iter_mut().find(|m| m.id == item.id) {
            if item.version.is_empty()
                || (item.version == old.version && item.release == old.release)
            {
                old.disabled = false;
            } else {
                *old = item;
            }
        } else {
            p.mods.push(item)
        }
        for extra in extras {
            if let Some(old) = p.mods.iter_mut().find(|m| m.id == extra.id) {
                old.disabled = false;
            } else {
                p.mods.push(extra)
            }
        }
        if self.current().is_some_and(|old| old.mods == p.mods) {
            self.notify("Os mods selecionados já estão ativos.", false);
            return;
        }
        self.run(Task::Install {
            pack: Box::new(p),
            target: self.s.active.clone(),
            play: false,
            local: None,
            catalog: true,
        });
    }

    pub fn show_mod(&mut self, data: Value, review: bool) {
        let version = choose_install(&data, &Mod::default(), &self.s.game)
            .ok()
            .and_then(|r| {
                data["mod"]["releases"]
                    .as_array()?
                    .iter()
                    .position(|x| x["releaseid"] == r["releaseid"])
            })
            .unwrap_or(0);
        let mut d = Details {
            data,
            main: None,
            error: String::new(),
            extras: vec![],
            unavailable: vec![],
            checking: None,
            worker: None,
            photo: 0,
            review,
            more: false,
            version,
        };
        self.check_version(&mut d);
        self.detail = Some(d);
    }
    fn check_version(&self, d: &mut Details) {
        if let Some(job) = d.worker.take() {
            job.abort()
        }
        d.main = None;
        d.checking = None;
        d.error.clear();
        d.extras.clear();
        d.unavailable.clear();
        let r = d.data["mod"]["releases"][d.version].clone();
        let request = release(&r);
        if (!compatible(&r, &self.s.game) && earlier_game(&r, &self.s.game).is_none())
            || !id_ok(&request.id)
            || request.release == 0
        {
            d.error = format!("Nenhum ZIP compatível com Vintage Story {}.", self.s.game);
            return;
        }
        let installed = self
            .current()
            .and_then(|p| p.mods.iter().find(|m| m.id == request.id))
            .cloned();
        let dir =
            dir(&self.engine.root, &self.s.active).unwrap_or_else(|_| self.engine.root.clone());
        let (tx, rx) = channel();
        let api = self.engine.api.clone();
        let ctx = self.ctx.clone();
        let game = self.s.game.clone();
        d.checking = Some(rx);
        d.worker = Some(
            self.rt
                .spawn(async move {
                    let result = api.preview(&r, &game, installed, &dir).await;
                    let _ = tx.send(Check::Inspected(result));
                    ctx.request_repaint();
                })
                .abort_handle(),
        );
    }

    fn poll_details(&self, d: &mut Details) {
        if self.catalog.is_empty() && self.job.is_some() {
            return;
        }
        let Some(rx) = &d.checking else { return };
        let mut next = None;
        loop {
            match rx.try_recv() {
                Ok(Check::Inspected(Ok((item, integrations)))) => {
                    let candidates = suggestions(
                        &self.catalog,
                        &item,
                        field(&d.data["mod"], "text"),
                        &integrations,
                    );
                    d.main = Some(item);
                    if !candidates.is_empty() {
                        next = Some(candidates)
                    }
                    break;
                }
                Ok(Check::Inspected(Err(e))) => {
                    d.error = format!("{e:#}");
                    break;
                }
                Ok(Check::Extra(extra)) => d.extras.push(extra),
                Ok(Check::Unavailable(id)) => d.unavailable.push(id),
                Err(TryRecvError::Empty) => {
                    self.ctx.request_repaint_after(Duration::from_millis(140));
                    return;
                }
                Err(TryRecvError::Disconnected) => break,
            }
        }
        d.checking = None;
        if let Some(candidates) = next {
            let (tx, rx) = channel();
            let api = self.engine.api.clone();
            let game = self.s.game.clone();
            let ctx = self.ctx.clone();
            d.checking = Some(rx);
            d.worker = Some(
                self.rt
                    .spawn(async move {
                        for (id, source) in candidates {
                            let response = api.api(&format!("mod/{id}"), false).await;
                            let item = response.ok().and_then(|v| {
                                let requested = Mod {
                                    id: id.clone(),
                                    ..Default::default()
                                };
                                let mut item = release(choose_install(&v, &requested, &game).ok()?);
                                item.name = field(&v["mod"], "name").to_string();
                                Some(item)
                            });
                            let msg = match item {
                                Some(item) => Check::Extra(Extra {
                                    selected: !item.name.to_lowercase().contains("translation"),
                                    item,
                                    source,
                                }),
                                None => Check::Unavailable(id),
                            };
                            if tx.send(msg).is_err() {
                                break;
                            }
                            ctx.request_repaint();
                        }
                    })
                    .abort_handle(),
            );
        }
    }
    pub fn mod_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.detail.take() else {
            return;
        };
        self.poll_details(&mut d);
        let mut close = false;
        let mut install = None;
        let mut version = d.version;
        let modal = Modal::new(Id::new("mod_db_detail")).frame(panel().inner_margin(19));
        let res=modal.show(ctx,|ui|{
            let w=(ctx.screen_rect().width()-84.).min(800.);
            ui.set_width(w);
            let m=&d.data["mod"];
            ui.horizontal(|ui|{
                ui.allocate_ui_with_layout(vec2(w-95.,32.),Layout::top_down(Align::Min),|ui|{
                    ui.set_width(w-95.);
                    ui.add(Label::new(RichText::new(field(m,"name")).size(22.).strong()).truncate());
                    sub(ui,format!("{}  ·  {} downloads",field(m,"author"),m["downloads"]));
                });
                close=ui.button("Fechar").clicked();
            });
            self.catalog_status(ui);
            ui.separator();
            let active=self.list.iter().find(|(key,_)|key==&self.s.active).map(|(_,p)|p);
            let existing=|id:&str| active.as_ref().and_then(|p|p.mods.iter().find(|m|m.id==id));
            let images: Vec<_> = std::iter::once(field(m,"logofile")).chain(m["screenshots"].as_array().into_iter().flatten().map(|v|field(v,"mainfile"))).filter(|u|!u.is_empty()).collect();
            let max_h=(ctx.screen_rect().height()-265.).min(555.);
            ScrollArea::vertical().id_salt(("mod_details",m["modid"].as_u64())).max_height(max_h).auto_shrink([false,true]).show(ui,|ui|{
                ui.horizontal_top(|ui|{
                    if !images.is_empty() {
                        let width=(w*0.39).floor();
                        ui.vertical(|ui|{
                            ui.set_width(width);
                            let url=images[d.photo];
                            if self.pictures.paint(ui,&self.engine.api,&self.rt,url,vec2(width,width*0.61),field(m,"name")).on_hover_text("Próxima imagem").clicked(){
                                d.photo=(d.photo+1)%images.len()
                            }
                            if images.len()>1 {
                                ui.horizontal(|ui|{
                                    if ui.button("‹").clicked(){d.photo=(d.photo+images.len()-1)%images.len();}
                                    sub(ui,format!("Imagem {} de {}",d.photo+1,images.len()));
                                    if ui.button("›").clicked(){d.photo=(d.photo+1)%images.len();}
                                });
                            }
                        });
                    }
                    ui.vertical(|ui|{
                        ui.set_width(ui.available_width());
                        let r=&m["releases"][d.version];
                        let older=earlier_game(r,&self.s.game);
                        if let Some(tag)=&older { ui.colored_label(COPPER,format!("Mod {} publicado para Vintage Story {tag}. Seu jogo é {}.",field(r,"modversion"),self.s.game)); }
                        if compatible(r,&self.s.game) || older.is_some() {
                            ComboBox::from_id_salt("release").selected_text(format!("Versão {}   ·   VS {}",field(r,"modversion"),older.map(|v|v.to_string()).unwrap_or_else(||self.s.game.clone()))).show_ui(ui,|ui|{
                                for (i,row) in m["releases"].as_array().into_iter().flatten().enumerate() {
                                    if (compatible(row,&self.s.game) || earlier_game(row,&self.s.game).is_some()) && release(row).release>0 {
                                        ui.selectable_value(&mut version,i,format!("{}   ·   {}",field(row,"modversion"),field(row,"created")));
                                    }
                                }
                            });
                        }
                        cap(ui,"DEPENDÊNCIAS OBRIGATÓRIAS");
                        if !d.error.is_empty(){
                            ui.colored_label(COPPER,&d.error);
                        }else if let Some(main)=&d.main {
                            let mut count=0;
                            for (id,min) in main.deps.iter().filter(|(id,_)|!core(id)) {
                                count+=1;
                                let (status,color)=match existing(id) {
                                    Some(x) if !meets(&x.version,min)=>(format!("atualize a versão {}",x.version),COPPER),
                                    Some(x) if x.disabled=>("será reativada".into(),MINT),
                                    Some(x)=>(format!("já instalada · {}",x.version),MINT),
                                    None=>("será adicionada".into(),SOFT),
                                };
                                let req=if min.is_empty()||min=="*" {String::new()} else {format!(" ≥ {min}")};
                                ui.colored_label(color,format!("{id}{req}  ·  {status}"));
                            }
                            if count==0 {sub(ui,"Nenhuma além do jogo.")}
                        }else{ui.horizontal(|ui|{ui.spinner();sub(ui,"Lendo o ZIP da versão selecionada…");});}
                        cap(ui,"MODS COMPLEMENTARES");
                        if d.checking.is_some(){sub(ui,"Verificando complementos compatíveis…");}
                        else if d.extras.is_empty(){sub(ui,if d.error.is_empty() {"Nenhum complemento compatível identificado."}else{"Não foi possível verificar esta versão."});}
                        for extra in &mut d.extras {
                            let e=&extra.item;
                            let old=existing(&e.id);
                            let installed=old.is_some_and(|x|!x.disabled);
                            let status=if installed {"já adicionado"} else if old.is_some() {"reativar"} else {&e.version};
                            ui.add_enabled(!installed,Checkbox::new(&mut extra.selected,format!("{}   ·   {status}",e.name))).on_hover_text(format!("{} · {}",extra.source,e.id));
                            if let Some(old)=old {
                                for dep in old.deps.keys().filter(|id|!core(id)) {
                                    if let Some(found)=existing(dep) {
                                        let state=if found.disabled {"desativada"}else{"instalada"};
                                        sub(ui,format!("   {dep}  {}  ·  {state}",found.version));
                                    }
                                }
                            }
                        }
                        if !d.unavailable.is_empty(){
                            ui.label(RichText::new(format!("{} sem versão confirmada",d.unavailable.len())).color(SOFT)).on_hover_text(d.unavailable.join(", "));
                        }
                    });
                });
                if !d.extras.is_empty(){
                    sub(ui,"Os complementos incluem suas próprias dependências. Se faltar uma versão exata, o Forge avisa antes de instalar uma versão anterior.");
                }
                if d.more {
                    ui.separator();
                    title(ui,"Descrição do autor");
                    ui.label(crate::plain(field(m,"text")));
                    cap(ui,"HISTÓRICO DE VERSÕES");
                    for (i,row) in m["releases"].as_array().into_iter().flatten().enumerate(){
                        ui.push_id(i,|ui|{
                            let label=if compatible(row,&self.s.game) {"Compatível"} else {"Outra versão ou formato"};
                            ui.collapsing(format!("{}  ·  {}  ·  {label}",field(row,"modversion"),field(row,"created")),|ui|{
                                sub(ui,row["tags"].to_string());
                                ui.label(crate::plain(field(row,"changelog")));
                            });
                        });
                    }
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui|{
                if ui.button(if d.more {"Ver menos"} else {"Ver mais"}).clicked(){d.more = !d.more;}
                let free=self.job.is_none()&&d.main.is_some()&&version==d.version;
                let old=d.main.as_ref().and_then(|main|existing(&main.id));
                let same=old.zip(d.main.as_ref()).is_some_and(|(x,y)|x.sha256==y.sha256 && !x.disabled);
                let label=if same {"Adicionado"}else if old.is_some_and(|x|x.disabled) {"Ativar"}else if old.is_some() {"Trocar versão"}else{"+ Adicionar"};
                if ui.add_enabled(free&&!same,Button::new(label).fill(GREEN)).on_hover_text("Inclui as dependências obrigatórias").clicked(){
                    install=Some(vec![]);
                }
                let selected: Vec<_> = d.extras.iter().filter(|x| x.selected && existing(&x.item.id).is_none_or(|m|m.disabled)).map(|x|x.item.clone()).collect();
                let mut extras=Button::new(format!("+ Adicionar com complementos ({})",selected.len()));
                if d.review {extras=extras.fill(GREEN);}
                if ui.add_enabled(free&&!selected.is_empty()&&d.checking.is_none(),extras).clicked(){install=Some(selected);}
            });
        });
        if let Some(extras) = install
            && let Some(item) = &d.main
        {
            self.add_from_catalog(item.clone(), extras);
        }
        if !close && !res.should_close() {
            if version != d.version {
                d.version = version;
                self.check_version(&mut d);
            }
            self.detail = Some(d);
        }
    }
}
