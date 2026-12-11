use crate::model::{Mod, Pack, core, id_ok};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Presentation {
    pub description: String,
    pub cover_image: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Server {
    #[serde(default)]
    pub presentation: Option<Presentation>,
    pub id: u64,
    pub name: String,
    pub game: String,
    pub mods: BTreeMap<String, String>,
    pub unavailable: Vec<String>,
}

pub fn server_id(input: &str) -> Option<u64> {
    let input = input.trim().trim_end_matches('/');
    input
        .strip_prefix("https://servers.vintagestory.at/s/")
        .unwrap_or(input)
        .parse()
        .ok()
        .filter(|id| *id > 0)
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Result<&'a str> {
    text.split_once(start)
        .and_then(|(_, rest)| rest.split_once(end))
        .map(|(value, _)| value)
        .context("Formato da página de servidor desconhecido")
}

pub fn thumbnail_url(html: &str) -> Option<&str> {
    between(html, "<img alt=\"Thumbnail\" src=\"", "\"")
        .ok()
        .or_else(|| between(html, "property=\"og:image\" content=\"", "\"").ok())
        .filter(|url| official_thumbnail(url))
}

pub fn official_thumbnail(url: &str) -> bool {
    url.strip_prefix("https://servers.vintagestory.at/files/")
        .and_then(|s| s.rsplit_once('.'))
        .is_some_and(|(key, ext)| {
            key.len() == 32
                && key.bytes().all(|b| b.is_ascii_hexdigit())
                && matches!(ext, "png" | "jpg" | "jpeg" | "webp")
        })
}
impl Server {
    pub fn parse(id: u64, html: &str) -> Result<Self> {
        let title = between(html, "<title>", "</title>")?.trim_end_matches(" - VS Server List");
        let name = html_escape::decode_html_entities(title)
            .chars()
            .take(120)
            .collect::<String>();
        let game = between(html, "Game Version:</span><span>", "</span>")?.to_owned();
        let count: usize = between(html, "Mod List (", ")")?.parse()?;
        ensure!(count > 0, "Servidor sem mods publicados");
        let list = between(html.split_once("Mod List (").unwrap().1, "<ul", "</ul>")?;
        let mut mods = BTreeMap::new();
        let mut unavailable = Vec::new();
        let mut seen = 0;
        for item in list.split("<li").skip(1) {
            let (attrs, item) = item.split_once('>').context("Registro de mod inválido")?;
            let item = item.split_once("</li>").context("Registro incompleto")?.0;
            let text = item
                .trim_end_matches("</a>")
                .rsplit('>')
                .next()
                .unwrap_or("");
            let text = html_escape::decode_html_entities(text);
            let (label, version) = text.rsplit_once('@').context("Mod sem versão publicada")?;
            let key = between(attrs, "title=\"", "\"")
                .unwrap_or(label)
                .to_lowercase();
            seen += 1;
            if core(&key) {
                continue;
            }
            if !item.contains("mods.vintagestory.at/show/mod/")
                || !id_ok(&key)
                || version.is_empty()
            {
                unavailable.push(text.into_owned());
            } else {
                ensure!(
                    mods.insert(key, version.to_owned()).is_none(),
                    "Mod duplicado"
                );
            }
        }
        ensure!(
            seen == count && !(mods.is_empty() && unavailable.is_empty()),
            "Lista de mods vazia ou incompleta"
        );
        let summary = between(html, "property=\"og:description\" content=\"", "\"").unwrap_or("");
        let description =
            if summary.trim().is_empty() || summary.trim() == "No summary provided yet." {
                crate::model::plain(
                    between(html, "<div class=\"text-section\">", "</div>").unwrap_or(""),
                )
            } else {
                html_escape::decode_html_entities(summary).into_owned()
            };
        Ok(Self {
            presentation: Some(Presentation {
                description: description.chars().take(1600).collect(),
                cover_image: String::new(),
            }),
            id,
            name,
            game,
            mods,
            unavailable,
        })
    }

    pub fn pack(&self) -> Pack {
        Pack {
            name: self
                .name
                .chars()
                .scan(0, |len, c| {
                    *len += c.len_utf8();
                    (*len <= 160).then_some(c)
                })
                .collect(),
            description: self
                .presentation
                .as_ref()
                .map(|p| p.description.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Mods publicados pelo servidor {}", self.name)),
            cover_image: self
                .presentation
                .as_ref()
                .map(|p| p.cover_image.clone())
                .unwrap_or_default(),
            game: self.game.clone(),
            history: format!("https://servers.vintagestory.at/s/{}", self.id),
            mods: self
                .mods
                .iter()
                .map(|(id, version)| Mod {
                    id: id.clone(),
                    version: version.clone(),
                    ..Mod::default()
                })
                .collect(),
            ..Pack::default()
        }
    }

    pub fn matches(&self, pack: &Pack) -> bool {
        pack.history == format!("https://servers.vintagestory.at/s/{}", self.id)
            && pack.game == self.game
            && self.mods.iter().all(|(id, v)| {
                pack.mods
                    .iter()
                    .any(|m| !m.disabled && &m.id == id && &m.version == v)
            })
    }
}
