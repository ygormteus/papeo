//! Assinaturas visuais guardadas para reuso (spec 37 R18): até [`MAX`], em
//! `signatures.bin` na pasta local do app, cifradas (XChaCha20-Poly1305)
//! com uma chave aleatória guardada no cofre de senhas (Gerenciador de
//! Credenciais no Windows, arquivo 0600 no macOS). Só neste computador:
//! fora do backup e da sincronização; "Esqueci o PIN" apaga o arquivo e a
//! chave. Sem a chave (cofre limpo, outro computador), o arquivo não abre e
//! a lista começa vazia. Lock próprio, nunca junto do `AppState::lock()`.
//! O autoteste usa a pasta dele e a chave só na memória (não mexe no cofre
//! do sistema).

use crate::secrets::{self, Saved};
use base64::Engine as _;
use papeo_core::sync::{open, seal, Sealed, SyncKey};
use papeo_pdf::edit::{check_signature, Mark};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

const FILE: &str = "signatures.bin";
/// Nome da chave no cofre de senhas.
const KEY_ID: &str = "pdf-signatures";
/// Dados associados: o arquivo não serve de outro uso da mesma chave.
const AAD: &str = "papeo/pdf-signatures/v1";
/// Assinaturas guardadas.
pub const MAX: usize = 5;
/// Imagem guardada (base64): a interface reduz a importada antes.
pub const MAX_IMAGE: usize = 2_000_000;

/// Onde fica a chave.
enum KeySource {
    /// Cofre de senhas do app.
    Vault,
    /// Só na memória (autoteste).
    #[cfg_attr(not(feature = "selftest"), allow(dead_code))]
    Memory(Mutex<Option<[u8; 32]>>),
}

pub struct SignatureStore {
    path: PathBuf,
    key: KeySource,
    /// Uma leitura ou gravação por vez.
    lock: Mutex<()>,
}

/// Chamar no `setup`. `dir`: pasta local do app (fora do perfil
/// sincronizado do Windows).
pub fn init(app: &AppHandle, dir: &Path) {
    app.manage(SignatureStore {
        path: dir.join(FILE),
        key: KeySource::Vault,
        lock: Mutex::new(()),
    });
}

/// Autoteste: pasta temporária e chave na memória.
#[cfg(feature = "selftest")]
pub fn init_test(app: &AppHandle, dir: &Path) {
    app.manage(SignatureStore {
        path: dir.join(FILE),
        key: KeySource::Memory(Mutex::new(None)),
        lock: Mutex::new(()),
    });
}

fn store_of(app: &AppHandle) -> Result<tauri::State<'_, SignatureStore>, String> {
    app.try_state::<SignatureStore>()
        .ok_or_else(|| "unavailable".to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Signature {
    /// Identificador aleatório (hexadecimal), para excluir.
    pub id: String,
    pub mark: Mark,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    version: u32,
    items: Vec<Signature>,
}

/// Chave do cofre; `create` gera e guarda uma nova se não houver.
fn key(app: &AppHandle, store: &SignatureStore, create: bool) -> Result<Option<SyncKey>, String> {
    if let KeySource::Memory(mem) = &store.key {
        let mut mem = mem.lock().unwrap_or_else(|e| e.into_inner());
        if mem.is_none() && create {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
            *mem = Some(bytes);
        }
        return Ok(mem.map(SyncKey::from_bytes));
    }
    let engine = base64::engine::general_purpose::STANDARD;
    if let Some(saved) = secrets::read(app, KEY_ID) {
        if let Ok(bytes) = engine.decode(&saved.secret) {
            if let Ok(bytes) = <[u8; 32]>::try_from(bytes.as_slice()) {
                return Ok(Some(SyncKey::from_bytes(bytes)));
            }
        }
    }
    if !create {
        return Ok(None);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let saved = Saved {
        host: String::new(),
        port: 0,
        user: KEY_ID.into(),
        secret: engine.encode(bytes),
    };
    secrets::write(app, KEY_ID, &saved)?;
    Ok(Some(SyncKey::from_bytes(bytes)))
}

/// Lista cifrada → bytes do arquivo.
fn encode(key: &SyncKey, items: &[Signature]) -> Result<Vec<u8>, String> {
    let plain = serde_json::to_vec(&List {
        version: 1,
        items: items.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    serde_json::to_vec(&seal(key, AAD, &plain)?).map_err(|e| e.to_string())
}

/// Bytes do arquivo → lista. Ilegível, de outra chave ou com item que não
/// vale mais: `None` (a lista recomeça vazia, como sem arquivo).
fn decode(key: &SyncKey, bytes: &[u8]) -> Option<Vec<Signature>> {
    let sealed: Sealed = serde_json::from_slice(bytes).ok()?;
    let plain = open(key, AAD, &sealed).ok()?;
    let list: List = serde_json::from_slice(&plain).ok()?;
    let mut items = list.items;
    // A imagem foi conferida inteira ao guardar: aqui só o tamanho e o
    // base64 (abrir o diálogo não decodifica 5 PNGs).
    items.retain(|s| {
        valid_id(&s.id)
            && match &s.mark {
                Mark::Image { png } => {
                    !png.is_empty()
                        && png.len() <= MAX_IMAGE
                        && base64::engine::general_purpose::STANDARD
                            .decode(png)
                            .is_ok()
                }
                mark => check(mark).is_ok(),
            }
    });
    items.truncate(MAX);
    Some(items)
}

fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn check(mark: &Mark) -> Result<(), String> {
    if matches!(mark, Mark::Image { png } if png.len() > MAX_IMAGE) {
        return Err("signatureTooLarge".into());
    }
    check_signature(mark).map_err(|_| "badSignature".to_string())
}

/// A lista guardada. Arquivo que existe e não abre (chave que não veio do
/// cofre, leitura que falhou, arquivo estragado): `signaturesUnreadable`,
/// e nada é gravado por cima (uma falha passageira do cofre não troca a
/// chave nem apaga as guardadas); a pessoa pode apagar tudo de propósito.
fn load(app: &AppHandle, store: &SignatureStore) -> Result<Vec<Signature>, String> {
    let bytes = match std::fs::read(&store.path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(UNREADABLE.into()),
    };
    match key(app, store, false) {
        Ok(Some(key)) => decode(&key, &bytes).ok_or_else(|| UNREADABLE.into()),
        _ => Err(UNREADABLE.into()),
    }
}

const UNREADABLE: &str = "signaturesUnreadable";

fn save(app: &AppHandle, store: &SignatureStore, items: &[Signature]) -> Result<(), String> {
    if items.is_empty() {
        return match std::fs::remove_file(&store.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let key = key(app, store, true)?.ok_or("no key")?;
    secrets::write_private(&store.path, &encode(&key, items)?)
}

pub fn list(app: &AppHandle) -> Result<Vec<Signature>, String> {
    let store = store_of(app)?;
    let _lock = store.lock.lock().unwrap_or_else(|e| e.into_inner());
    load(app, &store)
}

/// Guarda uma assinatura nova (no topo). `full` com [`MAX`] guardadas.
pub fn add(app: &AppHandle, mark: Mark) -> Result<Vec<Signature>, String> {
    check(&mark)?;
    let store = store_of(app)?;
    let _lock = store.lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut items = load(app, &store)?;
    if items.len() >= MAX {
        return Err("full".into());
    }
    let mut id = [0u8; 8];
    getrandom::fill(&mut id).map_err(|e| e.to_string())?;
    let id = id.iter().map(|b| format!("{b:02x}")).collect();
    items.insert(0, Signature { id, mark });
    save(app, &store, &items)?;
    Ok(items)
}

/// Exclui uma assinatura; `None` apaga todas (também uma lista que não
/// abre).
pub fn delete(app: &AppHandle, id: Option<&str>) -> Result<Vec<Signature>, String> {
    let store = store_of(app)?;
    let _lock = store.lock.lock().unwrap_or_else(|e| e.into_inner());
    let Some(id) = id else {
        save(app, &store, &[])?;
        return Ok(Vec::new());
    };
    let mut items = load(app, &store)?;
    items.retain(|s| s.id != id);
    save(app, &store, &items)?;
    Ok(items)
}

/// "Esqueci o PIN": o arquivo e a chave saem (tenta os dois; devolve o
/// primeiro erro).
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let Some(store) = app.try_state::<SignatureStore>() else {
        return Ok(());
    };
    let _lock = store.lock.lock().unwrap_or_else(|e| e.into_inner());
    let file = match std::fs::remove_file(&store.path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    };
    let key = match &store.key {
        KeySource::Vault => secrets::delete(app, KEY_ID),
        KeySource::Memory(mem) => {
            *mem.lock().unwrap_or_else(|e| e.into_inner()) = None;
            Ok(())
        }
    };
    file.and(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use papeo_pdf::edit::Point;

    fn typed(text: &str) -> Signature {
        Signature {
            id: "0123456789abcdef".into(),
            mark: Mark::Typed { text: text.into() },
        }
    }

    #[test]
    fn list_round_trips_only_with_its_key() {
        let key = SyncKey::from_bytes([7; 32]);
        let other = SyncKey::from_bytes([8; 32]);
        let ink = Signature {
            id: "fedcba9876543210".into(),
            mark: Mark::Ink {
                strokes: vec![vec![Point { x: 0.0, y: 0.0 }, Point { x: 1.0, y: 1.0 }]],
                width: 2.0,
            },
        };
        let items = vec![typed("Ana Souza"), ink];
        let bytes = encode(&key, &items).unwrap();
        // Cifrado: o nome não aparece no arquivo.
        assert!(!String::from_utf8_lossy(&bytes).contains("Ana"));
        assert_eq!(decode(&key, &bytes), Some(items));
        assert_eq!(decode(&other, &bytes), None);
        assert_eq!(decode(&key, b"lixo"), None);
    }

    #[test]
    fn invalid_items_are_dropped_on_read() {
        let key = SyncKey::from_bytes([7; 32]);
        let mut bad_id = typed("Ana");
        bad_id.id = "../x".into();
        let bad_image = Signature {
            id: "0123456789abcdef".into(),
            mark: Mark::Image { png: "%%".into() },
        };
        // Inválidos primeiro: saem antes do corte em `MAX`.
        let items: Vec<_> = [bad_id, typed(""), typed("日本"), bad_image]
            .into_iter()
            .chain((0..7).map(|_| typed("Ana")))
            .collect();
        let read = decode(&key, &encode(&key, &items).unwrap()).unwrap();
        assert_eq!(read.len(), MAX);
        assert!(read.iter().all(|s| s == &typed("Ana")));
    }

    #[test]
    fn check_limits_images_and_refuses_bad_marks() {
        let big = Mark::Image {
            png: "A".repeat(MAX_IMAGE + 1),
        };
        assert_eq!(check(&big).unwrap_err(), "signatureTooLarge");
        let bad = Mark::Image { png: "AAAA".into() };
        assert_eq!(check(&bad).unwrap_err(), "badSignature");
        assert!(check(&Mark::Typed { text: "Ana".into() }).is_ok());
    }
}
