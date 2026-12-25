//! Senhas das contas IMAP. Ficam fora de `services.json`, do backup e da
//! sincronização: no Windows, no Gerenciador de Credenciais; no macOS e no
//! Linux, num arquivo só do usuário (permissão 0600), como os cookies das
//! contas e o `sync.json`. As Chaves do macOS pediriam a senha do Mac a
//! cada atualização do app (sem assinatura com ID de equipe da Apple).
//!
//! Cada senha fica presa ao servidor, porta e usuário para os quais foi
//! digitada: um backup ou arquivo editado que troque o servidor não faz o
//! Papeo enviá-la a outro lugar.

use papeo_core::i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub secret: String,
}

/// Sem a senha: um `{:?}` esquecido num log não a mostra.
impl std::fmt::Debug for Saved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Saved")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

impl Saved {
    /// A senha vale para esta conta (mesmo servidor, porta e usuário).
    pub fn matches(&self, account: &papeo_core::mail::MailAccount) -> bool {
        self.host == account.host && self.port == account.port && self.user == account.user
    }
}

pub struct SecretStore {
    #[cfg_attr(windows, allow(dead_code))]
    path: PathBuf,
    /// Uma leitura ou gravação por vez (arquivo ou cofre do sistema).
    file: Mutex<()>,
    /// Autoteste: senhas só na memória, nunca no cofre do sistema.
    #[cfg(feature = "selftest")]
    memory: Option<Mutex<std::collections::HashMap<String, Saved>>>,
}

/// Chamar no `setup`. `dir`: pasta local do app (fora do perfil sincronizado
/// do Windows).
pub fn init(app: &AppHandle, dir: &Path) {
    app.manage(SecretStore {
        path: dir.join("mail-secrets.json"),
        file: Mutex::new(()),
        #[cfg(feature = "selftest")]
        memory: None,
    });
}

/// Autoteste: cofre só na memória (no Windows, `init` gravaria no
/// Gerenciador de Credenciais de quem roda o teste).
#[cfg(feature = "selftest")]
pub fn init_test(app: &AppHandle) {
    app.manage(SecretStore {
        path: PathBuf::new(),
        file: Mutex::new(()),
        memory: Some(Mutex::new(std::collections::HashMap::new())),
    });
}

#[cfg(feature = "selftest")]
fn memory(
    store: &SecretStore,
) -> Option<std::sync::MutexGuard<'_, std::collections::HashMap<String, Saved>>> {
    store
        .memory
        .as_ref()
        .map(|m| m.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn read(app: &AppHandle, id: &str) -> Option<Saved> {
    let store = app.try_state::<SecretStore>()?;
    let _guard = store.file.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(feature = "selftest")]
    if let Some(memory) = memory(&store) {
        return memory.get(id).cloned();
    }
    imp::load_one(&store, id)
}

/// Como [`read`], mas separa "não existe" (`Ok(None)`) de "não deu para
/// ler agora" (`Err`: cofre preso, sem permissão, falha do sistema). Quem
/// cria uma chave nova só pode fazer isso no primeiro caso: no segundo, a
/// antiga pode estar lá e voltar (spec 42, M4 da revisão). Conteúdo
/// estragado conta como "não existe" (não serve mais a ninguém).
pub fn read_checked(app: &AppHandle, id: &str) -> Result<Option<Saved>, String> {
    let store = app
        .try_state::<SecretStore>()
        .ok_or(tr("Cofre de senhas indisponível."))?;
    let _guard = store.file.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(feature = "selftest")]
    if let Some(memory) = memory(&store) {
        return Ok(memory.get(id).cloned());
    }
    imp::load_checked(&store, id)
}

pub fn write(app: &AppHandle, id: &str, saved: &Saved) -> Result<(), String> {
    let store = app
        .try_state::<SecretStore>()
        .ok_or(tr("Cofre de senhas indisponível."))?;
    let _guard = store.file.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(feature = "selftest")]
    if let Some(mut memory) = memory(&store) {
        memory.insert(id.to_owned(), saved.clone());
        return Ok(());
    }
    imp::store_one(&store, id, saved)
}

/// Troca o segredo só se o guardado ainda é `previous` (token de renovação
/// que a Microsoft trocou): um vigia antigo não apaga um login mais novo.
/// `false` se o guardado já era outro.
pub fn replace(app: &AppHandle, id: &str, previous: &str, saved: &Saved) -> Result<bool, String> {
    let store = app
        .try_state::<SecretStore>()
        .ok_or(tr("Cofre de senhas indisponível."))?;
    let _guard = store.file.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(feature = "selftest")]
    if let Some(mut memory) = memory(&store) {
        if memory.get(id).is_none_or(|s| s.secret != previous) {
            return Ok(false);
        }
        memory.insert(id.to_owned(), saved.clone());
        return Ok(true);
    }
    if imp::load_one(&store, id).is_none_or(|s| s.secret != previous) {
        return Ok(false);
    }
    imp::store_one(&store, id, saved).map(|()| true)
}

/// Apaga a senha de `id`. `Err`: o cofre não pôde ser lido ou gravado (a
/// senha pode continuar lá).
pub fn delete(app: &AppHandle, id: &str) -> Result<(), String> {
    let Some(store) = app.try_state::<SecretStore>() else {
        return Ok(());
    };
    let _guard = store.file.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(feature = "selftest")]
    if let Some(mut memory) = memory(&store) {
        memory.remove(id);
        return Ok(());
    }
    imp::remove_one(&store, id)
}

/// Apaga todas as senhas guardadas ("Esqueci o PIN"). `ids`: as contas
/// (o cofre do Windows é por conta).
pub fn delete_all(app: &AppHandle, ids: &[String]) -> Result<(), String> {
    let Some(store) = app.try_state::<SecretStore>() else {
        return Ok(());
    };
    let _guard = store.file.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(feature = "selftest")]
    if let Some(mut memory) = memory(&store) {
        memory.clear();
        return Ok(());
    }
    let all: Vec<_> = ids
        .iter()
        .flat_map(|id| [id.clone(), format!("smtp-{id}")])
        .collect();
    imp::remove_all(&store, &all)
}

/// Grava um arquivo que só o usuário lê (0600 no macOS/Linux), trocando o
/// antigo de uma vez.
pub fn write_private(path: &Path, body: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp-papeo");
    // Sobra antiga pode ter permissão mais aberta: começa do zero.
    let _ = std::fs::remove_file(&tmp);
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())?;
        }
        file.write_all(body).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Resumo (SHA-256, 16 dígitos hex) para conferir as partes no Windows.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Lê o cabeçalho `<resumo>:<tamanho>\n` da parte principal.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn header(bytes: &[u8]) -> Option<(String, usize)> {
    let end = bytes.iter().position(|&b| b == b'\n')?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    let (sum, len) = text.split_once(':')?;
    (sum.len() == 16 && sum.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| Some((sum.to_owned(), len.parse().ok()?)))?
}

// Cada `imp` supõe o `SecretStore::file` seguro por quem chama.

#[cfg(not(windows))]
mod imp {
    use super::{write_private, Saved, SecretStore};
    use papeo_core::i18n::trf;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    /// Onde fica um cofre ilegível (o mais antigo não é substituído).
    fn kept_path(path: &Path) -> PathBuf {
        let kept = path.with_extension("json.corrompido");
        if !kept.exists() {
            return kept;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        path.with_extension(format!("json.corrompido-{secs}"))
    }

    /// Lê o cofre. Sem arquivo: vazio. Falha de leitura (preso, sem
    /// permissão): erro, e ninguém grava por cima. Conteúdo inválido: o
    /// original sai do caminho (`.corrompido`) antes de seguir vazio, para
    /// uma gravação não substituir as outras senhas sem deixar cópia.
    pub(super) fn load(store: &SecretStore) -> Result<BTreeMap<String, Saved>, String> {
        let bytes = match std::fs::read(&store.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => {
                return Err(trf(
                    "Não deu para ler o cofre de senhas: {erro}",
                    &[("erro", &e)],
                ))
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(all) => Ok(all),
            Err(_) => {
                std::fs::rename(&store.path, kept_path(&store.path)).map_err(|e| {
                    trf(
                        "Não deu para ler o cofre de senhas: {erro}",
                        &[("erro", &e)],
                    )
                })?;
                eprintln!("papeo: cofre de senhas ilegível; guardado como .corrompido");
                Ok(BTreeMap::new())
            }
        }
    }

    fn save(store: &SecretStore, all: &BTreeMap<String, Saved>) -> Result<(), String> {
        if all.is_empty() {
            return match std::fs::remove_file(&store.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let body = serde_json::to_vec(all).map_err(|e| e.to_string())?;
        write_private(&store.path, &body)
    }

    pub fn load_one(store: &SecretStore, id: &str) -> Option<Saved> {
        load(store).ok()?.remove(id)
    }

    pub fn load_checked(store: &SecretStore, id: &str) -> Result<Option<Saved>, String> {
        load(store).map(|mut all| all.remove(id))
    }

    pub fn store_one(store: &SecretStore, id: &str, saved: &Saved) -> Result<(), String> {
        let mut all = load(store)?;
        all.insert(id.to_owned(), saved.clone());
        save(store, &all)
    }

    pub fn remove_one(store: &SecretStore, id: &str) -> Result<(), String> {
        let mut all = load(store)?;
        if all.remove(id).is_some() {
            save(store, &all)?;
        }
        Ok(())
    }

    /// Apaga o cofre inteiro, com as cópias `.corrompido` (que também
    /// guardam senhas). "Esqueci o PIN".
    pub fn remove_all(store: &SecretStore, _ids: &[String]) -> Result<(), String> {
        let gone = |p: &Path| match std::fs::remove_file(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
        gone(&store.path)?;
        let (Some(dir), Some(name)) = (store.path.parent(), store.path.file_name()) else {
            return Ok(());
        };
        let prefix = format!("{}.corrompido", name.to_string_lossy());
        let prefix_alt = format!(
            "{}.json.corrompido",
            store.path.file_stem().unwrap_or_default().to_string_lossy()
        );
        if let Ok(list) = std::fs::read_dir(dir) {
            for e in list.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with(&prefix) || n.starts_with(&prefix_alt) {
                    gone(&e.path())?;
                }
            }
        }
        gone(&store.path.with_extension("tmp-papeo"))
    }
}

/// Prefixo das credenciais do Papeo no Gerenciador de Credenciais.
#[cfg_attr(not(windows), allow(dead_code))]
const CRED_PREFIX: &str = "Papeo/mail/";
/// Partes no máximo de uma senha/token no Gerenciador de Credenciais.
#[cfg_attr(not(windows), allow(dead_code))]
const CRED_PARTS_MAX: usize = 8;

/// A credencial `target` é do Papeo: exatamente `Papeo/mail/svc-<12 hex>`
/// ou `Papeo/mail/smtp-svc-<12 hex>`, também com `#1`…`#7` (as partes de um token longo). Nada além disso é
/// tocado ao apagar tudo, mesmo que o nome comece igual.
#[cfg_attr(not(windows), allow(dead_code))]
fn owned_target(target: &str) -> bool {
    let Some(rest) = target.strip_prefix(CRED_PREFIX) else {
        return false;
    };
    let (id, part) = match rest.split_once('#') {
        Some((id, part)) => (id, Some(part)),
        None => (rest, None),
    };
    let id_ok = id
        .strip_prefix("smtp-")
        .unwrap_or(id)
        .strip_prefix("svc-")
        .is_some_and(|hex| hex.len() == 12 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
    let part_ok = match part {
        None => true,
        Some(p) => {
            p.len() == 1
                && p.parse::<usize>()
                    .is_ok_and(|n| (1..CRED_PARTS_MAX).contains(&n))
        }
    };
    id_ok && part_ok
}

/// Windows: Gerenciador de Credenciais. Cada credencial guarda até 2560
/// bytes; o token de renovação da Microsoft pode passar disso, então o
/// conteúdo vai em partes: `Papeo/mail/<id>`, `Papeo/mail/<id>#1`, `#2`…
#[cfg(windows)]
mod imp {
    use super::{Saved, SecretStore};
    use papeo_core::i18n::{tr, trf};
    use windows::core::{HRESULT, HSTRING, PWSTR};
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CredDeleteW, CredEnumerateW, CredFree, CredReadW, CredWriteW, CREDENTIALW,
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    /// Bytes por parte (abaixo do limite de 2560 do sistema).
    const PART: usize = 2048;
    /// Partes no máximo (16 KB).
    const PARTS_MAX: usize = super::CRED_PARTS_MAX;

    fn name(id: &str, part: usize) -> String {
        if part == 0 {
            format!("{}{id}", super::CRED_PREFIX)
        } else {
            format!("{}{id}#{part}", super::CRED_PREFIX)
        }
    }

    /// "Não existe" (`ERROR_NOT_FOUND`): apagar o que não está lá não é erro.
    fn not_found(err: &windows::core::Error) -> bool {
        err.code() == HRESULT::from_win32(ERROR_NOT_FOUND.0)
    }

    fn read_part(target: &str) -> Option<Vec<u8>> {
        read_part_checked(target).ok().flatten()
    }

    /// `Ok(None)`: a credencial não existe; `Err`: o sistema não deixou ler.
    fn read_part_checked(target: &str) -> Result<Option<Vec<u8>>, String> {
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `cred` recebe memória do sistema, liberada com CredFree
        // depois de copiar o conteúdo.
        unsafe {
            match CredReadW(&HSTRING::from(target), CRED_TYPE_GENERIC, None, &mut cred) {
                Ok(()) => {}
                Err(e) if not_found(&e) => return Ok(None),
                Err(e) => return Err(e.to_string()),
            }
            let (ptr, size) = ((*cred).CredentialBlob, (*cred).CredentialBlobSize);
            let blob = if ptr.is_null() || size == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(ptr, size as usize).to_vec()
            };
            CredFree(cred as *const _);
            Ok(Some(blob))
        }
    }

    fn write_part(target: &str, user: &str, bytes: &[u8]) -> Result<(), String> {
        let mut blob = bytes.to_vec();
        let mut target: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
        let mut user: Vec<u16> = user.encode_utf16().chain(Some(0)).collect();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            UserName: PWSTR(user.as_mut_ptr()),
            CredentialBlobSize: u32::try_from(blob.len()).map_err(|e| e.to_string())?,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: os ponteiros apontam para buffers vivos até o fim da chamada.
        unsafe { CredWriteW(&cred, 0) }
            .map_err(|e| trf("Não deu para guardar a senha: {erro}", &[("erro", &e)]))
    }

    /// Apaga uma credencial genérica. `Ok` também se ela não existe; outro
    /// erro do sistema (acesso negado, serviço parado) volta como `Err`.
    fn delete_part(target: &str) -> Result<(), String> {
        // SAFETY: só lê o nome passado.
        match unsafe { CredDeleteW(&HSTRING::from(target), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(e) if not_found(&e) => Ok(()),
            Err(e) => Err(trf(
                "Não deu para apagar a senha guardada: {erro}",
                &[("erro", &e)],
            )),
        }
    }

    /// Nomes das credenciais genéricas do Papeo (`Papeo/mail/*`), também de
    /// contas que já não estão na configuração. Só as do formato do app.
    fn owned_targets() -> Result<Vec<String>, String> {
        let filter = HSTRING::from(format!("{}*", super::CRED_PREFIX));
        let mut count = 0u32;
        let mut list: *mut *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: o sistema aloca `list` (com `count` ponteiros), liberado
        // com CredFree depois de copiar os nomes.
        unsafe {
            match CredEnumerateW(&filter, None, &mut count, &mut list) {
                Ok(()) => {}
                Err(e) if not_found(&e) => return Ok(Vec::new()),
                Err(e) => {
                    return Err(trf(
                        "Não deu para listar as senhas guardadas: {erro}",
                        &[("erro", &e)],
                    ))
                }
            }
            if list.is_null() {
                return Ok(Vec::new());
            }
            let mut names = Vec::new();
            for &cred in std::slice::from_raw_parts(list, count as usize) {
                if cred.is_null() || (*cred).Type != CRED_TYPE_GENERIC {
                    continue;
                }
                let target = (*cred).TargetName;
                if target.is_null() {
                    continue;
                }
                if let Ok(name) = target.to_string() {
                    if super::owned_target(&name) {
                        names.push(name);
                    }
                }
            }
            CredFree(list as *const _);
            Ok(names)
        }
    }

    pub fn load_one(_store: &SecretStore, id: &str) -> Option<Saved> {
        let mut bytes = read_part(&name(id, 0))?;
        // Formato antigo (uma parte só, JSON puro).
        if bytes.first() == Some(&b'{') {
            return serde_json::from_slice(&bytes).ok();
        }
        let (want, len) = super::header(&bytes)?;
        let start = bytes.iter().position(|&b| b == b'\n')? + 1;
        bytes.drain(..start);
        // Só as partes que o cabeçalho pede: sobras antigas não entram.
        for part in 1..PARTS_MAX {
            if bytes.len() >= len {
                break;
            }
            bytes.extend(read_part(&name(id, part))?);
        }
        // Partes de gravações diferentes (gravação interrompida): descarta.
        if bytes.len() != len || super::digest(&bytes) != want {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    }

    /// Como `load_one`, com o erro do sistema separado de "não existe".
    /// Partes que não batem (gravação interrompida) ou conteúdo estragado:
    /// "não existe".
    pub fn load_checked(_store: &SecretStore, id: &str) -> Result<Option<Saved>, String> {
        let Some(mut bytes) = read_part_checked(&name(id, 0))? else {
            return Ok(None);
        };
        if bytes.first() == Some(&b'{') {
            return Ok(serde_json::from_slice(&bytes).ok());
        }
        let Some((want, len)) = super::header(&bytes) else {
            return Ok(None);
        };
        let Some(start) = bytes.iter().position(|&b| b == b'\n') else {
            return Ok(None);
        };
        bytes.drain(..start + 1);
        for part in 1..PARTS_MAX {
            if bytes.len() >= len {
                break;
            }
            match read_part_checked(&name(id, part))? {
                Some(more) => bytes.extend(more),
                None => return Ok(None),
            }
        }
        if bytes.len() != len || super::digest(&bytes) != want {
            return Ok(None);
        }
        Ok(serde_json::from_slice(&bytes).ok())
    }

    pub fn store_one(_store: &SecretStore, id: &str, saved: &Saved) -> Result<(), String> {
        let body = serde_json::to_vec(saved).map_err(|e| e.to_string())?;
        // Cabeçalho na parte principal: resumo e tamanho do conteúdo.
        let mut bytes = format!("{}:{}\n", super::digest(&body), body.len()).into_bytes();
        bytes.extend_from_slice(&body);
        let parts: Vec<&[u8]> = bytes.chunks(PART).collect();
        if parts.len() > PARTS_MAX {
            return Err(tr("Senha ou token grande demais para guardar.").into());
        }
        // Partes extras primeiro, a principal por último: até ela ser
        // trocada, o resumo antigo recusa a mistura (e pede login de novo).
        for (part, chunk) in parts.iter().enumerate().skip(1) {
            write_part(&name(id, part), &saved.user, chunk)?;
        }
        write_part(
            &name(id, 0),
            &saved.user,
            parts.first().copied().unwrap_or(&[]),
        )?;
        // Sobras de um conteúdo maior gravado antes (ignoradas na leitura;
        // a gravação já valeu, então uma falha aqui não a desfaz).
        for part in parts.len()..PARTS_MAX {
            let _ = delete_part(&name(id, part));
        }
        Ok(())
    }

    /// Apaga todas as partes, tentando cada uma mesmo depois de um erro
    /// (devolve o primeiro).
    fn delete_all_of(targets: impl IntoIterator<Item = String>) -> Result<(), String> {
        let mut first = None;
        for target in targets {
            if let Err(e) = delete_part(&target) {
                first.get_or_insert(e);
            }
        }
        first.map_or(Ok(()), Err)
    }

    pub fn remove_one(_store: &SecretStore, id: &str) -> Result<(), String> {
        delete_all_of((0..PARTS_MAX).map(|part| name(id, part)))
    }

    /// "Esqueci o PIN": as partes das contas atuais e qualquer outra
    /// credencial do Papeo no cofre (contas removidas, `services.json`
    /// trocado). Erro na listagem não impede apagar as conhecidas.
    pub fn remove_all(_store: &SecretStore, ids: &[String]) -> Result<(), String> {
        let mut targets: Vec<String> = ids
            .iter()
            .flat_map(|id| (0..PARTS_MAX).map(move |part| name(id, part)))
            .collect();
        let listed = owned_targets();
        if let Ok(found) = &listed {
            for t in found {
                if !targets.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                    targets.push(t.clone());
                }
            }
        }
        let deleted = delete_all_of(targets);
        listed.and(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_papeo_credentials_are_owned() {
        for ok in [
            "Papeo/mail/svc-0123456789ab",
            "Papeo/mail/svc-0123456789AB",
            "Papeo/mail/svc-0123456789ab#1",
            "Papeo/mail/svc-0123456789ab#7",
            "Papeo/mail/smtp-svc-0123456789ab#7",
        ] {
            assert!(owned_target(ok), "{ok}");
        }
        for no in [
            "Papeo/mail/",
            "Papeo/mail/svc-0123456789ab#0",
            "Papeo/mail/svc-0123456789ab#8",
            "Papeo/mail/svc-0123456789ab#12",
            "Papeo/mail/svc-0123456789ab#",
            "Papeo/mail/svc-0123456789abc",
            "Papeo/mail/svc-0123456789zz",
            "Papeo/mail/svc-0123456789ab/x",
            "Papeo/mail/outra-coisa",
            "Papeo/mail/smtp-smtp-svc-0123456789ab",
            "Papeo/talk/svc-0123456789ab",
            "papeo/mail/svc-0123456789ab",
            "OutroApp/mail/svc-0123456789ab",
            "Papeo/mail/svc-0123456789ab#1#2",
        ] {
            assert!(!owned_target(no), "{no}");
        }
    }

    #[cfg(not(windows))]
    fn store(name: &str) -> SecretStore {
        let dir = std::env::temp_dir().join(format!(
            "papeo-secrets-{name}-{}",
            papeo_core::new_item_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        SecretStore {
            path: dir.join("mail-secrets.json"),
            file: Mutex::new(()),
            #[cfg(feature = "selftest")]
            memory: None,
        }
    }

    #[cfg(not(windows))]
    fn saved(user: &str) -> Saved {
        Saved {
            host: "h".into(),
            port: 993,
            user: user.into(),
            secret: "s".into(),
        }
    }

    /// Cofre danificado: gravar uma senha nova guarda o original antes,
    /// em vez de substituí-lo por um mapa só com a nova.
    #[cfg(not(windows))]
    #[test]
    fn broken_vault_is_kept_before_writing() {
        let s = store("broken");
        std::fs::write(&s.path, b"{quebrado").unwrap();
        imp::store_one(&s, "svc-3", &saved("c")).unwrap();
        assert_eq!(
            std::fs::read(s.path.with_extension("json.corrompido")).unwrap(),
            b"{quebrado"
        );
        assert_eq!(imp::load_one(&s, "svc-3").unwrap().user, "c");
        imp::remove_all(&s, &[]).unwrap();
        assert!(!s.path.exists());
        assert!(!s.path.with_extension("json.corrompido").exists());
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    /// Cofre que existe mas não abre: nada é gravado por cima.
    #[cfg(unix)]
    #[test]
    fn unreadable_vault_is_not_overwritten() {
        use std::os::unix::fs::PermissionsExt;
        let s = store("locked");
        imp::store_one(&s, "svc-1", &saved("a")).unwrap();
        std::fs::set_permissions(&s.path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&s.path).is_ok() {
            let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
            return;
        }
        assert!(imp::store_one(&s, "svc-2", &saved("b")).is_err());
        std::fs::set_permissions(&s.path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(imp::load_one(&s, "svc-1").unwrap().user, "a");
        let _ = std::fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn part_header() {
        let body = br#"{"host":"h"}"#;
        let head = format!("{}:{}\nresto", digest(body), body.len());
        assert_eq!(header(head.as_bytes()), Some((digest(body), body.len())));
        assert_eq!(header(b"zz:3\n"), None);
        assert_eq!(header(b"semfim"), None);
        assert_ne!(digest(b"a"), digest(b"b"));
    }
}
