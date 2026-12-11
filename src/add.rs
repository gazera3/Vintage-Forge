use super::*;
use vintage_forge::import::{Preview, combine, suggested};

#[derive(Default)]
pub(super) struct Dialog {
    visible: bool,
    merge: bool,
    reading: bool,
    data: Option<Preview>,
    index: usize,
    selected: Vec<bool>,
    search: String,
    code: String,
}
impl Dialog {
    pub fn open(&mut self, merge: bool) {
        *self = Self {
            visible: true,
            merge,
            ..Default::default()
        }
    }
    pub fn review(&mut self, data: Preview) {
        self.reading = false;
        self.visible = true;
        self.selected = suggested(&data.packs[0]);
        self.data = Some(data);
        self.index = 0;
    }
}
impl Forge {
    pub fn pick_modpacks(&mut self, merge: bool) {
        if let Some(files) = rfd::FileDialog::new()
            .set_title("Escolha o modpack ou vários mods")
            .add_filter("Modpacks e mods", &["zip", "json"])
            .pick_files()
        {
            self.scan_files(files, merge);
        }
    }
    fn scan_files(&mut self, files: Vec<PathBuf>, merge: bool) {
        if self.job.is_some() {
            self.notify("Aguarde a operação atual para importar os arquivos.", true);
            return;
        }
        self.adding.open(merge);
        self.adding.reading = true;
        self.run(Task::Scan(files));
    }
    pub fn add_dialog(&mut self, ctx: &Context) {
        let (hover, paths) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>(),
            )
        });
        if !paths.is_empty() {
            if self.edit.is_some() || self.adding.data.is_some() {
                self.notify(
                    "Termine a edição atual antes de importar outro modpack.",
                    true,
                );
            } else {
                self.scan_files(
                    paths,
                    if self.adding.visible {
                        self.adding.merge
                    } else {
                        self.page == 4 && self.current().is_some()
                    },
                );
            }
        }
        if self.adding.reading && self.job.is_none() {
            if self.adding.code.is_empty() {
                self.adding = Dialog::default();
            } else {
                self.adding.reading = false;
            }
        }
        if self.adding.visible {
            let res = Modal::new(Id::new("adicionar_modpack"))
                .frame(panel().inner_margin(22))
                .show(ctx, |ui| {
                    ui.set_width(508.);
                    if self.adding.reading {
                        if !self.adding.code.is_empty() {
                            ui.spinner();
                            title(ui, "Buscando modpack por UUID");
                            if ui.button("Cancelar").clicked() {
                                self.ctl.set(2);
                            }
                            return;
                        }
                        title(ui, "Verificando os arquivos");
                        let (done, label) = {
                            let rows = self.ctl.rows.lock().unwrap();
                            (
                                rows.iter().filter(|r| r.done > 0).count(),
                                rows.last().map(|r| r.name.clone()).unwrap_or_default(),
                            )
                        };
                        ui.horizontal(|ui| {
                            ui.spinner();
                            sub(ui, format!("{done} arquivo(s) verificado(s)"));
                        });
                        ui.label(label);
                        if ui.button("Cancelar leitura").clicked() {
                            self.ctl.set(2);
                        }
                    } else if let Some(mut data) = self.adding.data.take() {
                        if self.review_pack(ui, &mut data) {
                            self.adding.data = Some(data);
                        }
                    } else {
                        self.choose_source(ui);
                    }
                });
            if res.should_close() {
                if self.adding.reading {
                    self.ctl.set(2)
                } else {
                    self.dismiss()
                }
            }
        }
        if hover && self.job.is_none() && self.edit.is_none() && self.adding.data.is_none() {
            let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("soltar")));
            let rect = ctx.screen_rect();
            painter.rect_filled(rect, 0, Color32::from_black_alpha(210));
            painter.rect_stroke(
                rect.shrink(15.),
                15,
                Stroke::new(2_f32, MINT),
                StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Solte aqui para revisar o modpack",
                FontId::proportional(26.),
                LIGHT,
            );
        }
    }
    fn dismiss(&mut self) {
        if self.adding.data.is_some() {
            let _ = self.engine.api.trim(self.s.cache_mb);
        }
        self.adding = Dialog::default();
    }
    fn choose_source(&mut self, ui: &mut Ui) {
        title(ui, "Adicionar modpack");
        sub(
            ui,
            "Arraste os arquivos para a janela ou escolha uma das opções.",
        );
        ui.add_space(4.);
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.adding.code)
                    .hint_text("Cole o UUID do modpack")
                    .desired_width(w - 132.),
            );
            if ui
                .add_enabled(
                    !self.adding.code.trim().is_empty() && self.job.is_none(),
                    Button::new("Buscar por UUID"),
                )
                .clicked()
            {
                self.adding.reading = true;
                self.run(Task::SharedPack(self.adding.code.clone()));
            }
        });
        if self.err && !self.adding.code.is_empty() && !self.note.is_empty() {
            ui.colored_label(COPPER, &self.note);
        }
        if ui
            .add_sized(
                [w, 45.],
                Button::new(RichText::new("Escolher ZIPs ou manifesto JSON").strong()).fill(GREEN),
            )
            .clicked()
        {
            self.pick_modpacks(self.adding.merge);
        }
        ui.horizontal(|ui| {
            if ui
                .add_sized([(w - 10.) / 2., 40.], Button::new("Escolher pasta"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title("Pasta com os ZIPs de mods")
                    .pick_folder()
            {
                self.scan_files(vec![path], self.adding.merge);
            }
            if ui
                .add_enabled(
                    !self.orig.is_empty(),
                    Button::new(format!("Usar meus mods ({})", self.orig.len()))
                        .min_size(vec2((w - 10.) / 2., 40.)),
                )
                .clicked()
            {
                self.scan_files(vec![self.s.data.join("Mods")], self.adding.merge);
            }
        });
        sub(
            ui,
            "Pode selecionar vários mods de uma vez ou um ZIP que contenha outros ZIPs. Os arquivos originais ficam intactos.",
        );
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Ver os 8 pacotes prontos").clicked() {
                self.dismiss();
                self.go(1)
            }
            if ui.button("Criar do zero").clicked() {
                self.dismiss();
                self.go(2);
                self.edit = Some((
                    String::new(),
                    Pack {
                        name: "Meu modpack".into(),
                        game: self.s.game.clone(),
                        version: "1.0.0".into(),
                        ..Default::default()
                    },
                ));
            }
            if ui.button("Cancelar").clicked() {
                self.dismiss();
            }
        });
    }
    fn review_pack(&mut self, ui: &mut Ui, data: &mut Preview) -> bool {
        title(ui, "Revisar modpack");
        if data.packs.len() > 1 {
            let prev = self.adding.index;
            ComboBox::from_label("Pacote da coleção")
                .selected_text(&data.packs[prev].name)
                .show_ui(ui, |ui| {
                    for (i, p) in data.packs.iter().enumerate() {
                        ui.selectable_value(&mut self.adding.index, i, &p.name);
                    }
                });
            if prev != self.adding.index {
                self.adding.search.clear();
                self.adding.selected = suggested(&data.packs[self.adding.index]);
            }
        }
        let p = &mut data.packs[self.adding.index];
        let active = self.current().cloned();
        if let Some(existing) = &active {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.adding.merge, false, "Novo perfil");
                ui.selectable_value(
                    &mut self.adding.merge,
                    true,
                    format!("Adicionar a {}", existing.name),
                );
            });
        }
        let base = active.as_ref().filter(|_| self.adding.merge);
        if base.is_none() {
            ui.horizontal(|ui| {
                ui.label("Nome");
                ui.add(TextEdit::singleline(&mut p.name).desired_width(405.));
            });
        } else {
            sub(
                ui,
                "Mantém as configurações do perfil. As substituições terão backup.",
            );
        }
        let selected = &mut self.adding.selected;
        let count = selected.iter().filter(|b| **b).count();
        ui.horizontal(|ui| {
            cap(
                ui,
                format!("{count} de {} mods   ·   VS {}", p.mods.len(), p.game),
            );
            if ui.small_button("Todos").clicked() {
                *selected = suggested(p)
            }
            if ui.small_button("Limpar").clicked() {
                selected.fill(false)
            }
        });
        if p.mods.len() > 6 {
            ui.add(
                TextEdit::singleline(&mut self.adding.search)
                    .hint_text("Procurar na lista por nome ou ID")
                    .desired_width(f32::INFINITY),
            );
        }
        let search = self.adding.search.trim().to_lowercase();
        let height = (ui.ctx().screen_rect().height() - 438.).clamp(75., 260.);
        ScrollArea::vertical()
            .max_height(height)
            .id_salt(("modpack_preview", self.adding.index,&search))
            .show(ui, |ui| {
                for warning in &data.warnings {
                    ui.colored_label(COPPER, format!("Ignorado: {warning}"));
                }
                if suggested(p).contains(&false){
                    ui.colored_label(COPPER,"Há versões repetidas. Sugerimos a mais recente. Marque outra versão para trocar.");
                }
                for (i,m) in p.mods.iter().enumerate() {
                    if !search.is_empty()&&!m.id.contains(&search)&&!m.name.to_lowercase().contains(&search){continue}
                    let prev = base.and_then(|b| b.mods.iter().find(|x| x.id == m.id));
                    let status = match prev {
                        Some(x) if x.sha256 != m.sha256 => "  ·  substituir",
                        Some(_) => "  ·  já instalado",
                        _ if m.disabled => "  ·  desativado",
                        _ => "",
                    };
                    let name = if m.name.is_empty() { &m.id } else { &m.name };
                    if ui.checkbox(&mut selected[i], format!("{name}  {}{status}", m.version))
                        .on_hover_text(format!("{}  ·  {}", m.id, mb(m.size))).changed()&&selected[i]{
                        for (j,other) in p.mods.iter().enumerate(){if j!=i&&other.id==m.id{selected[j]=false}}
                    }
                }
            });
        let ready = combine(p, selected, base, &self.s.game);
        match &ready {
            Err(e) => {
                ui.colored_label(COPPER, e.to_string());
            }
            Ok(pack) => {
                let missing = pack.missing_dependencies();
                if !missing.is_empty() {
                    ui.colored_label(
                        MINT,
                        format!("Dependências a buscar no banco oficial ({})", missing.len()),
                    )
                    .on_hover_text(missing.into_iter().collect::<Vec<_>>().join(", "));
                }
            }
        }
        sub(
            ui,
            "Mods podem executar código. Confirme apenas se confiar na origem.",
        );
        let mut action = 0;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(ready.is_ok(), |ui| {
                if self.s.exe.is_file() && primary(ui, "Instalar e jogar") {
                    action = 3;
                }
                if primary(
                    ui,
                    if base.is_some() {
                        "Adicionar ao perfil"
                    } else {
                        "Adicionar à biblioteca"
                    },
                ) {
                    action = 1;
                }
            });
            if ui.button("Cancelar").clicked() {
                action = 2;
            }
        });
        if action == 0 {
            return true;
        }
        let key = if base.is_some() {
            self.s.active.clone()
        } else {
            String::new()
        };
        self.adding = Dialog::default();
        if matches!(action, 1 | 3)
            && let Ok(pack) = ready
        {
            self.install(pack, key, action == 3, None);
        } else {
            let _ = self.engine.api.trim(self.s.cache_mb);
        }
        false
    }
}

#[test]
fn click_add_originals_and_install_at_minimum_size() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().to_owned();
    let data = root.join("original");
    fs::create_dir_all(data.join("Mods"))?;
    for i in 0..10 {
        let file = fs::File::create(data.join(format!("Mods/test{i}.zip")))?;
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("modinfo.json", zip::write::SimpleFileOptions::default())?;
        write!(zip, r#"{{"modid":"test{i}","version":"1.0.0"}}"#)?;
        zip.finish()?;
    }
    let engine = Arc::new(Engine {
        api: Api::new(&root)?,
        root: root.clone(),
    });
    let ctx = Context::default();
    let s = Settings {
        game: "1.22.7".into(),
        data,
        exe: Default::default(),
        ..Default::default()
    };
    let mut app = Forge::new(&ctx, engine, tokio::runtime::Runtime::new()?, s, vec![]);
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(790., 570.));
    let frame = |app: &mut Forge, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        )
    };
    let click = |app: &mut Forge, label: &str| {
        for _ in 0..3 {
            frame(app, vec![]);
        }
        let out = frame(app, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().contains(label) => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Botão ausente: {label}. {}", app.note));
        assert!(rect.contains(pos), "Botão fora da janela: {label}");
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
        for _ in 0..500 {
            frame(app, vec![]);
            if app.job.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(app.job.is_none() && !app.err, "{}", app.note);
    };
    click(&mut app, "Adicionar modpack");
    click(&mut app, "Usar meus mods");
    assert_eq!(app.adding.selected.len(), 10);
    assert!(profiles(&root).is_empty());
    click(&mut app, "Adicionar à biblioteca");
    assert_eq!(app.current().unwrap().mods.len(), 10);
    assert_eq!(originals(&app.s.data).len(), 10);
    Ok(())
}

#[test]
fn drop_manifest_opens_review_without_installing() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().to_owned();
    let engine = Arc::new(Engine {
        api: Api::new(&root)?,
        root: root.clone(),
    });
    let ctx = Context::default();
    let s = Settings {
        game: "1.22.7".into(),
        ..Default::default()
    };
    let mut app = Forge::new(&ctx, engine, tokio::runtime::Runtime::new()?, s, vec![]);
    let input = RawInput {
        dropped_files: vec![DroppedFile {
            path: Some(PathBuf::from("packs.lock.json")),
            ..Default::default()
        }],
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.draw(ctx));
    for _ in 0..100 {
        let _ = ctx.run(RawInput::default(), |ctx| app.draw(ctx));
        if app.job.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(app.adding.visible, "{}", app.note);
    assert_eq!(app.adding.data.as_ref().unwrap().packs.len(), 8);
    assert_eq!(app.adding.selected, vec![true; 4]);
    app.dismiss();
    assert!(!app.adding.visible);
    assert!(profiles(&root).is_empty());
    Ok(())
}
