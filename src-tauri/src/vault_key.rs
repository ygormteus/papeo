//! Chave aleatória de 32 bytes guardada no cofre de senhas, para cifrar
//! arquivos locais com XChaCha20-Poly1305 (`papeo_core::sync::seal`): os
//! e-mails guardados para ler sem rede (spec 42), a fila de envio agendado
//! (spec 41) e os envios em espera para desfazer (spec 16). No macOS e no
//! Linux o cofre é um arquivo 0600 da pasta de dados.
//!
//! "Não existe" e "não deu para ler agora" são coisas diferentes: só no
//! primeiro caso uma chave nova é criada. Num erro passageiro do cofre,
//! quem chama segue sem a chave e não apaga nada (a antiga pode voltar).

use crate::secrets::{self, Saved};
use base64::Engine as _;
use papeo_core::sync::{open, seal, Sealed, SyncKey};
use std::sync::Mutex;
use tauri::AppHandle;

/// Onde fica a chave.
pub enum KeySource {
    /// Cofre de senhas do app, com este nome.
    Vault(&'static str),
    /// Só na memória (autoteste e testes).
    #[cfg_attr(not(any(test, feature = "selftest")), allow(dead_code))]
    Memory(Mutex<Option<[u8; 32]>>),
}

/// O que fazer com o que o cofre respondeu.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Use([u8; 32]),
    Create,
    Absent,
}

/// Decide pela resposta do cofre: erro passa adiante (nunca cria por cima);
/// sem chave ou com uma estragada, cria só se `create`.
fn resolve(found: Result<Option<String>, String>, create: bool) -> Result<Found, String> {
    let found = found?;
    let engine = base64::engine::general_purpose::STANDARD;
    let bytes = found
        .and_then(|s| engine.decode(s).ok())
        .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok());
    Ok(match bytes {
        Some(bytes) => Found::Use(bytes),
        None if create => Found::Create,
        None => Found::Absent,
    })
}

fn fresh() -> Result<[u8; 32], String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// A chave; `create` gera e guarda uma nova se não houver. `Err`: o cofre
/// não respondeu (nada deve ser apagado nem gravado por isso).
pub fn get(app: &AppHandle, source: &KeySource, create: bool) -> Result<Option<SyncKey>, String> {
    let name = match source {
        KeySource::Memory(mem) => {
            let mut mem = mem.lock().unwrap_or_else(|e| e.into_inner());
            if mem.is_none() && create {
                *mem = Some(fresh()?);
            }
            return Ok(mem.map(SyncKey::from_bytes));
        }
        KeySource::Vault(name) => *name,
    };
    let found = secrets::read_checked(app, name).map(|s| s.map(|s| s.secret));
    match resolve(found, create)? {
        Found::Use(bytes) => Ok(Some(SyncKey::from_bytes(bytes))),
        Found::Absent => Ok(None),
        Found::Create => {
            let bytes = fresh()?;
            let saved = Saved {
                host: String::new(),
                port: 0,
                user: name.into(),
                secret: base64::engine::general_purpose::STANDARD.encode(bytes),
            };
            secrets::write(app, name, &saved)?;
            Ok(Some(SyncKey::from_bytes(bytes)))
        }
    }
}

/// "Esqueci o PIN": a chave sai.
pub fn delete(app: &AppHandle, source: &KeySource) -> Result<(), String> {
    match source {
        KeySource::Vault(name) => secrets::delete(app, name),
        KeySource::Memory(mem) => {
            *mem.lock().unwrap_or_else(|e| e.into_inner()) = None;
            Ok(())
        }
    }
}

/// Cifra `plain` com os dados associados `aad` (JSON do `Sealed`).
pub fn seal_bytes(key: &SyncKey, aad: &str, plain: &[u8]) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&seal(key, aad, plain)?).map_err(|e| e.to_string())
}

/// Abre o que [`seal_bytes`] gravou. `None`: outra chave, outro uso
/// (`aad`), estragado ou não cifrado.
pub fn open_bytes(key: &SyncKey, aad: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    let sealed: Sealed = serde_json::from_slice(bytes).ok()?;
    open(key, aad, &sealed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M4 da revisão: erro do cofre nunca vira chave nova (a antiga, com os
    /// arquivos cifrados por ela, pode voltar).
    #[test]
    fn vault_error_never_creates_a_key() {
        let good = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
        assert_eq!(resolve(Err("preso".into()), true), Err("preso".to_string()));
        assert_eq!(resolve(Ok(None), true), Ok(Found::Create));
        assert_eq!(resolve(Ok(None), false), Ok(Found::Absent));
        assert_eq!(resolve(Ok(Some(good)), true), Ok(Found::Use([7; 32])));
        // Estragada: não serve a ninguém; só cria se pedido.
        assert_eq!(resolve(Ok(Some("x".into())), false), Ok(Found::Absent));
        assert_eq!(resolve(Ok(Some("x".into())), true), Ok(Found::Create));
    }

    #[test]
    fn sealed_bytes_need_the_same_use() {
        let key = SyncKey::from_bytes([1; 32]);
        let body = seal_bytes(&key, "a", b"oi").unwrap();
        assert_eq!(open_bytes(&key, "a", &body).unwrap(), b"oi");
        assert!(open_bytes(&key, "b", &body).is_none());
        assert!(open_bytes(&SyncKey::from_bytes([2; 32]), "a", &body).is_none());
    }
}
