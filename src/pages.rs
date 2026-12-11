use super::*;

fn side(m: &Mod) -> &'static str {
    match m.side.as_str() {
        "client" => "Cliente",
        "server" => "Servidor",
        _ => "Ambos",
    }
}
fn info(m: &Mod) -> String {
    format!(
        "{}  ·  {}  ·  {}{}",
        m.version,
        side(m),
        mb(m.size),
        if m.code {
            "  ·  código executável"
        } else {
            ""
        }
    )
}
impl Forge {
    pub fn home_page(&mut self, ui: &mut Ui) {
        let name = self.active_name();
        let count = self
            .current()
            .map(|p| p.mods.iter().filter(|m| !m.disabled).count())
            .unwrap_or(self.orig.len());
        let rect = cover(
            ui,
            self.art.as_ref().unwrap(),
            self.current().unwrap_or(&self.packs[7]),
            vec2(ui.available_width(), 210.),
        );
        let paint = ui.painter();
        let mut mesh = Mesh::default();
        for (pos, alpha) in [
            (rect.left_top(), 235),
            (rect.right_top(), 10),
            (rect.right_bottom(), 20),
            (rect.left_bottom(), 244),
        ] {
            mesh.colored_vertex(pos, Color32::from_rgba_unmultiplied(8, 21, 16, alpha));
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        paint.add(Shape::mesh(mesh));
        let a = rect.left_top() + vec2(26., 22.);
        paint.text(
            a,
            Align2::LEFT_TOP,
            "PERFIL ATIVO",
            FontId::proportional(12.),
            COPPER,
        );
        paint.text(
            a + vec2(0., 23.),
            Align2::LEFT_TOP,
            name.chars().take(30).collect::<String>(),
            FontId::proportional(31.),
            Color32::WHITE,
        );
        paint.text(
            a + vec2(0., 68.),
            Align2::LEFT_TOP,
            format!(
                "{count} mods   /   {}",
                if self.s.exe.is_file() {
                    "Jogo detectado"
                } else {
                    "Instalação pendente"
                }
            ),
            FontId::proportional(15.),
            LIGHT,
        );
        let btn = Rect::from_min_size(a + vec2(0., 114.), vec2(175., 48.));
        if ui
            .put(
                btn,
                Button::new(
                    RichText::new("▶   JOGAR")
                        .size(19.)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(GREEN)
                .corner_radius(8),
            )
            .clicked()
            && self.job.is_none()
        {
            if self.s.exe.is_file() {
                self.run(Task::Play)
            } else {
                self.go(8)
            }
        }
        if ui
            .put(
                Rect::from_min_size(btn.right_top() + vec2(12., 4.), vec2(124., 40.)),
                Button::new("Trocar perfil").fill(NAV),
            )
            .clicked()
        {
            self.go(2)
        }
        ui.add_space((rect.bottom() + 17. - ui.cursor().top()).max(0.));
        ui.horizontal(|ui| {
            title(ui, "Modpacks recomendados");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.link("Explorar todos").clicked() {
                    self.go(1)
                }
            });
        });
        self.cards(ui, &[0, 2, 4], true);
        ui.add_space(9.);
        ui.columns(2, |cols| {
            panel().show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                cap(ui, "JOGADOS RECENTEMENTE");
                let recent: Vec<_> = self
                    .s
                    .recent
                    .iter()
                    .filter_map(|id| {
                        self.list
                            .iter()
                            .find(|x| x.0 == *id)
                            .map(|x| (id.clone(), x.1.name.clone()))
                    })
                    .collect();
                if recent.is_empty() {
                    sub(ui, "Seus últimos perfis aparecerão aqui.")
                }
                for (id, n) in recent {
                    if ui.link(n).clicked() && self.job.is_none() {
                        self.active(id)
                    }
                }
            });
            panel().show(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                cap(ui, "ATUALIZAÇÕES");
                sub(
                    ui,
                    if self.current().is_none() {
                        "Ative um perfil para verificar os mods.".to_string()
                    } else {
                        self.updates
                            .as_ref()
                            .map(|v| format!("{} disponíveis", v.len()))
                            .unwrap_or("Ainda não verificadas.".into())
                    },
                );
                if ui.link("Gerenciar atualizações").clicked() {
                    self.go(6)
                }
            });
        });
    }
    fn cards(&mut self, ui: &mut Ui, ids: &[usize], short: bool) {
        let n = (ui.available_width() / 265.).floor().clamp(1., 3.) as usize;
        for group in ids.chunks(n) {
            ui.columns(n, |cols| {
                for (col, &i) in cols.iter_mut().zip(group) {
                    let p = self.packs[i].clone();
                    panel().inner_margin(10).show(col, |ui| {
                        let w = ui.available_width();
                        ui.set_width(w);
                        let r = banner(
                            ui,
                            self.art.as_ref().unwrap(),
                            i,
                            vec2(w, (w * 0.46).clamp(105., 160.)),
                        );
                        let clicked = ui
                            .interact(r, ui.id().with(("capa", i)), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked();
                        title(ui, &p.name);
                        sub(
                            ui,
                            format!(
                                "{} mods  ·  {}  ·  {}",
                                p.mods.len(),
                                p.difficulty,
                                mb(p.bytes())
                            ),
                        );
                        if !short {
                            ui.allocate_ui(vec2(w, 58.), |ui| {
                                ui.label(&p.description);
                            });
                            cap(ui, format!("{}   /   VS {}", p.weight, p.game));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(if short { "Ver pacote" } else { "Detalhes" })
                                .clicked()
                                || clicked
                            {
                                self.go(1);
                                self.servers.open = false;
                                self.selected = Some(i);
                            }
                            if !short && self.job.is_none() {
                                self.pack_action(ui, &p);
                            }
                            if self.job.is_none()
                                && !self.list.iter().any(|(_, existing)| existing == &p)
                                && ui
                                    .button(if short { "+ Adicionar" } else { "+" })
                                    .on_hover_text("Adicionar à biblioteca sem abrir o jogo")
                                    .clicked()
                            {
                                self.install(p.clone(), String::new(), false, None);
                            }
                        });
                    });
                }
            });
            ui.add_space(3.);
        }
    }
    fn pack_action(&mut self, ui: &mut Ui, p: &Pack) {
        if let Some((id, _)) = self.list.iter().find(|(_, other)| other == p) {
            if primary(ui, "Jogar") {
                self.active(id.clone());
                self.run(Task::Play);
            }
        } else if primary(ui, "Instalar e jogar") {
            self.install(p.clone(), String::new(), true, None);
        }
    }
    pub fn explore(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.servers.open, "Servidores")
                .clicked()
            {
                self.servers.open = true;
                self.selected = None
            }
            if ui
                .selectable_label(!self.servers.open, "Coleções do Forge")
                .clicked()
            {
                self.servers.open = false;
                self.servers.selected = None
            }
        });
        if self.servers.open && self.selected.is_none() {
            self.server_page(ui);
            return;
        }
        let Some(i) = self.selected else {
            sub(
                ui,
                "8 coleções para a versão 1.22.7   ·   Incluem código de terceiros. Instale apenas se confiar nos autores.",
            );
            self.cards(ui, &[0, 1, 2, 3, 4, 5, 6, 7], false);
            return;
        };
        let p = self.packs[i].clone();
        if ui.link("Todos os modpacks").clicked() {
            self.selected = None;
        }
        banner(
            ui,
            self.art.as_ref().unwrap(),
            i,
            vec2(ui.available_width(), 185.),
        );
        title(ui, &p.name);
        ui.label(&p.description);
        cap(
            ui,
            format!(
                "v{}   /   VS {}   /   {} mods   /   {}   /   {}   /   {}",
                p.version,
                p.game,
                p.mods.len(),
                mb(p.bytes()),
                p.difficulty,
                p.weight
            ),
        );
        ui.label(&p.world);
        sub(ui, &p.history);
        ui.colored_label(
            MINT,
            "Dependências e hashes verificados • Inicialização no servidor local testada",
        );
        sub(
            ui,
            "A sessão gráfica com jogador não foi validada. Os mods podem executar código de terceiros.",
        );
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                self.pack_action(ui, &p);
                if !self.list.iter().any(|(_, other)| other == &p)
                    && ui.button("Instalar sem abrir").clicked()
                {
                    self.install(p.clone(), String::new(), false, None)
                }
            });
        });
        for m in &p.mods {
            ui.separator();
            ui.label(&m.name);
            sub(ui, info(m));
            if m.deps.keys().any(|k| !core(k)) {
                sub(
                    ui,
                    format!(
                        "Requer {}",
                        m.deps
                            .iter()
                            .filter(|(k, _)| !core(k))
                            .map(|(id, v)| format!("{id} {v}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
            }
        }
    }
    pub fn library(&mut self, ui: &mut Ui) {
        if let Some((key, mut p)) = self.edit.take() {
            title(
                ui,
                if key.is_empty() {
                    "Criar perfil"
                } else {
                    "Editar perfil"
                },
            );
            ui.label("Nome");
            ui.text_edit_singleline(&mut p.name);
            ui.label("Descrição");
            ui.text_edit_multiline(&mut p.description);
            ui.label("Escolha uma capa");
            ui.horizontal_wrapped(|ui| {
                for i in 0..8 {
                    let r = banner(ui, self.art.as_ref().unwrap(), i, vec2(110., 60.));
                    if ui.interact(r, ui.id().with(i), Sense::click()).clicked() {
                        p.cover_image.clear();
                        p.cover = i
                    }
                    if p.cover_image.is_empty() && p.cover == i {
                        ui.painter().rect_stroke(
                            r,
                            7,
                            Stroke::new(3_f32, MINT),
                            StrokeKind::Inside,
                        );
                    }
                }
            });
            if ui.button("Escolher imagem do computador").clicked()
                && let Some(f) = rfd::FileDialog::new()
                    .add_filter("Capa", &["jpg", "jpeg", "webp", "png"])
                    .pick_file()
            {
                match cover_file(&f) {
                    Ok(data) => p.cover_image = data,
                    Err(e) => self.notify(e.to_string(), true),
                }
            }
            if !p.cover_image.is_empty() {
                cover(ui, self.art.as_ref().unwrap(), &p, vec2(240., 112.));
                sub(ui, "O manifesto incluirá uma miniatura desta imagem.");
            }
            if ui.button("Cancelar").clicked() {
                return;
            }
            if self.job.is_none() && !p.name.trim().is_empty() && primary(ui, "Salvar perfil") {
                self.install(p, key, false, None);
                return;
            }
            self.edit = Some((key, p));
            return;
        }
        ui.add_enabled_ui(self.job.is_none(), |ui| self.profiles_panel(ui));
    }
    fn profiles_panel(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if primary(ui, "+  Criar perfil") {
                self.edit = Some((
                    String::new(),
                    Pack {
                        game: self.s.game.clone(),
                        version: "1.0.0".into(),
                        ..Default::default()
                    },
                ));
            }
            if ui.button("Importar ZIP ou JSON").clicked() {
                self.pick_modpacks(false);
            }
            if ui.button("Importar por UUID").clicked() {
                self.adding.open(false);
            }
            if ui.button("Restaurar jogo original").clicked() {
                self.active(String::new());
                self.notify(
                    "Pasta original selecionada. Seus arquivos permanecem intactos.",
                    false,
                );
            }
        });
        sub(
            ui,
            "Cada perfil usa sua própria pasta de dados, inclusive para mundos. A troca vale para a próxima abertura.",
        );
        if self.list.is_empty() {
            ui.add_space(10.);
            title(ui, "Sua biblioteca está vazia");
            if ui.link("Explorar pacotes prontos").clicked() {
                self.go(1)
            }
        }
        for (key, p) in self.list.clone() {
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    cover(ui, self.art.as_ref().unwrap(), &p, vec2(138., 76.));
                    ui.vertical(|ui| {
                        if key == self.s.active {
                            cap(ui, "ATIVO")
                        }
                        title(ui, &p.name);
                        sub(
                            ui,
                            format!(
                                "VS {}  ·  {} mods  ·  {}",
                                p.game,
                                p.mods.len(),
                                mb(p.bytes())
                            ),
                        );
                    });
                });
                if !p.description.is_empty() {
                    ui.label(&p.description);
                }
                ui.horizontal_wrapped(|ui| {
                    if key != self.s.active {
                        if primary(ui, "Ativar") {
                            self.active(key.clone());
                        }
                        return;
                    }
                    if primary(ui, "Jogar") {
                        self.run(Task::Play)
                    }
                    if ui.button("Meus mods").clicked() {
                        self.go(4)
                    }
                    if ui.button("Editar").clicked() {
                        self.edit = Some((key.clone(), p.clone()));
                    }
                    if ui.button("Duplicar").clicked() {
                        self.run(Task::Duplicate)
                    }
                    if ui.button("Exportar JSON").clicked() {
                        self.export(&p)
                    }
                    if ui.button("Compartilhar").clicked() {
                        let previous = dir(&self.engine.root, &key)
                            .and_then(|d| load(&d.join("compartilhamento.json")))
                            .unwrap_or_default();
                        self.note.clear();
                        self.sharing = Some(ShareDialog {
                            last_code: previous,
                        });
                    }
                    if ui.button("Excluir").clicked() {
                        self.delete = true;
                    }
                });
                if key == self.s.active && self.delete {
                    ui.label("Remover da biblioteca e arquivar a pasta com seus mundos?");
                    ui.horizontal(|ui| {
                        if ui.button("Confirmar exclusão").clicked() {
                            self.run(Task::Archive);
                        }
                        if ui.button("Cancelar").clicked() {
                            self.delete = false;
                        }
                    });
                }
            });
        }
    }
    pub fn share_dialog(&mut self, ctx: &Context) {
        let Some(dialog) = self.sharing.take() else {
            return;
        };
        let mut closed = false;
        let res = Modal::new(Id::new("compartilhar_uuid")).frame(panel().inner_margin(22)).show(ctx, |ui| {
            ui.set_width(445.);
            title(ui, "Compartilhar modpack");
            if let Some(p) = self.current() {
                ui.strong(format!("{} · {} mods · VS {}", p.name, p.mods.len(), p.game));
                let local: Vec<_> = p.mods.iter().filter(|m| m.release == 0).map(|m| m.id.as_str()).collect();
                if !local.is_empty() {
                    ScrollArea::vertical().max_height(56.).show(ui, |ui| {
                        ui.label(format!("ZIPs locais incluídos: {}", local.join(", ")));
                    });
                }
            }
            if !dialog.last_code.is_empty() {
                ui.separator();
                ui.label("Último UUID publicado");
                ui.monospace(&dialog.last_code);
                if ui.button("Copiar UUID").clicked() {
                    ctx.copy_text(dialog.last_code.clone());
                    self.notify("UUID copiado.", false);
                }
            }
            ui.separator();
            ui.label("O ZIP inclui a lista de versões e os mods locais. O Forge baixa os demais mods da base oficial. Seus mundos ficam no seu PC.");
            if self.job.is_some() {
                ui.horizontal(|ui| { ui.spinner(); ui.label("Preparando modpack…"); });
            } else {
                if primary(ui, "Salvar ZIP para enviar") {
                    let name: String = self.active_name().chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).collect();
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title("Salvar modpack para enviar")
                        .add_filter("Modpack do Vintage Forge", &["zip"])
                        .set_file_name(format!("{}.zip", name.trim()))
                        .save_file()
                    {
                        self.run(Task::ExportZip(path));
                    }
                }
                ui.separator();
                ui.label("O UUID envia o ZIP ao Filebin por cerca de 7 dias. Quem tiver o código pode baixar o pacote.");
                ui.horizontal(|ui| {
                    if ui.button("Gerar e copiar UUID").clicked() {
                        self.run(Task::Publish);
                    }
                    closed = ui.button("Fechar").clicked();
                });
            }
            if !self.note.is_empty() {
                ui.colored_label(if self.err { COPPER } else { MINT }, &self.note);
            }
        });
        if self.job.is_some() || !(closed || res.should_close()) {
            self.sharing = Some(dialog);
        }
    }
    fn export(&mut self, p: &Pack) {
        let Some(f) = rfd::FileDialog::new()
            .add_filter("Manifesto", &["json"])
            .set_file_name("modpack.json")
            .save_file()
        else {
            return;
        };
        if f.extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
            || f.starts_with(&self.engine.root)
            || f.starts_with(&self.s.data)
        {
            self.notify(
                "Salve o JSON fora das pastas gerenciadas e dos dados do jogo.",
                true,
            );
            return;
        }
        match save(&f, p) {
            Ok(()) => self.notify(
                if p.mods.iter().any(|m| m.release == 0) {
                    "Manifesto exportado. Mods locais exigem o ZIP original no destino."
                } else {
                    "Manifesto exportado sem redistribuir os mods."
                },
                false,
            ),
            Err(e) => self.notify(e.to_string(), true),
        }
    }
    pub fn need_profile(&mut self, ui: &mut Ui) {
        sub(
            ui,
            "Crie ou ative um perfil para manter seus arquivos originais protegidos.",
        );
        if primary(ui, "Minha biblioteca") {
            self.go(2)
        }
    }
    pub fn mine(&mut self, ui: &mut Ui) {
        let Some(p) = self.current().cloned() else {
            self.need_profile(ui);
            title(ui, "Pasta original · somente leitura");
            sub(ui, self.s.data.join("Mods").display().to_string());
            for name in &self.orig {
                ui.label(name);
            }
            return;
        };
        title(ui, &p.name);
        sub(
            ui,
            "ZIPs podem conter código executável. Adicione somente arquivos de origem confiável.",
        );
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if primary(ui, "Explorar mods") {
                    self.go(3)
                }
                if ui.button("Adicionar um ou mais ZIPs").clicked() {
                    self.pick_modpacks(true);
                }
                if ui.button("Verificar integridade").clicked() {
                    self.run(Task::Verify)
                }
            });
            for (idx, m) in p.mods.iter().enumerate() {
                ui.separator();
                ui.label(format!(
                    "{}   ·   {}",
                    m.name,
                    if m.disabled { "Desativado" } else { "Ativo" }
                ));
                sub(ui, info(m));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(if m.disabled { "Ativar" } else { "Desativar" })
                        .clicked()
                    {
                        let mut new = p.clone();
                        new.mods[idx].disabled = !m.disabled;
                        self.install(new, self.s.active.clone(), false, None)
                    }
                    if ui.button("Remover").clicked() {
                        if p.mods
                            .iter()
                            .any(|x| !x.disabled && x.deps.contains_key(&m.id))
                        {
                            self.notify("Outro mod depende deste arquivo. Remova-o primeiro.", true)
                        } else {
                            let mut new = p.clone();
                            new.mods.remove(idx);
                            self.install(new, self.s.active.clone(), false, None)
                        }
                    }
                    if m.release > 0 && ui.link("Ver versões").clicked() {
                        self.page = 3;
                        self.run(Task::Detail(m.id.clone(), false));
                    }
                });
            }
        });
    }
}
