use super::*;
use vintage_forge::servers::{Server, server_id};

const PAGE_SIZE: usize = 10;

pub struct Catalog {
    page: usize,
    pub entries: std::collections::BTreeMap<u64, Server>,
    pub query: String,
    pub selected: Option<u64>,
    pub open: bool,
}
impl Catalog {
    pub fn load(root: &std::path::Path) -> Self {
        let seeds: Vec<Server> = serde_json::from_str(include_str!("../assets/server-packs.json"))
            .expect("Catálogo de servidores");
        let mut entries: std::collections::BTreeMap<_, _> =
            seeds.into_iter().map(|s| (s.id, s)).collect();
        if let Ok(files) = fs::read_dir(root.join("server-packs")) {
            for file in files.flatten() {
                if file.path().extension().is_some_and(|ext| ext == "json")
                    && let Ok(mut s) = load::<Server>(&file.path())
                {
                    if s.presentation.is_none() {
                        s.presentation =
                            entries.get(&s.id).and_then(|old| old.presentation.clone());
                    }
                    entries.insert(s.id, s);
                }
            }
        }
        Self {
            page: 0,
            entries,
            query: String::new(),
            selected: None,
            open: true,
        }
    }
}
impl Forge {
    pub fn server_page(&mut self, ui: &mut Ui) {
        if let Some(server) = self
            .servers
            .selected
            .and_then(|id| self.servers.entries.get(&id))
            .cloned()
        {
            if ui.link("Voltar aos servidores").clicked() {
                self.servers.selected = None;
                return;
            }
            title(ui, &server.name);
            if let Some(p) = &server.presentation {
                saved_cover(
                    ui,
                    &p.cover_image,
                    vec2(ui.available_width().min(480.), 180.),
                );
                if !p.description.is_empty() {
                    ui.label(&p.description);
                }
            }
            sub(
                ui,
                format!(
                    "Vintage Story {} · {} mods na lista pública",
                    server.game,
                    server.mods.len() + server.unavailable.len()
                ),
            );
            ui.hyperlink_to(
                "Página oficial do servidor",
                format!("https://servers.vintagestory.at/s/{}", server.id),
            );
            sub(
                ui,
                "O perfil usa as versões publicadas pelo servidor. As configurações do mundo são separadas.",
            );
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                if ui.button("Atualizar lista salva").clicked() {
                    self.run(Task::Server(server.id));
                }
                if !server.unavailable.is_empty() {
                    ui.colored_label(
                        COPPER,
                        format!(
                            "Arquivos sem publicação no Mod DB: {}",
                            server.unavailable.join(", ")
                        ),
                    );
                } else if server.game != self.s.game {
                    ui.label(format!("Este pacote requer Vintage Story {}.", server.game));
                } else if server.mods.len() > 400 {
                    ui.label("O pacote excede o limite de 400 mods por perfil.");
                } else if let Some((id, _)) = self.list.iter().find(|(_, p)| server.matches(p)) {
                    if primary(ui, "Jogar") {
                        self.active(id.clone());
                        self.run(Task::Play)
                    }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if primary(ui, "Instalar e jogar") {
                            self.install(server.pack(), String::new(), true, None)
                        }
                        if ui.button("Instalar sem abrir").clicked() {
                            self.install(server.pack(), String::new(), false, None)
                        }
                    });
                }
            });
            for (id, version) in server.mods {
                ui.label(format!("{id}   {version}"));
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    TextEdit::singleline(&mut self.servers.query)
                        .hint_text("Buscar nome ou colar link de servidor")
                        .desired_width(300.),
                )
                .changed()
            {
                self.servers.page = 0;
            }
            let id = server_id(&self.servers.query);
            if ui
                .add_enabled(
                    id.is_some() && self.job.is_none(),
                    Button::new("Salvar lista do servidor"),
                )
                .clicked()
                && let Some(id) = id
            {
                self.run(Task::Server(id))
            }
        });
        ui.hyperlink_to(
            "Encontrar outros servidores no diretório oficial",
            "https://servers.vintagestory.at/",
        );
        let query = self.servers.query.trim().to_lowercase();
        let mut items: Vec<_> = self
            .servers
            .entries
            .values()
            .filter(|s| s.name.to_lowercase().contains(&query) || Some(s.id) == server_id(&query))
            .collect();
        items.sort_by_key(|s| (!s.unavailable.is_empty(), s.name.to_lowercase()));
        if items.is_empty() {
            sub(ui, "Nenhum servidor encontrado.");
            return;
        }
        let pages = items.len().div_ceil(PAGE_SIZE);
        let page = &mut self.servers.page;
        *page = (*page).min(pages - 1);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(*page > 0, Button::new("Anterior")).clicked() {
                *page -= 1;
            }
            ui.label(format!(
                "Página {} de {pages} · {} servidores",
                *page + 1,
                items.len()
            ));
            if ui
                .add_enabled(*page + 1 < pages, Button::new("Próxima"))
                .clicked()
            {
                *page += 1;
            }
        });
        for s in items.into_iter().skip(*page * PAGE_SIZE).take(PAGE_SIZE) {
            ui.separator();
            ui.horizontal(|ui| {
                if let Some(p) = &s.presentation {
                    if let Some(r) = saved_cover(ui, &p.cover_image, vec2(110., 72.))
                        && ui.interact(r, ui.id().with(s.id), Sense::click()).clicked()
                    {
                        self.servers.selected = Some(s.id);
                    }
                }
                ui.vertical(|ui| {
                    if ui.link(&s.name).clicked() {
                        self.servers.selected = Some(s.id)
                    }
                    if let Some(p) = &s.presentation
                        && !p.description.is_empty()
                    {
                        ui.add(Label::new(&p.description).wrap().truncate());
                    }
                    sub(
                        ui,
                        format!(
                            "VS {} · {} mods{}",
                            s.game,
                            s.mods.len() + s.unavailable.len(),
                            if s.unavailable.is_empty() {
                                ""
                            } else {
                                " · contém arquivos sem link"
                            }
                        ),
                    );
                });
            });
        }
    }
}

#[test]
fn navigate_and_filter_server_pages() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let engine = Arc::new(Engine {
        api: Api::new(temp.path())?,
        root: temp.path().into(),
    });
    let ctx = Context::default();
    let mut app = Forge::new(
        &ctx,
        engine,
        tokio::runtime::Runtime::new()?,
        Settings::default(),
        vec![],
    );
    let frame = |app: &mut Forge, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1190., 2200.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.server_page(ui));
            },
        )
    };
    let labels = |app: &mut Forge| {
        frame(app, vec![])
            .shapes
            .into_iter()
            .filter_map(|shape| {
                if let Shape::Text(t) = shape.shape {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    let click = |app: &mut Forge, label: &str| {
        let pos = labels(app).into_iter().find(|(s, _)| s == label).unwrap().1;
        frame(app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                app,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    };
    let mut seen = Vec::new();
    let total = app.servers.entries.len();
    for page in 0..total.div_ceil(PAGE_SIZE) {
        assert_eq!(app.servers.page, page);
        let texts = labels(&mut app);
        let rows: Vec<_> = texts
            .iter()
            .filter(|(label, _)| app.servers.entries.values().any(|s| &s.name == label))
            .collect();
        assert_eq!(rows.len(), PAGE_SIZE.min(total - page * PAGE_SIZE));
        for (name, _) in rows {
            seen.push(name.clone());
        }
        click(&mut app, "Próxima");
    }
    seen.sort();
    let mut expected: Vec<_> = app
        .servers
        .entries
        .values()
        .map(|s| s.name.clone())
        .collect();
    expected.sort();
    assert_eq!(seen, expected);
    click(&mut app, "Anterior");
    assert_eq!(app.servers.page, total.div_ceil(PAGE_SIZE) - 2);
    click(&mut app, "Buscar nome ou colar link de servidor");
    frame(&mut app, vec![Event::Text("Scales".into())]);
    assert_eq!(app.servers.page, 0);
    assert!(
        labels(&mut app)
            .iter()
            .any(|(s, _)| s.contains("Página 1 de 1"))
    );
    Ok(())
}
