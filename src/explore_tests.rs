use super::*;
use serde_json::json;

fn app(root: &std::path::Path) -> Result<Forge> {
    let ctx = Context::default();
    let engine = Arc::new(Engine {
        root: root.to_owned(),
        api: Api::new(root)?,
    });
    let s = Settings {
        game: "1.22.7".into(),
        exe: Default::default(),
        data: root.join("original"),
        ..Default::default()
    };
    let mut app = Forge::new(&ctx, engine, tokio::runtime::Runtime::new()?, s, vec![]);
    app.page = 3;
    app.filter = "Teste".into();
    app.offset = 15;
    app.category = "Crafting".into();
    Ok(app)
}
fn frame(app: &mut Forge, events: Vec<Event>) -> FullOutput {
    let ctx = app.ctx.clone();
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(790., 570.))),
            events,
            ..Default::default()
        },
        |ctx| app.draw(ctx),
    )
}
fn wait(app: &mut Forge) {
    for _ in 0..1200 {
        frame(app, vec![]);
        if app.job.is_none() && app.detail.as_ref().is_none_or(|d| d.checking.is_none()) {
            assert!(!app.err, "{}", app.note);
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("Operação demorou demais");
}
fn click(app: &mut Forge, text: &str) {
    for _ in 0..3 {
        frame(app, vec![]);
    }
    let out = frame(app, vec![]);
    let pos = out
        .shapes
        .iter()
        .rev()
        .find_map(|s| match &s.shape {
            Shape::Text(t)
                if t.galley.text() == text || t.galley.text().starts_with(&format!("{text} (")) =>
            {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Botão ausente: {text}"));
    assert!(
        pos.x < 790. && pos.y < 570.,
        "{text} fora da janela {pos:?}"
    );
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
    wait(app);
}
fn cached(app: &Forge, id: &str, n: u64, deps: Value) -> Result<Mod> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    w.start_file("modinfo.json", zip::write::SimpleFileOptions::default())?;
    w.write_all(
        json!({"modid":id,"version":"1.0.0","dependencies":deps})
            .to_string()
            .as_bytes(),
    )?;
    if id == "mainmod" {
        w.start_file(
            "assets/mainmod/compatibility/addon/lang/en.json",
            zip::write::SimpleFileOptions::default(),
        )?;
        w.write_all(b"{}")?;
    }
    let bytes = w.finish()?.into_inner();
    let mut m = inspect(&bytes)?;
    m.release = n;
    let cache = &app.engine.api.cache;
    fs::write(cache.join(format!("{}.zip", m.sha256)), bytes)?;
    save(&cache.join(format!("release-{n}.json")), &m)?;
    let v = json!({"mod":{"modid":n,"name":id,"releases":[{"releaseid":n,"modidstr":id,"filename":"test.zip","modversion":"1.0.0","tags":["1.22.7"]}]}});
    save(&cache.join(format!("mod_{id}.json")), &v)?;
    save(&cache.join(format!("mod_{n}.json")), &v)?;
    Ok(m)
}
#[test]
fn add_twice_in_place_with_shared_dependencies() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = app(temp.path())?;
    let mut shared = cached(&a, "shared", 1, json!({"base":"1.0"}))?;
    let mut base = cached(&a, "base", 2, json!({}))?;
    let _main = cached(&a, "mainmod", 3, json!({"shared":"1.0"}))?;
    let addon = cached(&a, "addon", 4, json!({"shared":"1.0"}))?;
    shared.disabled = true;
    base.disabled = true;
    a.add_from_catalog(cached(&a, "initial", 5, json!({}))?, vec![shared, base]);
    wait(&mut a);
    a.catalog = vec![
        json!({"modid":3,"name":"Teste","tags":["Crafting"],"modidstrs":["mainmod"],"downloads":1});
        26
    ];
    a.catalog
        .push(json!({"modid":4,"name":"Addon","modidstrs":["addon"]}));
    click(&mut a, "Ver mais");
    let d = a.detail.as_mut().unwrap();
    assert!(d.main.as_ref().unwrap().deps.contains_key("shared"));
    assert_eq!(d.extras.len(), 1);
    assert_eq!(d.extras[0].item.id, "addon");
    d.extras[0].item = addon;
    click(&mut a, "+ Adicionar");
    assert!(a.detail.is_some());
    assert_eq!(a.current().unwrap().mods.len(), 4);
    assert!(a.current().unwrap().mods.iter().all(|m| !m.disabled));
    click(&mut a, "+ Adicionar com complementos");
    let p = a.current().unwrap();
    assert_eq!(p.mods.len(), 5);
    assert_eq!(p.mods.iter().filter(|m| m.id == "shared").count(), 1);
    assert!(p.mods.iter().any(|m| m.id == "addon"));
    check_files(&dir(temp.path(), &a.s.active)?, p)?;
    assert!(a.detail.is_some());
    click(&mut a, "Fechar");
    assert!(a.detail.is_none());
    assert_eq!(
        (a.page, a.offset, a.filter.as_str(), a.category.as_str()),
        (3, 15, "Teste", "Crafting")
    );
    let before = a.current().unwrap().clone();
    a.add_from_catalog(cached(&a, "too_new", 6, json!({"shared":"8.0"}))?, vec![]);
    for _ in 0..500 {
        frame(&mut a, vec![]);
        if a.job.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(a.err && a.note.contains("shared"), "{}", a.note);
    assert_eq!(profiles(temp.path())[0].1, before);
    check_files(&dir(temp.path(), &a.s.active)?, &before)?;
    assert_eq!((a.page, a.offset), (3, 15));
    Ok(())
}

#[test]
fn optional_links_are_scoped_and_deduplicated() {
    let cat = vec![
        json!({"urlalias":"alias","modidstrs":["optional"],"assetid":19}),
        json!({"urlalias":"corelib","modidstrs":["corelib"]}),
        json!({"urlalias":"wrong","modidstrs":["wrong"]}),
    ];
    let main = Mod {
        id: "main".into(),
        deps: [("corelib".into(), "".into())].into(),
        ..Default::default()
    };
    let html = r#"<p>Recommended: <a href="https://mods.vintagestory.at/alias">A</a> <a href="https://mods.vintagestory.at/show/mod/19">A</a> <a href="https://mods.vintagestory.at/corelib">B</a> <a href="https://example.org/wrong">external</a></p><p>Incompatible with <a href="https://mods.vintagestory.at/wrong">C</a></p>"#;
    assert_eq!(
        suggestions(&cat, &main, html, &["optional".into()]),
        vec![("optional".into(), "Descrição do autor")]
    );
}

#[test]
#[ignore = "Testa a seleção completa de complementos de BetterRuins em perfil temporário"]
fn live_betterruins_extras() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = app(temp.path())?;
    a.filter = "BetterRuins".into();
    a.offset = 0;
    a.category.clear();
    a.run(Task::Catalog);
    wait(&mut a);
    a.run(Task::Detail("betterruins".into(), true));
    wait(&mut a);
    let d = a.detail.as_ref().unwrap();
    println!(
        "Extras selecionados: {:?}",
        d.extras
            .iter()
            .filter(|x| x.selected)
            .map(|x| &x.item.id)
            .collect::<Vec<_>>()
    );
    click(&mut a, "+ Adicionar");
    assert_eq!(a.current().unwrap().mods.len(), 1);
    click(&mut a, "+ Adicionar com complementos");
    let p = a.current().unwrap();
    println!(
        "Resultado: {:?}",
        p.mods
            .iter()
            .map(|m| (&m.id, &m.version))
            .collect::<Vec<_>>()
    );
    println!("{}", a.note);
    assert_eq!(p.mods.iter().filter(|m| m.id == "vsimgui").count(), 1);
    assert!(p.mods.iter().any(|m| m.id == "configlib"));
    assert!(p.missing_dependencies().is_empty());
    p.validate(&a.s.game, true)?;
    check_files(&dir(temp.path(), &a.s.active)?, p)?;
    assert!(a.detail.is_some() && a.page == 3);
    Ok(())
}

#[test]
#[ignore = "Consulta o catálogo oficial e instala em pasta temporária"]
fn live_explore() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = app(temp.path())?;
    a.run(Task::Catalog);
    wait(&mut a);
    a.filter = "Medieval Architecture".into();
    a.category.clear();
    a.offset = 0;
    a.run(Task::Detail("medievalarchitecture".into(), false));
    wait(&mut a);
    let d = a.detail.as_ref().unwrap();
    let main = d.main.as_ref().unwrap();
    assert!(main.deps.contains_key("attributerenderinglibrary"));
    assert!(d.extras.iter().any(|x| x.item.id == "configlib"));
    println!(
        "{}: {:?}, extras {:?}",
        main.id,
        main.deps,
        d.extras.iter().map(|e| &e.item.id).collect::<Vec<_>>()
    );
    click(&mut a, "+ Adicionar");
    assert_eq!(a.current().unwrap().mods.len(), 2);
    assert!(a.detail.is_some());
    for extra in &mut a.detail.as_mut().unwrap().extras {
        extra.selected = extra.item.id == "configlib";
    }
    click(&mut a, "+ Adicionar com complementos");
    let p = a.current().unwrap();
    assert!(
        p.mods
            .iter()
            .any(|m| m.id == "configlib" && m.deps.contains_key("vsimgui"))
    );
    assert_eq!(
        p.mods
            .iter()
            .filter(|m| m.id == "vsimgui" && !m.disabled)
            .count(),
        1
    );
    assert!(
        a.ctl
            .rows
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.name == "vsimgui"
                && r.required_by.contains("configlib")
                && r.status == "Verificado")
    );
    println!("Config Lib + ImGui · {}", a.note);
    check_files(&dir(temp.path(), &a.s.active)?, p)?;
    click(&mut a, "Fechar");
    a.filter = "Carry On".into();
    a.run(Task::Detail("carryon".into(), true));
    wait(&mut a);
    let d = a.detail.as_mut().unwrap();
    for x in &mut d.extras {
        x.selected = x.item.id == "primitivesurvival";
    }
    assert!(d.extras.iter().any(|x| x.selected));
    click(&mut a, "+ Adicionar com complementos");
    let p = a.current().unwrap();
    println!(
        "Instalados: {:?}",
        p.mods.iter().map(|m| &m.id).collect::<Vec<_>>()
    );
    assert!(p.mods.iter().any(|m| m.id == "carryon"));
    assert!(p.mods.iter().any(|m| m.id == "primitivesurvival"));
    assert_eq!(p.mods.iter().filter(|m| m.id == "vsimgui").count(), 1);
    assert!(
        a.ctl
            .rows
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.name == "vsimgui" && r.status == "Reutilizado")
    );
    assert_eq!(a.page, 3);
    assert!(a.detail.is_some());
    assert_eq!(a.filter, "Carry On");
    check_files(&dir(temp.path(), &a.s.active)?, p)?;
    click(&mut a, "Fechar");
    a.catalog.retain(|v| v["modidstrs"][0] == "foodshelves");
    a.filter = "foodshelves".into();
    click(&mut a, "+ Adicionar");
    assert!(
        a.current()
            .unwrap()
            .mods
            .iter()
            .any(|m| m.id == "foodshelves")
    );
    assert!(a.detail.is_none());
    assert_eq!(a.page, 3);
    assert_eq!(a.filter, "foodshelves");
    check_files(&dir(temp.path(), &a.s.active)?, a.current().unwrap())?;
    Ok(())
}

#[test]
fn mods_page_by_fifteen() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = app(temp.path())?;
    a.offset = 0;
    a.category.clear();
    a.filter.clear();
    a.catalog = (0..32)
        .map(|i| json!({"modid":i,"name":format!("Mod {i:02}"),"modidstrs":[format!("mod{i}")]}))
        .collect();
    let first_visible = |a: &mut Forge, name: &str| {
        assert!(
            frame(a, vec![])
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()==name))
        );
    };
    first_visible(&mut a, "Mod 00");
    click(&mut a, "Próxima");
    first_visible(&mut a, "Mod 15");
    click(&mut a, "Próxima");
    first_visible(&mut a, "Mod 30");
    click(&mut a, "Próxima");
    assert_eq!(a.offset, 30);
    click(&mut a, "Anterior");
    assert_eq!(a.offset, 15);
    click(&mut a, "Buscar por nome, autor ou ID");
    frame(&mut a, vec![Event::Text("Mod 31".into())]);
    assert_eq!(a.offset, 0);
    first_visible(&mut a, "Mod 31");
    Ok(())
}

#[test]
fn older_catalog_preview_requires_confirmation_before_install() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let a = app(temp.path())?;
    a.rt.block_on(async {
    let m=cached(&a,"legado",71,json!({}))?;
    let r=json!({"modidstr":"legado","modversion":"1.0.0","releaseid":71,"filename":"legado.zip","tags":["1.21.6"]});
    let (m,_)=a.engine.api.preview(&r,"1.22.7",Some(m),temp.path()).await?;
    assert_eq!(m.declared_for.as_deref(),Some("1.21.6"));
    let install=||Task::Install{pack:Box::new(Pack{name:"Antigos".into(),game:"1.22.7".into(),mods:vec![m.clone()],..Default::default()}),target:"123".into(),play:false,local:None,catalog:true};
    let settings=a.s.clone();
    let engine=a.engine.clone();

    let review=|accept:fn(&str)->bool| Progress{confirm_versions:Some(accept),..Default::default()};
    let denied=engine.clone().run(install(),settings.clone(),review(|message|{
        assert!(message.contains("legado 1.0.0") && message.contains("1.21.6") && message.contains("1.22.7"));
        false
    })).await;
    assert!(denied.is_err() && profiles(temp.path()).is_empty());
    engine.run(install(),settings,review(|_|true)).await?;
    assert_eq!(profiles(temp.path())[0].1.mods[0].id,"legado");
    Ok(())
    })
}
