use crate::{
    disk::{installed, safe},
    import::Preview,
    model::{Pack, digest, inspect, read_zip},
    net::Progress,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::{Client, Response, StatusCode, Url};
use serde::Deserialize;
use serde_json::Value;
use std::io::Write;
use std::{collections::BTreeMap, fs, path::Path, time::Duration};
use tempfile::NamedTempFile;
use zip::{ZipWriter, write::SimpleFileOptions};

const GISTS: &str = "https://api.github.com/gists";
const FILE: &str = "vintage-forge.json";
const LIMIT: usize = 8 * 1024 * 1024;
const ONLINE_LIMIT: usize = 64 * 1024 * 1024;
const BIN: &str = "https://filebin.net";
const ARCHIVE: &str = "modpack.zip";

#[derive(Deserialize)]
struct Bundle {
    format: u8,
    pack: Pack,
    local: BTreeMap<String, String>,
}

fn compact_id(code: &str) -> Result<String> {
    let s = code.trim();
    let valid = match s.len() {
        32 => s.bytes().all(|b| b.is_ascii_hexdigit()),
        36 => s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        }),
        _ => false,
    };
    ensure!(
        valid,
        "UUID inválido. Cole o código completo do Vintage Forge."
    );
    Ok(s.replace('-', "").to_ascii_lowercase())
}

fn display_code(id: &str) -> Result<String> {
    let s = compact_id(id)?;
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    ))
}

// UUIDv8. A marker distinguishes Filebin codes from older Gist IDs.
// The rest commits to the exact archive, including its random ZIP comment.
fn archive_id(data: &[u8]) -> String {
    let mut id = digest(data)[..32].to_owned();
    id.replace_range(..4, "fb01");
    id.replace_range(12..13, "8");
    id.replace_range(16..17, "a");
    id
}

fn is_archive(id: &str) -> bool {
    id.starts_with("fb01") && id.as_bytes()[12] == b'8' && id.as_bytes()[16] == b'a'
}

fn archive(profile: &Path, pack: &Pack, target: &Path, limit: u64) -> Result<NamedTempFile> {
    pack.validate(&pack.game, true)?;
    let manifest = serde_json::to_vec(pack)?;
    ensure!(manifest.len() <= LIMIT, "Manifesto maior que 8 MiB.");
    let total = pack
        .mods
        .iter()
        .filter(|m| m.release == 0)
        .map(|m| m.size)
        .sum::<u64>()
        + manifest.len() as u64;
    ensure!(
        total <= limit,
        "Modpack grande demais para esta opção. O UUID aceita até 64 MiB e o ZIP até 4 GiB."
    );
    let mut temp = tempfile::Builder::new()
        .suffix(".zip")
        .tempfile_in(target)?;
    let mut zip = ZipWriter::new(temp.as_file_mut());
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|_| anyhow::anyhow!("Falha ao gerar o código do pacote"))?;
    zip.set_comment(digest(&salt));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("pack.json", options)?;
    zip.write_all(&manifest)?;
    for m in pack.mods.iter().filter(|m| m.release == 0) {
        let path = installed(profile, m);
        safe(path.parent().context("Pasta de mods inválida")?)?;
        safe(&path)?;
        let bytes = read_zip(&path).with_context(|| format!("ZIP local ausente: {}", m.id))?;
        let real = inspect(&bytes)?;
        ensure!(
            real.id == m.id
                && real.version == m.version
                && real.sha256 == m.sha256
                && real.size == m.size,
            "ZIP local alterado: {}",
            m.id
        );
        zip.start_file(format!("Mods/{}.zip", m.id), options)?;
        zip.write_all(&bytes)?;
    }
    let file = zip.finish()?;
    ensure!(
        file.metadata()?.len() <= limit,
        "O arquivo ultrapassou o limite de tamanho."
    );
    file.sync_all()?;
    Ok(temp)
}

pub fn export_zip(profile: &Path, pack: &Pack, dest: &Path) -> Result<()> {
    ensure!(
        dest.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")),
        "Escolha um arquivo .zip"
    );
    safe(dest)?;
    let parent = dest.parent().context("Destino inválido")?;
    let temp = archive(profile, pack, parent, 4 * 1024 * 1024 * 1024)?;
    temp.persist(dest)?;
    Ok(())
}

// Compatibility with codes shared by earlier versions.
fn decode(content: &[u8], cache: &Path) -> Result<Preview> {
    ensure!(
        content.len() <= LIMIT,
        "Pacote compartilhado maior que 8 MiB."
    );
    let Bundle {
        format,
        pack,
        mut local,
    } = serde_json::from_slice(content).context("Formato de modpack inválido")?;
    ensure!(format == 1, "Formato de compartilhamento desconhecido.");
    pack.validate(&pack.game, true)?;
    let mut verified = Vec::new();
    for m in pack.mods.iter().filter(|m| m.release == 0) {
        let data = local
            .remove(&m.id)
            .with_context(|| format!("Mod local ausente: {}", m.id))?;
        let bytes = STANDARD.decode(data)?;
        let real = inspect(&bytes)?;
        ensure!(
            real.sha256 == m.sha256
                && real.id == m.id
                && real.version == m.version
                && real.size == m.size,
            "ZIP divergente do manifesto: {}",
            m.id
        );
        verified.push((cache.join(format!("{}.zip", real.sha256)), bytes));
    }
    ensure!(
        local.is_empty(),
        "O pacote contém anexos fora do manifesto."
    );
    for (path, bytes) in verified {
        safe(&path)?;
        fs::write(path, bytes)?;
    }
    Ok(Preview {
        packs: vec![pack],
        warnings: vec![],
    })
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .user_agent("VintageForge")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(60))
        .build()?)
}

async fn body(mut res: Response, max: usize) -> Result<Vec<u8>> {
    match res.status() {
        StatusCode::NOT_FOUND | StatusCode::GONE => {
            bail!("Código expirado ou inexistente. Peça um novo UUID ou o ZIP.")
        }
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            bail!("O serviço limitou o acesso. Tente mais tarde ou use o ZIP.")
        }
        s if !s.is_success() => bail!("Serviço de compartilhamento indisponível (HTTP {s})."),
        _ => {}
    }
    let mut result = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        ensure!(
            result.len() + chunk.len() <= max,
            "Resposta maior que o limite do Forge."
        );
        result.extend_from_slice(&chunk);
    }
    Ok(result)
}

pub async fn publish(profile: &Path, pack: &Pack) -> Result<String> {
    let temp = archive(profile, pack, &std::env::temp_dir(), ONLINE_LIMIT as u64)?;
    let bytes = fs::read(temp.path())?;
    let id = archive_id(&bytes);
    let sha = digest(&bytes);
    let response = client()?
        .post(format!("{BIN}/{id}/{ARCHIVE}"))
        .header("Content-Type", "application/octet-stream")
        .header("Content-SHA256", &sha)
        .body(bytes)
        .send()
        .await
        .context("Falha ao enviar para o Filebin. Você pode enviar o ZIP.")?;
    let receipt: Value = serde_json::from_slice(&body(response, 65536).await?)?;
    ensure!(
        receipt["bin"]["id"] == id && receipt["file"]["sha256"] == sha,
        "O Filebin não confirmou o envio completo. Use o ZIP."
    );
    display_code(&id)
}

async fn download(client: &Client, id: &str) -> Result<Vec<u8>> {
    let url = format!("{BIN}/{id}/{ARCHIVE}");
    let mut res = client.get(&url).send().await?;
    if res
        .headers()
        .get("content-type")
        .is_some_and(|v| v.as_bytes().starts_with(b"text/html"))
    {
        let cookie = res
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|h| h.to_str().ok()?.split(';').next())
            .find(|c| c.starts_with("verified="))
            .context("O Filebin não liberou o download. Peça o ZIP.")?;
        res = client.get(&url).header("Cookie", cookie).send().await?;
    }
    if res.status().is_redirection() {
        let url = Url::parse(
            res.headers()
                .get("location")
                .context("Download sem endereço")?
                .to_str()?,
        )?;
        ensure!(
            url.scheme() == "https"
                && url.host_str() == Some("storage.filebin.net")
                && url.port().is_none(),
            "Destino de download inválido."
        );
        res = client.get(url).send().await?;
    }
    let bytes = body(res, ONLINE_LIMIT).await?;
    ensure!(
        archive_id(&bytes) == id,
        "O arquivo recebido não corresponde ao UUID."
    );
    Ok(bytes)
}

pub async fn fetch(code: &str, cache: &Path, game: &str, ctl: &Progress) -> Result<Preview> {
    let id = compact_id(code)?;
    let client = client()?;
    if is_archive(&id) {
        let bytes = download(&client, &id).await?;
        let mut temp = tempfile::Builder::new().suffix(".zip").tempfile()?;
        temp.write_all(&bytes)?;
        return crate::import::scan(vec![temp.path().to_owned()], game, cache, ctl);
    }
    let res = client.get(format!("{GISTS}/{id}")).send().await?;
    let json: Value = serde_json::from_slice(&body(res, 4 * 1024 * 1024).await?)?;
    let file = &json["files"][FILE];
    ensure!(
        file.is_object(),
        "Este código não contém um modpack do Vintage Forge."
    );
    if file["truncated"].as_bool() == Some(true) {
        let url = Url::parse(
            file["raw_url"]
                .as_str()
                .context("Arquivo incompleto no GitHub")?,
        )?;
        ensure!(
            url.scheme() == "https"
                && url.host_str() == Some("gist.githubusercontent.com")
                && url.port().is_none(),
            "Origem do arquivo inválida."
        );
        let data = body(client.get(url).send().await?, LIMIT).await?;
        return decode(&data, cache);
    }
    decode(
        file["content"]
            .as_str()
            .context("Arquivo indisponível no GitHub")?
            .as_bytes(),
        cache,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        disk::load,
        import::{combine, suggested},
        model::packs,
    };
    use std::io::{Cursor, Write};

    #[test]
    fn share_codes() -> Result<()> {
        let id = "4067FB049b934257a63e08344a6d77b6";
        let code = display_code(id)?;
        assert_eq!(code, "4067fb04-9b93-4257-a63e-08344a6d77b6");
        assert_eq!(compact_id(&format!("  {code} "))?, id.to_ascii_lowercase());
        assert!(compact_id("4067-fb049b93-4257-a63e-08344a6d77b6").is_err());
        assert!(compact_id("../abcdef").is_err());
        Ok(())
    }

    #[test]
    fn shared_snapshot_restores_local_mod_and_pinned_releases() -> Result<()> {
        let host = tempfile::tempdir()?;
        let friend = tempfile::tempdir()?;
        let mut pack = packs().remove(0);
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("modinfo.json", zip::write::SimpleFileOptions::default())?;
        zip.write_all(br#"{"modid":"localtest","version":"1.0.0"}"#)?;
        let bytes = zip.finish()?.into_inner();
        let mut local = inspect(&bytes)?;
        local.disabled = true;
        fs::create_dir(host.path().join("Desativados"))?;
        fs::write(installed(host.path(), &local), &bytes)?;
        pack.mods.push(local.clone());
        let dest = host.path().join("pack.zip");
        export_zip(host.path(), &pack, &dest)?;
        let bytes_on_disk = fs::read(&dest)?;
        let id = archive_id(&bytes_on_disk);
        assert!(is_archive(&id));
        assert_eq!(compact_id(&display_code(&id)?)?, id);
        assert_ne!(archive_id(&bytes_on_disk[1..]), id);
        let preview = crate::import::scan(
            vec![dest.clone()],
            &pack.game,
            friend.path(),
            &Progress::default(),
        )?;
        let p = &preview.packs[0];
        assert_eq!(combine(p, &suggested(p), None, &pack.game)?, pack);
        assert_eq!(
            fs::read(friend.path().join(format!("{}.zip", local.sha256)))?,
            bytes
        );
        fs::write(installed(host.path(), &local), b"bad")?;
        assert!(export_zip(host.path(), &pack, &dest).is_err());
        assert_eq!(fs::read(dest)?, bytes_on_disk);
        Ok(())
    }

    #[tokio::test]
    #[ignore = "testa o Filebin com um pacote fictício e apaga o teste"]
    async fn anonymous_roundtrip() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let pack = Pack {
            name: "Vintage Forge test".into(),
            game: "1.22.7".into(),
            ..Default::default()
        };
        let code = publish(temp.path(), &pack).await?;
        let id = compact_id(&code)?;
        let result = fetch(&code, temp.path(), &pack.game, &Progress::default()).await;
        client()?
            .delete(format!("{BIN}/{id}/{ARCHIVE}"))
            .send()
            .await?
            .error_for_status()?;
        assert_eq!(result?.packs, [pack]);
        Ok(())
    }

    #[test]
    #[ignore = "verifica um perfil local indicado por VF_SHARE_PROFILE, sem publicar"]
    fn existing_profile_snapshot() -> Result<()> {
        let profile = std::path::PathBuf::from(std::env::var("VF_SHARE_PROFILE")?);
        let pack: Pack = load(&profile.join("pack.json"))?;
        let temp = tempfile::tempdir()?;
        let dest = temp.path().join("modpack.zip");
        export_zip(&profile, &pack, &dest)?;
        let preview =
            crate::import::scan(vec![dest], &pack.game, temp.path(), &Progress::default())?;
        assert_eq!(preview.packs, [pack.clone()]);
        for m in pack.mods.iter().filter(|m| m.release == 0) {
            assert_eq!(
                fs::read(temp.path().join(format!("{}.zip", m.sha256)))?,
                fs::read(installed(&profile, m))?
            );
        }
        println!("{}: {} mods", pack.name, pack.mods.len());
        Ok(())
    }
}
