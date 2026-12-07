//! Anexar e compartilhar arquivos do Nextcloud (spec 51, etapa 4,
//! R23–R26): links públicos pela OCS `files_sharing` (tipo 3), compartilhar
//! numa conversa do Talk (tipo 10) e anexar uma cópia ao e-mail.
//!
//! Locks: só o do estado por um instante (ler a conta), nunca durante a
//! rede. Nada de nome, caminho, link ou senha no log (R33).

use crate::cloud;
use crate::talk::{self, Creds};
use base64::Engine;
use papeo_core::cloud_files::{self as core, Share, SharePolicy};
use papeo_core::i18n::{tr, trf};
use serde::Serialize;
use std::time::Duration;
use tauri::AppHandle;

type CmdResult<T> = Result<T, String>;

const SHARES: &str = "/ocs/v2.php/apps/files_sharing/api/v1/shares";

fn ocs_error(f: talk::Fail) -> String {
    cloud::fail(f)
}

/// Caminho limpo e não vazio (a pasta da pessoa não se compartilha).
fn item_path(path: &str) -> CmdResult<String> {
    core::clean_path(path)
        .filter(|p| !p.is_empty())
        .ok_or(tr("Caminho inválido.").into())
}

async fn policy_of(c: &Creds) -> CmdResult<SharePolicy> {
    let client = talk::http()?;
    let u = talk::url(&c.account.server, "/ocs/v2.php/cloud/capabilities", &[])?;
    let data = talk::ocs(c, client.get(u).timeout(Duration::from_secs(30)))
        .await
        .map_err(ocs_error)?;
    Ok(core::parse_share_policy(&data))
}

/// Regras do servidor para links (R26): senha e validade obrigatórias.
#[tauri::command]
pub async fn cloud_share_policy(app: AppHandle, id: String) -> CmdResult<SharePolicy> {
    cloud::unlocked(&app)?;
    let c = cloud::creds(&app, &id)?;
    policy_of(&c).await
}

/// Links públicos que já existem para o item (R25).
#[tauri::command]
pub async fn cloud_share_list(app: AppHandle, id: String, path: String) -> CmdResult<Vec<Share>> {
    cloud::unlocked(&app)?;
    let path = item_path(&path)?;
    let c = cloud::creds(&app, &id)?;
    let client = talk::http()?;
    let mut u = talk::url(&c.account.server, SHARES, &[])?;
    u.query_pairs_mut()
        .append_pair("path", &format!("/{path}"))
        .append_pair("reshares", "false")
        .append_pair("subfiles", "false");
    let data = talk::ocs(&c, client.get(u).timeout(Duration::from_secs(30)))
        .await
        .map_err(ocs_error)?;
    Ok(core::parse_shares(&data))
}

/// Cria um link público (R25), com senha, validade e permissão opcionais;
/// o que o servidor exige é conferido antes (R26).
#[tauri::command]
pub async fn cloud_share_create(
    app: AppHandle,
    id: String,
    path: String,
    password: Option<String>,
    expire: Option<String>,
    edit: bool,
) -> CmdResult<Share> {
    cloud::unlocked(&app)?;
    let path = item_path(&path)?;
    let password = password.filter(|p| !p.is_empty());
    if password.as_ref().is_some_and(|p| p.chars().count() > 200) {
        return Err(tr("Senha longa demais.").into());
    }
    let expire = match expire.filter(|e| !e.is_empty()) {
        Some(e) => Some(core::share_date(&e).ok_or(tr("Data de validade inválida."))?),
        None => None,
    };
    let c = cloud::creds(&app, &id)?;
    let policy = policy_of(&c).await?;
    if !policy.enabled {
        return Err(tr("O Nextcloud não permite links públicos.").into());
    }
    if policy.password_required && password.is_none() {
        return Err(tr("O Nextcloud exige uma senha para o link.").into());
    }
    if policy.expire_required && expire.is_none() {
        return Err(tr("O Nextcloud exige uma data de validade para o link.").into());
    }
    let entry = cloud::stat(&c, &path).await?;
    let mut body = serde_json::json!({
        "path": format!("/{path}"),
        "shareType": 3,
        "permissions": core::share_permissions(entry.dir, edit),
    });
    if entry.dir && edit {
        body["publicUpload"] = "true".into();
    }
    if let Some(p) = &password {
        body["password"] = p.clone().into();
    }
    if let Some(e) = &expire {
        body["expireDate"] = e.clone().into();
    }
    let client = talk::http()?;
    let u = talk::url(&c.account.server, SHARES, &[])?;
    let data = talk::ocs(
        &c,
        client.post(u).json(&body).timeout(Duration::from_secs(30)),
    )
    .await
    .map_err(ocs_error)?;
    core::parse_shares(&data)
        .into_iter()
        .next()
        .ok_or(tr("Resposta inesperada do Nextcloud.").into())
}

/// Apaga um link público.
#[tauri::command]
pub async fn cloud_share_delete(app: AppHandle, id: String, share: String) -> CmdResult<()> {
    cloud::unlocked(&app)?;
    if share.is_empty() || share.len() > 20 || !share.bytes().all(|b| b.is_ascii_digit()) {
        return Err(tr("Link inválido.").into());
    }
    let c = cloud::creds(&app, &id)?;
    let client = talk::http()?;
    let u = talk::url(&c.account.server, SHARES, &[&share])?;
    talk::ocs(&c, client.delete(u).timeout(Duration::from_secs(30)))
        .await
        .map_err(ocs_error)?;
    Ok(())
}

/// Compartilha um arquivo da nuvem na conversa `token` (R24): a conversa é
/// a de quando a pessoa pediu, sem enviar o arquivo de novo.
#[tauri::command]
pub async fn cloud_share_room(
    app: AppHandle,
    id: String,
    path: String,
    token: String,
) -> CmdResult<()> {
    cloud::unlocked(&app)?;
    talk::check_token(&token)?;
    let path = item_path(&path)?;
    let c = cloud::creds(&app, &id)?;
    let client = talk::http()?;
    let u = talk::url(&c.account.server, SHARES, &[])?;
    talk::ocs(
        &c,
        client
            .post(u)
            .json(&serde_json::json!({
                "path": format!("/{path}"),
                "shareType": 10,
                "shareWith": token,
            }))
            .timeout(Duration::from_secs(30)),
    )
    .await
    .map_err(ocs_error)?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attached {
    name: String,
    mime: String,
    /// Conteúdo em base64, como os anexos do editor de e-mail.
    data: String,
}

/// Cópia de um arquivo para anexar ao e-mail (R23), até `max` bytes (o que
/// ainda cabe no limite de anexos do e-mail).
#[tauri::command]
pub async fn cloud_attach(
    app: AppHandle,
    id: String,
    path: String,
    max: u64,
) -> CmdResult<Attached> {
    cloud::unlocked(&app)?;
    let path = item_path(&path)?;
    let c = cloud::creds(&app, &id)?;
    let entry = cloud::stat(&c, &path).await?;
    if entry.dir {
        return Err(tr("Escolha um arquivo.").into());
    }
    if entry.encrypted {
        return Err(tr("Este arquivo tem criptografia de ponta a ponta e só abre no site ou no app do Nextcloud.").into());
    }
    let too_big = || {
        trf(
            "{nome} não cabe no e-mail (os anexos passam de 25 MB). Use um link.",
            &[("nome", &entry.name)],
        )
    };
    if entry.size > max {
        return Err(too_big());
    }
    let client = talk::http()?;
    let mut res = talk::send(
        &c,
        client
            .get(cloud::files_url(&c, &path)?)
            .timeout(Duration::from_secs(600)),
    )
    .await
    .map_err(cloud::fail)?;
    if !res.status().is_success() {
        return Err(cloud::refused(res.status().as_u16()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| cloud::fail(talk::net(e)))? {
        if (bytes.len() + chunk.len()) as u64 > max {
            return Err(too_big());
        }
        bytes.extend_from_slice(&chunk);
    }
    let mime = if entry.mime.is_empty() || entry.mime.contains(['\r', '\n']) {
        "application/octet-stream".to_owned()
    } else {
        entry.mime.clone()
    };
    Ok(Attached {
        name: entry.name,
        mime,
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}
