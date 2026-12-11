use super::*;
const MODS_PER_PAGE: usize = 15;

impl Forge {
    pub fn mods(&mut self, ui: &mut Ui) {
        if self.catalog.is_empty() {
            if self.job.is_none() && primary(ui, "Carregar catálogo") {
                self.run(Task::Catalog)
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    TextEdit::singleline(&mut self.filter)
                        .hint_text("Buscar por nome, autor ou ID")
                        .desired_width(240.),
                )
                .changed()
            {
                self.offset = 0
            }
            ComboBox::from_id_salt("categoria")
                .selected_text(if self.category.is_empty() {
                    "Categorias"
                } else {
                    &self.category
                })
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(&mut self.category, String::new(), "Todas")
                        .changed()
                    {
                        self.offset = 0
                    }
                    for tag in &self.tags {
                        if ui
                            .selectable_value(&mut self.category, tag.clone(), tag)
                            .changed()
                        {
                            self.offset = 0
                        }
                    }
                });
            if ui
                .selectable_value(&mut self.popular, false, "Downloads")
                .changed()
                || ui
                    .selectable_value(&mut self.popular, true, "Popularidade")
                    .changed()
            {
                let key = if self.popular {
                    "trendingpoints"
                } else {
                    "downloads"
                };
                self.catalog
                    .sort_by_key(|v| std::cmp::Reverse(v[key].as_i64().unwrap_or(0)));
                self.offset = 0;
            }
        });
        let query = self.filter.to_lowercase();
        let results: Vec<_> = self
            .catalog
            .iter()
            .filter(|m| {
                (self.category.is_empty()
                    || m["tags"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|t| t == &self.category)))
                    && (query.is_empty()
                        || field(m, "name").to_lowercase().contains(&query)
                        || field(m, "author").to_lowercase().contains(&query)
                        || m["modidstrs"].to_string().to_lowercase().contains(&query))
            })
            .collect();
        let mut action = None;
        let start = self.offset;
        ui.horizontal(|ui| {
            sub(
                ui,
                format!(
                    "{} resultados • Página {}",
                    results.len(),
                    start / MODS_PER_PAGE + 1
                ),
            );
            if ui.add_enabled(start > 0, Button::new("Anterior")).clicked() {
                self.offset = start.saturating_sub(MODS_PER_PAGE)
            }
            if ui
                .add_enabled(
                    start + MODS_PER_PAGE < results.len(),
                    Button::new("Próxima"),
                )
                .clicked()
            {
                self.offset += MODS_PER_PAGE
            }
        });
        let active = self
            .list
            .iter()
            .find(|(id, _)| id == &self.s.active)
            .map(|(_, p)| p);
        for m in results.into_iter().skip(start).take(MODS_PER_PAGE) {
            let item = self.pictures.card(
                ui,
                m,
                active,
                self.job.is_none(),
                &self.rt,
                &self.engine.api,
            );
            if item.is_some() {
                action = item;
            }
        }
        match action {
            Some(explore::Action::Open(key, extras)) => self.run(Task::Detail(key, extras)),
            Some(explore::Action::Add(m)) => self.add_from_catalog(m, vec![]),
            None => {}
        }
    }
    pub fn downloads(&mut self, ui: &mut Ui) {
        let rows = self.ctl.rows.lock().unwrap().clone();
        if rows.is_empty() {
            if self.job.is_some() {
                ui.spinner();
                sub(ui, "Preparando operação…")
            } else {
                sub(ui, "Nenhum download na fila.")
            }
            return;
        }
        let done: u64 = rows.iter().map(|r| r.done).sum();
        let total: u64 = rows.iter().map(|r| r.total).sum();
        let speed: f64 = if self.ctl.state() == 0 && self.job.is_some() {
            rows.iter().map(|r| r.speed).sum()
        } else {
            0.
        };
        let time = if speed > 0. && total > 0 && self.job.is_some() {
            format!(
                "{} s restantes",
                (total.saturating_sub(done) as f64 / speed).ceil() as u64
            )
        } else {
            "—".into()
        };
        title(
            ui,
            &format!(
                "{} de {}   ·   {}/s   ·   {time}",
                mb(done),
                mb(total),
                mb(speed as u64)
            ),
        );
        ui.add(
            ProgressBar::new(done as f32 / total.max(1) as f32)
                .fill(GREEN)
                .show_percentage(),
        );
        if self.job.is_some() {
            ui.horizontal(|ui| {
                let paused = self.ctl.state() == 1;
                if self.ctl.state() == 2 {
                    sub(ui, "Cancelando…")
                } else {
                    if ui
                        .button(if paused { "Retomar" } else { "Pausar" })
                        .clicked()
                    {
                        self.ctl.set(if paused { 0 } else { 1 })
                    }
                    if ui.button("Cancelar").clicked() {
                        self.ctl.set(2)
                    }
                }
            });
        }
        for row in rows {
            ui.separator();
            if !row.required_by.is_empty() {
                sub(ui, format!("Dependência de {}", row.required_by));
            }
            if let Some(version) = &row.declared_for {
                ui.colored_label(
                    COPPER,
                    format!(
                        "Publicado para {version}. Compatibilidade com {} não confirmada.",
                        self.s.game
                    ),
                );
            }
            ui.label(format!(
                "{}   ·   {}   ·   {} / {}",
                row.name,
                row.status,
                mb(row.done),
                mb(row.total)
            ));
            ui.add(ProgressBar::new(row.done as f32 / row.total.max(1) as f32).fill(GREEN));
        }
    }
    pub fn update_page(&mut self, ui: &mut Ui) {
        let Some(p) = self.current().cloned() else {
            self.need_profile(ui);
            return;
        };
        title(ui, &p.name);
        sub(
            ui,
            "Somente versões declaradas compatíveis. Você decide quais instalar. Atualizações podem incluir código executável.",
        );
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            if primary(ui, "Verificar atualizações") {
                self.run(Task::Updates)
            }
            if let Some(v) = self.updates.clone() {
                if v.is_empty() {
                    ui.label("Nenhuma atualização compatível encontrada.");
                }
                for m in v {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let old = p.mods.iter().find(|x| x.id == m.id).unwrap();
                        ui.label(format!("{}   {} para {}", m.name, old.version, m.version));
                        if ui.button("Atualizar").clicked() {
                            let mut q = p.clone();
                            q.mods.retain(|x| x.id != m.id);
                            q.mods.push(m);
                            self.install(q, self.s.active.clone(), false, None)
                        }
                    });
                }
            }
        });
    }
    pub fn backups(&mut self, ui: &mut Ui) {
        let Some(p) = self.current().cloned() else {
            self.need_profile(ui);
            return;
        };
        title(ui, &p.name);
        sub(
            ui,
            "As cópias incluem mods, manifesto e ModConfig. A restauração mantém seus mundos intactos.",
        );
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            if primary(ui, "Criar backup") {
                self.run(Task::Backup)
            }
            if let Ok(d) = dir(&self.engine.root, &self.s.active) {
                let base = d.join("backups");
                for key in folders(&base) {
                    if let Ok(b) = load::<Pack>(&base.join(&key).join("pack.json")) {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Restaurar").clicked() {
                                self.run(Task::Restore(key.clone()))
                            }
                            ui.label(format!(
                                "{}   ·   {} mods   ·   {}",
                                b.name,
                                b.mods.len(),
                                mb(b.bytes())
                            ));
                            sub(ui, &key);
                        });
                    }
                }
            }
        });
    }
    pub fn settings(&mut self, ui: &mut Ui) {
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                title(ui, "Instalação do jogo");
                sub(ui, self.s.exe.display().to_string());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Selecionar executável").clicked()
                        && let Some(path) = rfd::FileDialog::new().pick_file()
                    {
                        self.s.game = version(&path);
                        self.s.exe = path;
                    }
                    if ui.button("Detectar novamente").clicked() {
                        self.run(Task::Refresh)
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Versão");
                    ui.text_edit_singleline(&mut self.s.game);
                });
                sub(ui, format!("Dados originais: {}", self.s.data.display()));
                sub(ui, format!("Mods: {}", self.s.data.join("Mods").display()));
                if ui.button("Escolher pasta de dados").clicked()
                    && let Some(d) = rfd::FileDialog::new().pick_folder()
                {
                    self.s.data = d;
                    self.orig = originals(&self.s.data);
                }
            });
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                title(ui, "Downloads e inicialização");
                ui.add(Slider::new(&mut self.s.limit, 1..=6).text("downloads simultâneos"));
                ui.add(Slider::new(&mut self.s.cache_mb, 64..=4096).text("MiB de cache"));
                ui.checkbox(&mut self.s.exit, "Fechar o launcher ao iniciar o jogo");
                if primary(ui, "Salvar configurações") {
                    self.persist();
                    if let Err(e) = self.engine.api.trim(self.s.cache_mb) {
                        self.notify(e.to_string(), true)
                    } else {
                        self.notify("Preferências salvas.", false)
                    }
                }
            });
        });
        sub(
            ui,
            format!(
                "Banco SQLite · {}",
                self.engine.root.join(database::FILE).display()
            ),
        );
        if ui.button("Mostrar / ocultar log").clicked() {
            self.logs = !self.logs
        }
        if self.logs {
            for line in database::history(&self.engine.root).unwrap_or_else(|e| vec![e.to_string()])
            {
                ui.monospace(line);
            }
        }
    }
}
